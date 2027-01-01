//! Several steps at once, also from different branches: remove, move and put
//! copies of them somewhere. Each is one edit with one Undo, or none at all.
use super::{
    all_nodes, body_at, loop_edit, workflow::StepBlock, Action, EditError, EditorSession, Id,
    InsertionSlot, Node, Scalar, Scope, UndoEntry, Variable, WorkflowDocument,
};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// More than this at once is refused, and nothing changes.
pub const MAX_STEPS_AT_ONCE: usize = 1000;

/// The name and the switch that the user gave to a step.
pub(crate) type Labels = Vec<(Id, Map<String, Value>)>;

/// Steps taken from one workflow, in their order. Only a workflow gives them, so
/// they hold nothing that was not checked there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CopiedSteps {
    workflow: Id,
    callees: HashMap<Id, Arc<()>>,
    // Undo can restore another port under the same ID even when the
    // replacement happened before Copy. Check only the mapped ports.
    ports: HashMap<(Id, Id), Arc<()>>,
    callers: HashMap<Id, Arc<()>>,
    // reading() has no live document. Share the possible Call argument
    // identities across remaps without reserving unrelated declarations.
    argument_targets: Arc<HashMap<Id, Arc<()>>>,
    nodes: Vec<Node>,
    /// What the steps declare or write, as it was.
    variables: Vec<Variable>,
    pub(crate) new_tables: bool,
    pub(crate) labels: Labels,
    /// The blocks that were taken as a whole.
    pub(crate) blocks: Vec<StepBlock>,
}

impl CopiedSteps {
    /// Every step in the order of the workflow, those inside another one after it.
    pub fn ids(&self) -> impl Iterator<Item = &Id> {
        let mut pending: Vec<_> = self.nodes.iter().rev().collect();
        std::iter::from_fn(move || {
            let node = pending.pop()?;
            let inner: Vec<_> = node.children().collect();
            pending.extend(inner.into_iter().rev());
            Some(node.id())
        })
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn workflow(&self) -> &Id {
        &self.workflow
    }

    /// The same steps, reading `to` where they read `from`: for a copy in a
    /// branch that has another table before it. What the steps make themselves
    /// stays what it is.
    pub fn reading(&self, from: &Id, to: &Id) -> Result<Self, EditError> {
        if all_nodes(&self.nodes).any(|node| node.written().any(|made| made == from)) {
            return Err(EditError::InvalidBinding);
        }
        let same: HashMap<_, _> = self.ids().map(|id| (id, id)).collect();
        let other = HashMap::from([(from, to)]);
        let mut steps = self.clone();
        for node in &mut steps.nodes {
            loop_edit::rename_copy(node, &same, &other, true)?;
        }
        // Writes were excluded above, so every Call binding to `from`
        // was an argument and has now moved to `to`.
        if steps.callers.remove(from).is_some() {
            let token = self
                .argument_targets
                .get(to)
                .ok_or(EditError::InvalidBinding)?;
            steps.callers.insert(to.clone(), token.clone());
        }
        Ok(steps)
    }

    /// The variables that a copy at this time needs anew: what its loops declare,
    /// and every result that a step of the workflow still writes. A result that
    /// the workflow around the steps works with as well stays the same one,
    /// except for a table: two steps never fill one table by a copy.
    pub fn declares<'a>(&'a self, document: &'a WorkflowDocument) -> Vec<&'a Variable> {
        let inner: HashSet<_> = all_nodes(&self.nodes)
            .flat_map(|node| node.loop_locals())
            .collect();
        let made: HashSet<_> = all_nodes(&self.nodes).flat_map(Node::written).collect();
        let still: HashSet<_> = all_nodes(document.body()).flat_map(Node::written).collect();
        let copied: HashSet<_> = self.ids().collect();
        let around: HashSet<_> = all_nodes(document.body())
            .filter(|node| !copied.contains(node.id()))
            .flat_map(|node| node.used().into_iter().chain(node.written().cloned()))
            .collect();
        self.variables
            .iter()
            .filter(|variable| {
                let id = &variable.id;
                variable.scope == Scope::Local
                    && (inner.contains(id)
                        || made.contains(id)
                            && ((self.new_tables && variable.ty == Scalar::DataTable)
                                || still.contains(id)
                                    && (variable.ty == Scalar::DataTable || !around.contains(id))))
            })
            .collect()
    }
}

impl Node {
    /// The variables that the step itself writes.
    pub(crate) fn written(&self) -> impl Iterator<Item = &Id> {
        let (action, call) = match self {
            Self::Action {
                action: Action::Catalog(action),
                ..
            } => (Some(action.bindings().outputs.values()), None),
            Self::Call { outputs, .. } => (None, Some(outputs.values())),
            _ => (None, None),
        };
        action
            .into_iter()
            .flatten()
            .chain(call.into_iter().flatten())
    }

