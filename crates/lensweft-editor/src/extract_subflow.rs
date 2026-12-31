//! Extract one contiguous sequence into the ordinary v1 subflow representation.
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{
    all_nodes, body_at, control, loop_edit, subflow::Walk, workflow, Action, Bindings, Branch,
    BranchStep, Callees, Control, EditError, EditorSession, Id, Input, Node, Scalar, Scope,
    Signature, Subflow, Variable, WorkflowDocument, MAX_CONTROL_DEPTH, MAX_SUBFLOWS,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubflowSelection {
    /// The root document and its current revision, including edits to its subflows.
    pub workflow: Id,
    pub revision: u64,
    /// None for the root workflow. Otherwise edit this subflow in the root document.
    pub owner: Option<Id>,
    pub scope: Vec<BranchStep>,
    /// Exact sibling IDs in authored order.
    pub steps: Vec<Id>,
    pub name: String,
    pub subflow: Id,
    pub call: Id,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractedPort {
    pub caller: Id,
    pub port: Variable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubflowInterface {
    pub inputs: Vec<ExtractedPort>,
    pub outputs: Vec<ExtractedPort>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SubflowRefusal {
    Selection,
    Name,
    Identity(Id),
    SubflowLimit,
    PlanLimit,
    WireLimit,
    OuterJump,
    BrowserTarget(Id),
    CannotPass(Id),
    LoopValue(Id),
    MissingInitialValue(Id),
    /// A read can see either the caller value or a write inside the selection.
    SharedInitialValue(Id),
    ConditionalOutput(Id),
    /// The set of implicit table results would change.
    TableResult(Id),
    InvalidReplacement,
}

fn refuse(reason: SubflowRefusal) -> EditError {
    EditError::ExtractSubflow(reason)
}

use SubflowRefusal::*;

impl EditorSession {
    pub fn preview_subflow(
        &self,
        selection: &SubflowSelection,
    ) -> Result<SubflowInterface, EditError> {
        let mut candidate = self.detached();
        candidate.dispatch(crate::Command::ExtractSubflow(selection.clone()))?;
        selection.interface(candidate.document())
    }

    pub(super) fn extract_subflow(
        &mut self,
        selection: &SubflowSelection,
    ) -> Result<(), EditError> {
        let changed = self.extracted(selection)?;
        self.record_document(changed)
    }

    fn extracted(&self, selection: &SubflowSelection) -> Result<WorkflowDocument, EditError> {
        self.check_target(&selection.workflow, selection.revision)?;
        let root = &self.document;
        if root.subflows().len() >= MAX_SUBFLOWS {
            return Err(refuse(SubflowLimit));
        }
        if selection.name.trim().is_empty()
            || selection.name.trim() != selection.name
            || selection.name.chars().any(char::is_control)
        {
            return Err(refuse(Name));
        }
        for id in [&selection.subflow, &selection.call] {
            if !self.can_allocate_declaration_id(id) || selection.subflow == selection.call {
                return Err(refuse(Identity(id.clone())));
            }
        }
        let owner = selection
            .owner
            .as_ref()
            .map(|id| root.subflow(id).ok_or_else(|| refuse(Selection)))
            .transpose()?;
        let source = owner.map_or(root, |subflow| &subflow.document);
        let (selected, before) = selection.selected(source)?;
        control::validate(selected).map_err(|_| refuse(OuterJump))?;
        let nested: Vec<_> = all_nodes(selected).collect();
        let moved: HashSet<_> = nested.iter().map(|node| node.id()).collect();
        for node in &nested {
            if let Node::Action {
                action: Action::Catalog(action),
                ..
            } = node
            {
                if action
                    .bindings()
                    .inputs
                    .values()
                    .any(|input| matches!(input, Input::TargetRef(_)))
                {
                    return Err(refuse(BrowserTarget(node.id().clone())));
                }
            }
        }
        let reads: HashSet<_> = nested.iter().flat_map(|node| node.used()).collect();
        let writes: HashSet<_> = nested
            .iter()
            .flat_map(|node| node.written().cloned())
            .collect();
        let owned: HashSet<_> = nested
            .iter()
            .flat_map(|node| node.loop_locals().cloned())
            .collect();
        let loop_values: HashSet<_> = all_nodes(source.body())
            .flat_map(Node::loop_locals)
            .collect();
        let required = live_before(source, selected, Live::new(), None, &mut None);
        let mut definite = HashSet::new();
        let returns = Walk::Values.through(source, selected, &mut definite)?;

        let mut returned: Live = source
            .variables()
            .iter()
            .filter(|variable| variable.scope == Scope::Output)
            .map(|variable| variable.id.clone())
            .collect();
        // Runtime also publishes tables that are written outside loops and never read.
        let implicit = owner.is_none().then(|| table_results(root));
        if let Some(implicit) = &implicit {
            returned.extend(implicit.iter().cloned());
        }
        let mut cut = Some(Cut {
            last: selected.last().expect("nonempty selection").id(),
            after: Live::new(),
        });
        live_before(source, source.body(), returned, None, &mut cut);
        let after = cut.expect("selection marker").after;

        let occupied = |id: &Id| {
            id == &selection.subflow
                || id == &selection.call
                || !self.can_allocate_declaration_id(id)
        };
        let mut fresh = (1..)
            .map(|n| Id::new(&format!("port-{n}")).expect("generated ID"))
            .filter(|id| !occupied(id));
        let mut variables = Vec::new();
        let mut pairs = Vec::new();
        let mut split_inputs = Vec::new();
        let mut call_inputs = BTreeMap::new();
        let mut call_outputs = BTreeMap::new();
        let outside: Vec<_> = all_nodes(source.body())
            .filter(|node| !moved.contains(node.id()))
            .collect();
        let outside_writes: HashSet<_> = outside.iter().flat_map(|node| node.written()).collect();
        let outside_reads: HashSet<_> = outside.iter().flat_map(|node| node.used()).collect();
        let repeats = selection
            .scope
            .iter()
            .any(|step| step.branch == Branch::Body);
        let contains_loop = nested
            .iter()
            .any(|node| matches!(node, Node::ForEach { .. }));
        // A write inside the selection can also supply the incoming Text
        // when the containing loop reaches the call again.
        let unbounded_writes: HashSet<_> = outside
            .iter()
            .copied()
            .chain(nested.iter().copied().filter(|_| repeats))
            .filter(|node| !is_bounded_set(node))
            .flat_map(Node::written)
            .collect();
        let seedable: HashSet<_> = source
            .variables()
            .iter()
            .filter(|var| match var.ty {
                Scalar::Integer | Scalar::Boolean => true,
                Scalar::Text => {
                    var.scope != Scope::Input
                        && outside_writes.contains(&var.id)
                        && !unbounded_writes.contains(&var.id)
                }
                _ => false,
            })
            .map(|var| &var.id)
            .collect();
        let mut seeded_outputs = HashSet::new();
        for var in source.variables() {
            let id = &var.id;
            if !reads.contains(id) && !writes.contains(id) && !owned.contains(id) {
                continue;
            }
            let mut input = required.contains(id);
            let output = returns && writes.contains(id) && after.contains(id);
            let session = matches!(
                var.ty,
                Scalar::ExcelSession | Scalar::WordSession | Scalar::BrowserSession
            );
            if (session
                && (input || output || outside_writes.contains(id) || outside_reads.contains(id)))
                || (input
                    && (var.ty == Scalar::List
                        || (matches!(var.ty, Scalar::FilePath | Scalar::FolderPath)
                            && var.scope != Scope::Input)))
            {
                return Err(refuse(if input && loop_values.contains(id) {
                    LoopValue(id.clone())
                } else {
                    CannotPass(id.clone())
                }));
            }
            if input && var.scope != Scope::Input && !before.contains(id) {
                return Err(refuse(if loop_values.contains(id) {
                    LoopValue(id.clone())
                } else {
                    MissingInitialValue(id.clone())
                }));
            }
            if output && !definite.contains(id) {
                if repeats || contains_loop || !before.contains(id) || !seedable.contains(id) {
                    return Err(refuse(ConditionalOutput(id.clone())));
                }
                // The call returns the caller's old value on paths with no write.
                input = true;
                seeded_outputs.insert(id);
            }
            if input {
                let port = Variable {
                    id: fresh.next().expect("bounded workflow"),
                    scope: Scope::Input,
                    ..var.clone()
                };
                call_inputs.insert(port.id.clone(), Input::Variable(id.clone()));
                if writes.contains(id) {
                    split_inputs.push((id, port.id.clone()));
                } else {
                    pairs.push((id, port.id.clone()));
                }
                variables.push(port);
                if !writes.contains(id) {
                    continue;
                }
            }
            let port = Variable {
                id: fresh.next().expect("bounded workflow"),
                scope: if output { Scope::Output } else { Scope::Local },
                ..var.clone()
            };
            if output {
                call_outputs.insert(port.id.clone(), id.clone());
            }
            pairs.push((id, port.id.clone()));
            variables.push(port);
        }

        let mut body = selected.to_vec();
        let identities = moved.iter().map(|id| (*id, *id)).collect();
        let locals = pairs.iter().map(|(id, fresh)| (*id, fresh)).collect();
        if split_inputs.is_empty() {
            for node in &mut body {
                loop_edit::rename_copy(node, &identities, &locals, true)
                    .map_err(|_| refuse(InvalidReplacement))?;
            }
        } else {
            let initial = split_inputs
                .iter()
                .map(|(id, fresh)| (*id, fresh))
                .collect();
            let mut rebind = Rebind {
                source,
                identities: &identities,
                locals: &locals,
                initial: &initial,
                seedable: &seedable,
                seeded: seeded_outputs,
            };
            rebind.sequence(selected, &mut body, Reaching::default())?;
            let [value, destination] =
                crate::set_variable_scalar_fields().ok_or_else(|| refuse(InvalidReplacement))?;
            // Use an ordinary v1 Set step to carry the incoming value across
            // branches that may overwrite its writable copy.
            let mut seeds = Vec::new();
            for (id, port) in &split_inputs {
                if rebind.seeded.contains(id) {
                    let action = Action::from_saved(
                        crate::SET_VARIABLE_ID,
                        crate::SET_VARIABLE_SCALAR_VERSION,
                        Bindings {
                            inputs: [(value.key.into(), Input::Variable(port.clone()))].into(),
                            outputs: [(destination.key.into(), locals[id].clone())].into(),
                        },
                    )
                    .map_err(|_| refuse(InvalidReplacement))?;
                    seeds.push(Node::Action {
                        id: fresh.next().expect("bounded workflow"),
                        action,
                    });
                }
            }
            body.splice(..0, seeds);
        }
        let mut subflow = Subflow::new(selection.subflow.clone(), selection.name.clone())?;
        subflow.document = WorkflowDocument::from_projected(
            selection.subflow.clone(),
            Subflow::REVISION,
            body,
            variables,
            Callees::Before(source.callable().to_vec()),
            true,
        )
        .map_err(|_| refuse(InvalidReplacement))?;
        let mut caller = source.clone();
        caller.callable.push(Signature::of(&subflow.document)?);
        let siblings = body_at(&mut caller.body, &selection.scope)?;
        let start = siblings
            .iter()
            .position(|node| node.id() == &selection.steps[0])
            .expect("checked selection");
        siblings.splice(
            start..start + selected.len(),
            [Node::Call {
                id: selection.call.clone(),
                subflow: selection.subflow.clone(),
                inputs: call_inputs,
                outputs: call_outputs,
            }],
        );

        let mut wanted = root.subflows().to_vec();
        let mut root_edit;
        if let Some(owner) = owner {
            let moved = nested
                .iter()
                .map(|node| node.id().clone())
                .collect::<Vec<_>>();
            let (remaining, taken) = workflow::split_subflow_look(&owner.look, &moved);
            let position = wanted
                .iter_mut()
                .find(|one| one.document.id() == owner.document.id())
                .expect("known owner");
            position.document = caller;
            position.look = remaining;
            subflow.look = taken;
            root_edit = root.clone();
        } else {
            root_edit = caller;
        }
        wanted.push(subflow);
        root_edit = root_edit
            .with_subflows(wanted)
            .map_err(|_| refuse(InvalidReplacement))?;
        if let Some(old) = implicit {
            let new = table_results(&root_edit);
            if let Some(variable) = root
                .variables()
                .iter()
                .find(|var| old.contains(&var.id) != new.contains(&var.id))
            {
                return Err(refuse(TableResult(variable.id.clone())));
            }
        }
        check_plan_limit(&root_edit)?;
        Ok(root_edit)
    }
}

impl SubflowSelection {
    /// Read the actual caller and ports of a successfully applied extraction.
    pub(crate) fn interface(
        &self,
        document: &WorkflowDocument,
    ) -> Result<SubflowInterface, EditError> {
        let invalid = || refuse(InvalidReplacement);
        let callee = document.subflow(&self.subflow).ok_or_else(invalid)?;
        let caller = match &self.owner {
            Some(id) => &document.subflow(id).ok_or_else(invalid)?.document,
            None => document,
        };
        let node = all_nodes(caller.body()).find(|node| node.id() == &self.call);
        let Some(Node::Call {
            inputs, outputs, ..
        }) = node
        else {
            return Err(invalid());
        };
        let mut result = SubflowInterface {
            inputs: Vec::new(),
            outputs: Vec::new(),
        };
        for port in callee.document.variables() {
            if let Some(Input::Variable(caller)) = inputs.get(&port.id) {
                result.inputs.push(ExtractedPort {
                    caller: caller.clone(),
                    port: port.clone(),
                });
            }
            if let Some(caller) = outputs.get(&port.id) {
                result.outputs.push(ExtractedPort {
                    caller: caller.clone(),
                    port: port.clone(),
                });
            }
        }
        Ok(result)
    }

    fn selected<'a>(
        &self,
        document: &'a WorkflowDocument,
    ) -> Result<(&'a [Node], HashSet<&'a Id>), EditError> {
        let mut body = document.body();
        let mut before = HashSet::new();
        for step in &self.scope {
            let at = body
                .iter()
                .position(|node| node.id() == &step.parent)
                .ok_or_else(|| refuse(Selection))?;
            Walk::Values.through(document, &body[..at], &mut before)?;
            let parent = &body[at];
            before.extend(parent.loop_locals());
            body = parent
                .branch(step.branch)
                .ok_or_else(|| refuse(Selection))?;
        }
        let first = self.steps.first().ok_or_else(|| refuse(Selection))?;
        let at = body
            .iter()
            .position(|node| node.id() == first)
            .ok_or_else(|| refuse(Selection))?;
        let selected = body[at..]
            .get(..self.steps.len())
            .ok_or_else(|| refuse(Selection))?;
        if !selected.iter().map(Node::id).eq(&self.steps) {
            return Err(refuse(Selection));
        }
        Walk::Values.through(document, &body[..at], &mut before)?;
        Ok((selected, before))
    }

    pub(crate) fn moved_ids(&self, document: &WorkflowDocument) -> Result<Vec<Id>, EditError> {
        let (nodes, _) = self.selected(document)?;
        Ok(all_nodes(nodes).map(|node| node.id().clone()).collect())
    }
}

#[derive(Clone, Default)]
struct Reaching<'a> {
    definite: HashSet<&'a Id>,
    possible: HashSet<&'a Id>,
}

fn is_bounded_set(node: &Node) -> bool {
    // Both runtime adapters cap every Text value they publish at the same
    // limit used by the generated Set, including references in version 2.
    matches!(
        node,
        Node::Action { action, .. }
            if action.id() == crate::SET_VARIABLE_ID
                && matches!(action.version(), 1 | crate::SET_VARIABLE_SCALAR_VERSION)
    )
}

/// A read before the first write uses the Input. Later reads use the writable
/// declaration, initialized on entry if those paths can meet.
struct Rebind<'a, 'b> {
    source: &'a WorkflowDocument,
    identities: &'b HashMap<&'a Id, &'a Id>,
    locals: &'b HashMap<&'a Id, &'b Id>,
    initial: &'b HashMap<&'a Id, &'b Id>,
    seedable: &'b HashSet<&'a Id>,
    seeded: HashSet<&'a Id>,
}

impl<'a> Rebind<'a, '_> {
    fn sequence(
        &mut self,
        original: &'a [Node],
        copy: &mut [Node],
        mut reaching: Reaching<'a>,
    ) -> Result<(), EditError> {
        for (node, changed) in original.iter().zip(copy) {
            let mut reads = self.locals.clone();
            for id in node.used() {
                if let Some(port) = self
                    .initial
                    .get(&id)
                    .filter(|_| !reaching.definite.contains(&id))
                {
                    let (key, _) = self
                        .locals
                        .get_key_value(&id)
                        .expect("writable declaration");
                    if reaching.possible.contains(&id) {
                        if !self.seedable.contains(&id) {
                            return Err(refuse(SharedInitialValue(id)));
                        }
                        self.seeded.insert(*key);
                    } else {
                        reads.insert(*key, *port);
                    }
                }
            }
            loop_edit::rename_occurrence(changed, self.identities, &reads, self.locals, true)
                .map_err(|_| refuse(InvalidReplacement))?;
            for (branch, arm) in node.arms() {
                let mut incoming = reaching.clone();
                if matches!(node, Node::ForEach { .. }) {
                    incoming
                        .possible
                        .extend(all_nodes(arm).flat_map(Node::written));
                }
                self.sequence(
                    arm,
                    changed.branch_mut(branch).expect("same node"),
                    incoming,
                )?;
            }
            let single = std::slice::from_ref(node);
            Walk::Values.through(self.source, single, &mut reaching.definite)?;
            reaching
                .possible
                .extend(all_nodes(single).flat_map(Node::written));
        }
        Ok(())
    }
}

type Live = HashSet<Id>;

struct Cut<'a> {
    last: &'a Id,
    after: Live,
}

