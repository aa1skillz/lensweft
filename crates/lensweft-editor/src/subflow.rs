//! Steps with a name of their own, kept in the workflow that calls them.
//!
//! A subflow is a small workflow: its Workflow Inputs are what goes in, its
//! Workflow Outputs what comes out. Nothing else of the caller is seen inside.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::{
    all_nodes, if_v2, prior_text, Callees, DocumentScope, EditError, Id, Input, Node, Scalar,
    Scope, Variable, Variables, WorkflowDocument,
};

/// The most subflows of one workflow.
pub const MAX_SUBFLOWS: usize = 64;

/// The document has the identity of the subflow, which a call names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Subflow {
    pub name: String,
    pub document: WorkflowDocument,
    pub(crate) look: Look,
}

/// How its flowchart is drawn, and the names that its steps were given.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Look {
    pub layout: Value,
    pub nodes: HashMap<Id, Map<String, Value>>,
}

impl Subflow {
    /// Only the workflow counts its edits.
    pub(crate) const REVISION: u64 = 1;

    /// A subflow without steps, to add with `Command::SetSubflows`.
    pub fn new(id: Id, name: String) -> Result<Self, EditError> {
        Ok(Self {
            name,
            document: WorkflowDocument::from_projected(
                id,
                Self::REVISION,
                Vec::new(),
                Vec::new(),
                Callees::Before(Vec::new()),
                false,
            )?,
            look: Look {
                layout: json!({"positions": {}}),
                nodes: HashMap::new(),
            },
        })
    }

    fn calls(&self) -> impl Iterator<Item = (&Id, &Id)> {
        calls(self.document.body())
    }
}

/// Every call with the subflow that it names.
fn calls(body: &[Node]) -> impl Iterator<Item = (&Id, &Id)> {
    all_nodes(body).filter_map(|node| match node {
        Node::Call { id, subflow, .. } => Some((id, subflow)),
        _ => None,
    })
}

/// What a call has to know of a subflow.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Signature {
    pub(crate) identity: Arc<()>,
    pub(crate) port_tokens: HashMap<Id, Arc<()>>,
    pub(crate) returns: bool,
    id: Id,
    inputs: Vec<Variable>,
    outputs: Vec<SubflowOutput>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SubflowOutput {
    variable: Variable,
    /// Every way through the subflow gives it a value, as far as `prior_text`
    /// and `if_v2` can tell. They follow different kinds of steps.
    read: bool,
    condition: bool,
    definite: bool,
}

/// Which of the two walks over the steps asks.
#[derive(Clone, Copy)]
pub(crate) enum Walk {
    Reads,
    Conditions,
    Values,
}

impl Signature {
    pub(crate) fn of(document: &WorkflowDocument) -> Result<Self, EditError> {
        let reads = prior_text::facts_at_end(document)?;
        let conditions = if_v2::facts_at_end(document)?;
        let definite = Walk::Values.at_end(document)?;
        let of = |scope| {
            let variables = document.variables().iter();
            variables.filter(move |v| v.scope == scope).cloned()
        };
        Ok(Self {
            id: document.id().clone(),
            identity: document.identity.clone(),
            returns: document.falls_through(document.body()),
            port_tokens: document
                .variables()
                .iter()
                .filter(|v| matches!(v.scope, Scope::Input | Scope::Output))
                .map(|v| {
                    (
                        v.id.clone(),
                        document.variables.declaration_tokens[&v.id].clone(),
                    )
                })
                .collect(),
            inputs: of(Scope::Input).collect(),
            outputs: of(Scope::Output)
                .map(|variable| SubflowOutput {
                    read: reads.contains(&variable.id),
                    condition: conditions.contains(&variable.id),
                    definite: definite.contains(&variable.id),
                    variable,
                })
                .collect(),
        })
    }

    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn inputs(&self) -> &[Variable] {
        &self.inputs
    }