    /// The variables that the step itself reads.
    pub(crate) fn used(&self) -> Vec<Id> {
        let read = |input: &super::Input| match input {
            super::Input::Variable(id) => Some(id.clone()),
            _ => None,
        };
        match self {
            Self::Action {
                action: Action::Catalog(action),
                ..
            } => {
                let inputs = action.bindings().inputs.values().filter_map(read);
                let rules = action.rule_variables().into_iter().map(|(id, _)| id);
                inputs.chain(rules).collect()
            }
            Self::Call { inputs, .. } => inputs
                .values()
                .flat_map(super::Input::call_sources)
                .cloned()
                .collect(),
            Self::IfV2 { condition, .. } => condition.variables().into_iter().cloned().collect(),
            Self::ForEach { items, .. } => vec![items.clone()],
            _ => Vec::new(),
        }
    }
}

/// These steps wherever they stand in `body`, in its order. A step inside
/// another one of them goes with that one and is not named again.
fn topmost<'a>(body: &'a [Node], nodes: &[Id]) -> Result<Vec<&'a Node>, EditError> {
    fn visit<'a>(body: &'a [Node], wanted: &mut HashSet<&Id>, top: &mut Vec<&'a Node>) {
        for node in body {
            if wanted.contains(node.id()) {
                for inside in all_nodes(std::slice::from_ref(node)) {
                    wanted.remove(inside.id());
                }
                top.push(node);
            } else {
                for (_, nodes) in node.arms() {
                    visit(nodes, wanted, top);
                }
            }
        }
    }
    let mut wanted: HashSet<_> = nodes.iter().collect();
    let distinct = wanted.len() == nodes.len();
    let mut top = Vec::new();
    if distinct && !nodes.is_empty() && nodes.len() <= MAX_STEPS_AT_ONCE {
        visit(body, &mut wanted, &mut top);
        if wanted.is_empty() {
            return Ok(top);
        }
    }
    Err(EditError::InvalidScope)
}

/// Take these steps out of `body` and of all branches in it, in their order.
fn take(body: &mut Vec<Node>, top: &HashSet<Id>, taken: &mut Vec<Node>) {
    let mut at = 0;
    while at < body.len() {
        if top.contains(body[at].id()) {
            taken.push(body.remove(at));
            continue;
        }
        for branch in super::Branch::ALL {
            if let Some(inside) = body[at].branch_mut(branch) {
                take(inside, top, taken);
            }
        }
        at += 1;
    }
}