// Backward liveness. Try's catch sees the state from before the attempt, and
// a loop continues either at the next round or after the loop.
fn live_before(
    document: &WorkflowDocument,
    body: &[Node],
    mut live: Live,
    jumps: Option<(&Live, &Live)>,
    cut: &mut Option<Cut<'_>>,
) -> Live {
    for node in body.iter().rev() {
        if let Some(cut) = cut.as_mut().filter(|cut| cut.last == node.id()) {
            cut.after.clone_from(&live);
        }
        match node {
            Node::Control { kind, .. } => {
                live = match (kind, jumps) {
                    (Control::Break, Some((after, _))) => after.clone(),
                    (Control::Continue, Some((_, next))) => next.clone(),
                    _ => Live::new(),
                };
            }
            Node::ForEach { body, .. } => {
                let after = live;
                let contains_cut = cut
                    .as_ref()
                    .is_some_and(|cut| all_nodes(body).any(|node| node.id() == cut.last));
                let mut head = live_before(
                    document,
                    body,
                    after.clone(),
                    Some((&after, &after)),
                    &mut None,
                );
                for id in node.loop_locals() {
                    head.remove(id);
                }
                head.extend(after.iter().cloned());
                // Each variable's backward transfer only generates, kills, or
                // forwards its own liveness. One expansion closes the back edge.
                if contains_cut {
                    live_before(document, body, head.clone(), Some((&after, &head)), cut);
                }
                live = head;
            }
            Node::Try {
                body, catch_body, ..
            } => {
                let caught = live_before(document, catch_body, live.clone(), jumps, cut);
                live = live_before(document, body, live, jumps, cut);
                live.extend(caught);
            }
            Node::If {
                then_body,
                else_body,
                ..
            }
            | Node::IfV2 {
                then_body,
                else_body,
                ..
            } => {
                let other = live_before(document, else_body, live.clone(), jumps, cut);
                live = live_before(document, then_body, live, jumps, cut);
                live.extend(other);
            }
            Node::Call { subflow, .. }
                if document.signature(subflow).is_some_and(|s| !s.returns) =>
            {
                live.clear()
            }
            _ => {
                for id in node.written() {
                    live.remove(id);
                }
            }
        }
        live.extend(node.used());
    }
    live
}