    pub fn outputs(&self) -> impl Iterator<Item = &Variable> {
        self.outputs.iter().map(|output| &output.variable)
    }
}

impl WorkflowDocument {
    /// The subflows of this workflow, each after the ones that it calls.
    pub fn subflows(&self) -> &[Subflow] {
        match &self.scope {
            DocumentScope::Workflow(subflows) => subflows,
            DocumentScope::Subflow => &[],
        }
    }

    pub fn subflow(&self, id: &Id) -> Option<&Subflow> {
        self.subflows().iter().find(|sub| sub.document.id() == id)
    }

    pub(super) fn subflow_mut(&mut self, id: &Id) -> Option<&mut Subflow> {
        let DocumentScope::Workflow(subflows) = &mut self.scope else {
            return None;
        };
        subflows.iter_mut().find(|sub| sub.document.id() == id)
    }

    /// What a step of this document may call.
    pub fn callable(&self) -> &[Signature] {
        &self.callable
    }

    /// Whether a step here or in a subflow has this ID.
    pub fn has_step(&self, id: &Id) -> bool {
        let inside = self.subflows().iter().map(|subflow| &subflow.document);
        std::iter::once(self)
            .chain(inside)
            .any(|document| all_nodes(document.body()).any(|node| node.id() == id))
    }

    /// Whether anything in the file has this ID. A new one must be free.
    pub fn uses_id(&self, id: &Id) -> bool {
        let inside = self.subflows().iter().map(|subflow| &subflow.document);
        let variable = |document: &Self| document.variables.by_id.contains_key(id);
        self.has_step(id) || variable(self) || inside.clone().any(|d| d.id() == id || variable(d))
    }

    /// What a step of the subflow `id` may call: all others that do not come
    /// back to it.
    pub(crate) fn callable_in(&self, id: &Id) -> Vec<Signature> {
        // A subflow stands after the ones that it calls.
        let mut back = HashSet::from([id]);
        for subflow in self.subflows() {
            if subflow.calls().any(|(_, called)| back.contains(called)) {
                back.insert(subflow.document.id());
            }
        }
        let others = self.callable.iter();
        others
            .filter(|one| !back.contains(&one.id))
            .cloned()
            .collect()
    }

    /// This subflow, with more that it may call than the ones before it.
    pub(crate) fn opened(&self, callable: Vec<Signature>) -> Self {
        Self {
            callable,
            ..self.clone()
        }
    }

    /// This workflow with other subflows. A call keeps what its subflow still
    /// has; one without its subflow is refused.
    pub(crate) fn with_subflows(&self, mut wanted: Vec<Subflow>) -> Result<Self, EditError> {
        if self.is_subflow() {
            return if wanted.is_empty() {
                Ok(self.clone())
            } else {
                Err(EditError::InvalidScope)
            };
        }
        // A draft can hold defaults, but v1 only stores them on root inputs.
        if wanted
            .iter()
            .any(|one| !one.document.variables.saved.is_empty())
        {
            return Err(EditError::InvalidScope);
        }
        let exists: HashSet<_> = wanted.iter().map(|one| one.document.id().clone()).collect();
        let bodies =
            std::iter::once(self.body()).chain(wanted.iter().map(|one| one.document.body()));
        for body in bodies {
            if let Some((call, _)) = calls(body).find(|(_, called)| !exists.contains(called)) {
                return Err(EditError::SubflowInUse { call: call.clone() });
            }
        }
        let mut arranged = Vec::with_capacity(wanted.len());
        let mut known: Vec<Signature> = Vec::with_capacity(wanted.len());
        let mut stale_mapping = false;
        while !wanted.is_empty() {
            let ready = |one: &Subflow| {
                one.calls()
                    .all(|(_, called)| known.iter().any(|before| &before.id == called))
            };
            let next = wanted
                .iter()
                .position(ready)
                .ok_or(EditError::SubflowCycle)?;
            let mut subflow = wanted.remove(next);
            let rebuilt = subflow.document.rebuilt(Callees::Before(known.clone()))?;
            // A pending sibling may contain Calls the parent has never seen.
            // Compare before replacing the signatures those Calls were authored against.
            stale_mapping |= !subflow.document.keeps_mapped_ports(&rebuilt);
            subflow.document = rebuilt;
            subflow.document.revision = Subflow::REVISION;
            known.push(Signature::of(&subflow.document)?);
            arranged.push(subflow);
        }
        // Keep missing or incompatible binding diagnostics ahead of identity errors.
        let changed = self.rebuilt(Callees::Own(arranged))?;
        if stale_mapping {
            return Err(EditError::InvalidId);
        }
        Ok(changed)
    }