impl EditorSession {
    /// These steps, to put copies of them somewhere. They stand in `scope` or
    /// in a branch inside it.
    pub(crate) fn copy_steps(
        &self,
        scope: &[super::BranchStep],
        nodes: &[Id],
        labels: Labels,
    ) -> Result<CopiedSteps, EditError> {
        let document = self.document();
        let body = super::if_structure::sequence_at(document.body(), scope)?;
        let nodes: Vec<_> = topmost(body, nodes)?.into_iter().cloned().collect();
        let mut ports = HashMap::new();
        let mut callees = HashMap::new();
        let mut callers = HashMap::new();
        let mut has_arguments = false;
        {
            let mut copied = self.copied_call_variables.lock().unwrap();
            for node in all_nodes(&nodes) {
                if let Node::Call {
                    subflow,
                    inputs,
                    outputs,
                    ..
                } = node
                {
                    let arguments = node.used();
                    has_arguments |= !arguments.is_empty();
                    for id in arguments.into_iter().chain(node.written().cloned()) {
                        let token = document
                            .variables
                            .declaration_tokens
                            .get(&id)
                            .ok_or(EditError::InvalidBinding)?;
                        callers.insert(id.clone(), token.clone());
                        copied.callers.insert(id);
                    }
                    let signature = document
                        .signature(subflow)
                        .ok_or(EditError::InvalidBinding)?;
                    callees.insert(subflow.clone(), signature.identity.clone());
                    for id in inputs.keys().chain(outputs.keys()) {
                        let token = signature
                            .port_tokens
                            .get(id)
                            .ok_or(EditError::InvalidBinding)?;
                        ports.insert((subflow.clone(), id.clone()), token.clone());
                        copied.ports.insert(id.clone());
                    }
                }
            }
        }
        let mut argument_targets = HashMap::new();
        if has_arguments {
            for variable in document.variables() {
                let id = &variable.id;
                let token = &document.variables.declaration_tokens[id];
                argument_targets.insert(id.clone(), token.clone());
            }
        }
        let known: HashSet<_> = all_nodes(&nodes)
            .flat_map(|node| node.loop_locals().chain(node.written()))
            .collect();
        let variables = document.variables().iter();
        let variables = variables.filter(|one| known.contains(&one.id)).cloned();
        Ok(CopiedSteps {
            workflow: document.id().clone(),
            callees,
            ports,
            callers,
            argument_targets: Arc::new(argument_targets),
            variables: variables.collect(),
            new_tables: false,
            nodes,
            labels,
            blocks: Vec::new(),
        })
    }

    /// The IDs of these steps and of all inside them.
    pub(crate) fn steps_with_children(
        &self,
        scope: &[super::BranchStep],
        nodes: &[Id],
    ) -> Result<Vec<Id>, EditError> {
        let body = super::if_structure::sequence_at(self.document().body(), scope)?;
        let steps = topmost(body, nodes)?.into_iter();
        let all = steps.flat_map(|step| all_nodes(std::slice::from_ref(step)));
        Ok(all.map(|node| node.id().clone()).collect())
    }

    pub(super) fn delete_steps(
        &mut self,
        scope: &[super::BranchStep],
        nodes: &[Id],
    ) -> Result<(), EditError> {
        self.edit_steps(|document| {
            let body = body_at(&mut document.body, scope)?;
            let top = topmost(body, nodes)?.into_iter();
            let top = top.map(|node| node.id().clone()).collect();
            let mut gone = Vec::new();
            take(body, &top, &mut gone);
            let locals = all_nodes(&gone).flat_map(|node| node.loop_locals());
            document.variables.remove(&locals.collect());
            Ok(())
        })
    }