fn table_results(document: &WorkflowDocument) -> Live {
    fn walk(body: &[Node], looped: bool, made: &mut Live, used: &mut Live) {
        for node in body {
            if looped {
                used.extend(node.written().cloned());
            } else {
                made.extend(node.written().cloned());
            }
            used.extend(node.used());
            for (_, arm) in node.arms() {
                walk(
                    arm,
                    looped || matches!(node, Node::ForEach { .. }),
                    made,
                    used,
                );
            }
        }
    }

    let mut made = Live::new();
    let mut used = Live::new();
    walk(document.body(), false, &mut made, &mut used);
    document
        .variables()
        .iter()
        .filter(|var| {
            var.ty == Scalar::DataTable
                && var.scope == Scope::Local
                && made.contains(&var.id)
                && !used.contains(&var.id)
        })
        .map(|var| var.id.clone())
        .collect()
}

// Runtime plans expand Call occurrences. Bound this walk the same way before
// admitting a call that pushes an otherwise valid plan over a structural cap.
fn check_plan_limit(document: &WorkflowDocument) -> Result<(), EditError> {
    // runtime_v1::MAX_NODES counts expanded steps, including the calls themselves.
    let mut left = 256;
    let mut stack: Vec<_> = document.body().iter().map(|node| (0, node)).collect();
    while let Some((depth, node)) = stack.pop() {
        if depth > MAX_CONTROL_DEPTH || left == 0 {
            return Err(refuse(PlanLimit));
        }
        left -= 1;
        for (_, arm) in node.arms() {
            if depth == MAX_CONTROL_DEPTH {
                return Err(refuse(PlanLimit));
            }
            stack.extend(arm.iter().map(|node| (depth + 1, node)));
        }
        if let Node::Call { subflow, .. } = node {
            if depth == MAX_CONTROL_DEPTH {
                return Err(refuse(PlanLimit));
            }
            let called = document
                .subflow(subflow)
                .ok_or_else(|| refuse(InvalidReplacement))?;
            stack.extend(called.document.body().iter().map(|node| (depth + 1, node)));
        }
    }
    Ok(())
}