    fn keeps_mapped_ports(&self, rebuilt: &Self) -> bool {
        all_nodes(self.body()).all(|node| {
            let Node::Call {
                subflow,
                inputs,
                outputs,
                ..
            } = node
            else {
                return true;
            };
            let original = self.signature(subflow);
            let replacement = rebuilt.signature(subflow);
            inputs.keys().chain(outputs.keys()).all(|id| {
                original
                    .and_then(|s| s.port_tokens.get(id))
                    .zip(replacement.and_then(|s| s.port_tokens.get(id)))
                    .is_some_and(|(old, new)| std::sync::Arc::ptr_eq(old, new))
            })
        })
    }

    /// All checks of a document again against the resulting callee signatures.
    fn rebuilt(&self, callees: Callees) -> Result<Self, EditError> {
        let variables = self.variables.ordered.clone();
        // The table forms in it were admitted when it was opened or edited.
        let mut rebuilt = Self::from_projected(
            self.id.clone(),
            self.revision,
            self.body.clone(),
            variables,
            callees,
            true,
        )?
        .with_saved_values(self.variables.saved.clone())?;
        rebuilt.identity.clone_from(&self.identity);
        rebuilt
            .variables
            .declaration_tokens
            .clone_from(&self.variables.declaration_tokens);
        Ok(rebuilt)
    }

    pub(crate) fn signature(&self, id: &Id) -> Option<&Signature> {
        self.callable.iter().find(|one| &one.id == id)
    }
}

/// The signatures of `subflows`. A subflow may call only one before it, so none
/// can come back to itself. IDs of steps, variables and subflows are unique in
/// the whole workflow: an event or a mark needs no more than the ID.
pub(crate) fn signatures(
    workflow: &Id,
    body: &[Node],
    variables: &Variables,
    subflows: &[Subflow],
) -> Result<Vec<Signature>, EditError> {
    if subflows.is_empty() {
        return Ok(Vec::new());
    }
    if subflows.len() > MAX_SUBFLOWS {
        return Err(EditError::InvalidScope);
    }
    let mut nodes: HashSet<_> = all_nodes(body).map(Node::id).collect();
    let mut values: HashSet<_> = variables.by_id.keys().collect();
    let mut known = Vec::with_capacity(subflows.len());
    let mut names = HashSet::from([workflow]);
    for Subflow { document, .. } in subflows {
        if !document.is_subflow() || document.callable != known {
            return Err(EditError::InvalidScope);
        }
        if !names.insert(document.id()) {
            return Err(EditError::InvalidScope);
        }
        for node in all_nodes(document.body()) {
            if !nodes.insert(node.id()) {
                return Err(EditError::DuplicateNode(node.id().clone()));
            }
        }
        if !document.variables().iter().all(|v| values.insert(&v.id)) {
            return Err(EditError::InvalidScope);
        }
        known.push(Signature::of(document)?);
    }
    Ok(known)
}

fn literal_type(input: &Input) -> Option<Scalar> {
    Some(match input {
        Input::TextParts(parts) if crate::message::validate_parts(parts).is_ok() => Scalar::Text,
        Input::Text(text) if text.len() <= crate::SET_VARIABLE_TEXT_MAX_BYTES => Scalar::Text,
        Input::FilePath(path) if !path.trim().is_empty() => Scalar::FilePath,
        Input::FolderPath(path) if !path.trim().is_empty() => Scalar::FolderPath,
        Input::Boolean(_) => Scalar::Boolean,
        Input::Integer(_) => Scalar::Integer,
        Input::Date(_) => Scalar::Date,
        _ => return None,
    })
}