    /// The steps come together at the gap, in the order they have now, from
    /// wherever they are. None goes into itself.
    pub(super) fn move_steps(
        &mut self,
        slot: InsertionSlot,
        nodes: &[Id],
    ) -> Result<(), EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        self.edit_steps(|document| {
            let top = topmost(&document.body, nodes)?.into_iter();
            let top: HashSet<_> = top.map(|node| node.id().clone()).collect();
            // In a branch of a step that moves, there is no place to go to.
            if slot.scope.iter().any(|step| top.contains(&step.parent)) {
                return Err(EditError::InvalidScope);
            }
            let body = body_at(&mut document.body, &slot.scope)?;
            let gap = slot.index_in(body)?;
            let before = body[..gap].iter();
            let at = gap - before.filter(|node| top.contains(node.id())).count();
            let mut taken = Vec::new();
            take(&mut document.body, &top, &mut taken);
            let body = body_at(&mut document.body, &slot.scope)?;
            body.splice(at..at, taken);
            Ok(())
        })
    }

    /// `ids` pairs every step of the copy with a fresh ID, and `locals` each
    /// variable of [`CopiedSteps::declares`] with a fresh one of its kind.
    pub(super) fn insert_steps(
        &mut self,
        slot: InsertionSlot,
        steps: CopiedSteps,
        ids: Vec<(Id, Id)>,
        locals: Vec<(Id, Variable)>,
    ) -> Result<(), EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        if steps.workflow != self.document.id {
            return Err(EditError::WrongWorkflow);
        }
        for ((subflow, id), original) in &steps.ports {
            let current = self
                .document
                .signature(subflow)
                .and_then(|s| s.port_tokens.get(id));
            if !current.is_some_and(|token| Arc::ptr_eq(original, token)) {
                return Err(EditError::InvalidBinding);
            }
        }
        for (subflow, original) in &steps.callees {
            if !self
                .document
                .signature(subflow)
                .is_some_and(|current| Arc::ptr_eq(original, &current.identity))
            {
                return Err(EditError::WrongWorkflow);
            }
        }
        let fresh_ids: HashMap<_, _> = ids.iter().map(|(old, new)| (old, new)).collect();
        let fresh_locals: HashMap<_, _> = locals.iter().map(|(old, one)| (old, &one.id)).collect();
        let needed = steps.declares(&self.document);
        if fresh_ids.len() != ids.len()
            || steps.ids().count() != ids.len()
            || fresh_locals.len() != locals.len()
            || needed.len() != locals.len()
            || needed.iter().any(|old| {
                !locals
                    .iter()
                    .any(|(id, new)| *id == old.id && new.ty == old.ty && new.scope == old.scope)
            })
        {
            return Err(EditError::InvalidBinding);
        }
        // A result or loop item created by the copy has a fresh declaration.
        // Every binding left external must still name the original one.
        for (id, original) in &steps.callers {
            if !fresh_locals.contains_key(id)
                && !self
                    .document
                    .variables
                    .declaration_tokens
                    .get(id)
                    .is_some_and(|current| Arc::ptr_eq(original, current))
            {
                return Err(EditError::InvalidBinding);
            }
        }
        let mut copies = steps.nodes.clone();
        for copy in &mut copies {
            loop_edit::rename_copy(copy, &fresh_ids, &fresh_locals, true)?;
        }
        let mut candidate = self.detached();
        for (_, local) in &locals {
            if candidate.parent_ids.contains(&local.id) {
                return Err(EditError::InvalidId);
            }
            candidate.validate_new_local(local)?;
            candidate.push_local(local.clone());
        }
        let mut seen = HashSet::new();
        for node in all_nodes(&copies) {
            let id = node.id();
            if !seen.insert(id)
                || id == candidate.document.id()
                || candidate.document.uses_id(id)
                || candidate.parent_ids.contains(id)
            {
                return Err(EditError::DuplicateNode(id.clone()));
            }
        }
        let document = candidate.document;
        self.edit_steps(move |now| {
            *now = document;
            let body = body_at(&mut now.body, &slot.scope)?;
            let at = slot.index_in(body)?;
            body.splice(at..at, copies);
            Ok(())
        })
    }

    /// The whole edit, or nothing of it.
    fn edit_steps(
        &mut self,
        edit: impl FnOnce(&mut WorkflowDocument) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let mut changed = self.document.clone();
        edit(&mut changed)?;
        if changed == self.document {
            return Ok(());
        }
        self.record_document(changed)
    }

    /// The name itself is with the draft, which gives it back on Undo. Here the
    /// edit takes its place among the others.
    pub(super) fn rename_step(&mut self, node: &Id) -> Result<(), EditError> {
        if !all_nodes(&self.document.body).any(|one| one.id() == node) {
            return Err(EditError::InvalidScope);
        }
        self.mark_edit()
    }

    /// An edit of what the draft keeps beside the document.
    pub(super) fn mark_edit(&mut self) -> Result<(), EditError> {
        self.record_document(self.document.clone())
    }

    pub(super) fn record_document(&mut self, changed: WorkflowDocument) -> Result<(), EditError> {
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        let before = std::mem::replace(&mut self.document, changed);
        self.record_edit(revision, state, UndoEntry::Document(Box::new(before)));
        Ok(())
    }
}