/// Each value fits the input that it goes to. One that has no value yet is left
/// to the run, and so is, for the walk over all reads, whether the value is there.
pub(crate) fn check_call(
    variables: &Variables,
    callable: &[Signature],
    subflow: &Id,
    inputs: &BTreeMap<Id, Input>,
    outputs: &BTreeMap<Id, Id>,
) -> Result<(), EditError> {
    let signature = callable.iter().find(|one| &one.id == subflow);
    let signature = signature.ok_or(EditError::InvalidBinding)?;
    let declared = |id: &Id| variables.by_id.get(id).map(|at| &variables.ordered[*at]);
    for (input, value) in inputs {
        let wanted = signature.inputs.iter().find(|wanted| &wanted.id == input);
        if let Input::TextParts(parts) = value {
            for (source, expected) in parts.iter().filter_map(crate::MessagePart::reference) {
                if declared(source).map(|variable| variable.ty) != Some(expected) {
                    return Err(EditError::InvalidBinding);
                }
            }
        }
        let ty = match value {
            Input::Variable(id) => declared(id).map(|variable| variable.ty),
            literal => literal_type(literal),
        };
        if ty.is_none() || ty != wanted.map(|wanted| wanted.ty) {
            return Err(EditError::InvalidBinding);
        }
    }
    // Two results in one variable would leave open which one counts.
    let mut taken = HashSet::new();
    for (output, destination) in outputs {
        let made = signature.outputs().find(|variable| &variable.id == output);
        let made = made.ok_or(EditError::InvalidBinding)?;
        let fits = declared(destination)
            .is_some_and(|variable| variable.ty == made.ty && variable.scope != Scope::Input);
        if !fits || !taken.insert(destination) {
            return Err(EditError::InvalidBinding);
        }
    }
    Ok(())
}

/// Apply what a call proves, or revokes, about the variables it writes.
pub(crate) fn publish_call<'a>(
    document: &WorkflowDocument,
    subflow: &Id,
    outputs: &'a BTreeMap<Id, Id>,
    available: &mut HashSet<&'a Id>,
    walk: Walk,
) {
    let made = document.signature(subflow).map(|one| &one.outputs);
    for (output, destination) in outputs {
        let made = made.and_then(|made| made.iter().find(|one| &one.variable.id == output));
        let always = made.is_some_and(|made| match walk {
            Walk::Reads => made.read,
            Walk::Conditions => made.condition,
            Walk::Values => made.definite,
        });
        if always {
            available.insert(destination);
        } else {
            available.remove(destination);
        }
    }
}

/// Bound the expanded Call occurrences as the runtime does when it builds a plan.
pub(crate) fn within_plan_limit(document: &WorkflowDocument, body: &[Node]) -> bool {
    // runtime_v1::MAX_NODES counts expanded steps, including the calls themselves.
    let mut left = 256;
    let mut stack: Vec<_> = body.iter().map(|node| (0, node)).collect();
    while let Some((depth, node)) = stack.pop() {
        if depth > crate::MAX_CONTROL_DEPTH || left == 0 {
            return false;
        }
        left -= 1;
        for (_, arm) in node.arms() {
            if depth == crate::MAX_CONTROL_DEPTH {
                return false;
            }
            stack.extend(arm.iter().map(|node| (depth + 1, node)));
        }
        if let Node::Call { subflow, .. } = node {
            if depth == crate::MAX_CONTROL_DEPTH {
                return false;
            }
            let Some(called) = document.subflow(subflow) else {
                return false;
            };
            stack.extend(called.document.body().iter().map(|node| (depth + 1, node)));
        }
    }
    true
}
