//! Exact typed If authoring facts. This is not an executor or a provider grant.

use super::prior_text::{slot_cursor, Cursor, Sequence};
use super::subflow::{publish_call, Walk};
use super::{
    all_nodes, Action, Branch, EditError, EditorSession, Id, Input, InsertionSlot, Node, Scalar,
    Scope, Variable, WorkflowDocument,
};
use crate::workflow::if_rules::IfRules;
use lensweft_catalog::{self as catalog, Choices, FieldType, Kind, Role};
use std::collections::HashSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IfV2Condition {
    Literal(bool),
    Variable(Id),
    Rules(IfRules),
}

impl IfV2Condition {
    /// Every variable this condition reads.
    pub fn variables(&self) -> Vec<&Id> {
        match self {
            Self::Literal(_) => Vec::new(),
            Self::Variable(id) => vec![id],
            Self::Rules(rules) => rules.variables().collect(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum IfV2Target<'a> {
    Insert(&'a InsertionSlot),
    Saved {
        workflow: &'a Id,
        revision: u64,
        node: &'a Id,
    },
}

impl EditorSession {
    /// Exact Boolean references visible at the pinned coordinate, in declaration
    /// order. This is a read-only authoring query, not an Apply ticket or a value.
    pub fn if_v2_sources(&self, target: IfV2Target<'_>) -> Result<Vec<&Id>, EditError> {
        let document = self.document();
        let (cursor, self_id) = match target {
            IfV2Target::Insert(slot) => {
                self.check_target(&slot.workflow, slot.revision)?;
                if !slot.scope.is_empty()
                    && !slot
                        .scope
                        .iter()
                        .any(|step| !matches!(step.branch, Branch::Then | Branch::Else))
                {
                    return Err(EditError::InvalidScope);
                }
                (slot_cursor(document, slot)?, None)
            }
            IfV2Target::Saved {
                workflow,
                revision,
                node,
            } => {
                self.check_target(workflow, revision)?;
                let Some(Node::IfV2 { id, .. }) =
                    all_nodes(document.body()).find(|candidate| candidate.id() == node)
                else {
                    return Err(EditError::InvalidScope);
                };
                (Cursor::Before(id), Some(id))
            }
        };
        let mut captured = None;
        validate_sequence(
            document,
            document.body(),
            &mut HashSet::new(),
            Sequence::Root,
            0,
            &mut |here, available| {
                if here == cursor {
                    captured = Some(available.clone());
                }
            },
        )?;
        let available = captured.ok_or(EditError::InvalidScope)?;
        Ok(document
            .variables()
            .iter()
            .filter(|variable| {
                self_id != Some(&variable.id) && reference_is_available(variable, &available)
            })
            .map(|variable| &variable.id)
            .collect())
    }
}

pub(super) fn is_present(document: &WorkflowDocument) -> bool {
    all_nodes(document.body()).any(|node| matches!(node, Node::IfV2 { .. }))
}

pub(super) fn validate(document: &WorkflowDocument) -> Result<(), EditError> {
    if !is_present(document) {
        return Ok(());
    }
    validate_sequence(
        document,
        document.body(),
        &mut HashSet::new(),
        Sequence::Root,
        0,
        &mut |_, _| {},
    )
}

fn reference_is_available(variable: &Variable, available: &HashSet<&Id>) -> bool {
    variable.ty == Scalar::Boolean
        && (variable.scope == Scope::Input || available.contains(&variable.id))
}

fn declared<'a>(document: &'a WorkflowDocument, id: &Id) -> Option<&'a Variable> {
    document
        .variables
        .by_id
        .get(id)
        .map(|index| &document.variables.ordered[*index])
}

/// Recognize only authored outputs that already have an exact Boolean Catalog
/// contract. No new callable action, file access, prompt, or execution permission.
fn approved_boolean_destination<'a>(
    document: &WorkflowDocument,
    action: &'a super::CatalogAction,
) -> Option<&'a Id> {
    let key = match (action.id, action.version) {
        (catalog::TEXT_COMPARE_ID, 1) => {
            // Construction and the separate prior Text guard already proved
            // the canonical input contract. Only this exact output is new.
            let [_, _, _, result] = catalog::text_compare_fields()?;
            return action.bindings().outputs.get(result.key);
        }
        (crate::SET_VARIABLE_ID, crate::SET_VARIABLE_SCALAR_VERSION)
        | crate::formula::FORMULA_STEP => {
            // Shape and same-type destination are proved at document admission.
            let id = action.bindings().outputs.get("value")?;
            return (declared(document, id)?.ty == Scalar::Boolean).then_some(id);
        }
        (id, version)
            if super::prior_text::structured_producer_type(id, version, "result")
                == Some(Scalar::Boolean) =>
        {
            "result"
        }
        ("file.exists", 1) => {
            // A loaded blank opaque path remains editable, but cannot prove
            // this new If reference. Never normalize the original path bytes.
            match action.bindings().inputs.get("path") {
                Some(Input::FilePath(path)) if Input::file_path_literal_allowed(path, None) => {}
                Some(Input::Variable(_)) => {}
                _ => return None,
            }
            "exists"
        }
        (catalog::SYSTEM_CONFIRM_ID, catalog::SYSTEM_CONFIRM_AUTHORING_VERSION) => "approved",
        _ => return None,
    };
    let entry = catalog::resolve(action.id, Some(action.version)).ok()?;
    let Kind::Action(descriptor) = &entry.kind else {
        return None;
    };
    descriptor.fields.iter().find(|field| {
        field.key == key
            && field.role == Role::Output
            && field.ty == FieldType::Boolean
            && field.required
            && field.choices == Choices::Unspecified
    })?;
    action.bindings().outputs.get(key)
}

/// Apply what one Catalog step proves, or revokes, about its destinations.
fn publish_outputs<'a>(
    document: &WorkflowDocument,
    action: &'a super::CatalogAction,
    available: &mut HashSet<&'a Id>,
) -> Result<(), EditError> {
    let approved: Vec<_> = if (action.id, action.version) == crate::script::SCRIPT_STEP {
        // Same as the formula: admission proved the types.
        let outputs = action.bindings().outputs.values();
        let yes_no = |id: &&Id| declared(document, id).is_some_and(|it| it.ty == Scalar::Boolean);
        outputs.filter(yes_no).collect()
    } else {
        let one = approved_boolean_destination(document, action);
        one.into_iter().collect()
    };
    for id in action.bindings().outputs.values() {
        // Any unrelated write revokes earlier evidence for that ID.
        available.remove(id);
    }
    for id in approved {
        if !declared(document, id).is_some_and(|variable| {
            variable.ty == Scalar::Boolean && matches!(variable.scope, Scope::Local | Scope::Output)
        }) {
            return Err(EditError::InvalidScope);
        }
        available.insert(id);
    }
    Ok(())
}

/// The Booleans that have a value after every way through the document.
pub(super) fn facts_at_end(document: &WorkflowDocument) -> Result<HashSet<&Id>, EditError> {
    let mut available = HashSet::new();
    facts_after(document, document.body(), &mut available, 0)?;
    Ok(available)
}

/// The facts left after `body`, without checking its conditions. Every node is
/// visited once, so checking nested loops stays bounded by the control depth.
fn facts_after<'a>(
    document: &WorkflowDocument,
    body: &'a [Node],
    available: &mut HashSet<&'a Id>,
    depth: usize,
) -> Result<(), EditError> {
    if depth > crate::workflow::MAX_JSON_DEPTH {
        return Err(EditError::InvalidScope);
    }
    for node in body {
        if let Node::Action {
            action: Action::Catalog(action),
            ..
        } = node
        {
            publish_outputs(document, action, available)?;
        } else if let Node::Call {
            subflow, outputs, ..
        } = node
        {
            publish_call(document, subflow, outputs, available, Walk::Conditions);
        } else if let Node::ForEach { body, .. } = node {
            let mut inside = available.clone();
            facts_after(document, body, &mut inside, depth + 1)?;
            available.retain(|id| inside.contains(id));
        } else if let Node::Try {
            body, catch_body, ..
        } = node
        {
            let mut caught = available.clone();
            facts_after(document, body, available, depth + 1)?;
            facts_after(document, catch_body, &mut caught, depth + 1)?;
            available.retain(|id| caught.contains(id));
        } else if let Some((then_body, else_body)) = node.if_branches() {
            let mut other = available.clone();
            facts_after(document, then_body, available, depth + 1)?;
            facts_after(document, else_body, &mut other, depth + 1)?;
            available.retain(|id| other.contains(id));
        }
    }
    Ok(())
}

fn validate_sequence<'a>(
    document: &WorkflowDocument,
    body: &'a [Node],
    available: &mut HashSet<&'a Id>,
    location: Sequence<'a>,
    depth: usize,
    observe: &mut impl FnMut(Cursor<'a>, &HashSet<&'a Id>),
) -> Result<(), EditError> {
    if depth > crate::workflow::MAX_JSON_DEPTH {
        return Err(EditError::InvalidScope);
    }
    for node in body {
        observe(Cursor::Before(node.id()), available);
        if let Node::Action {
            action: Action::Catalog(action),
            ..
        } = node
        {
            publish_outputs(document, action, available)?;
        }
        if let Node::Call {
            subflow, outputs, ..
        } = node
        {
            publish_call(document, subflow, outputs, available, Walk::Conditions);
        }
        if let Node::IfV2 {
            id,
            condition: IfV2Condition::Variable(source),
            ..
        } = node
        {
            if id == source
                || !declared(document, source)
                    .is_some_and(|variable| reference_is_available(variable, available))
            {
                return Err(EditError::UnavailableBinding {
                    node: id.clone(),
                    variable: source.clone(),
                });
            }
        }
        // Whether their values are there is part of the walk over all reads.
        if let Node::IfV2 {
            condition: IfV2Condition::Rules(rules),
            ..
        } = node
        {
            rules.check_in(document)?;
        }
        if let Node::ForEach { id, body, .. } = node {
            // A later round starts with what the previous one left behind.
            let mut after = available.clone();
            facts_after(document, body, &mut after, depth + 1)?;
            let mut inside = available.clone();
            inside.retain(|id| after.contains(id));
            validate_sequence(
                document,
                body,
                &mut inside,
                Sequence::Branch {
                    parent: id,
                    branch: Branch::Body,
                },
                depth + 1,
                observe,
            )?;
            available.retain(|id| inside.contains(id));
        }
        if let Node::Try {
            id,
            body,
            catch_body,
            ..
        } = node
        {
            let mut caught = available.clone();
            for (branch, nodes, facts) in [
                (Branch::Try, body, &mut *available),
                (Branch::Catch, catch_body, &mut caught),
            ] {
                let location = Sequence::Branch { parent: id, branch };
                validate_sequence(document, nodes, facts, location, depth + 1, observe)?;
            }
            available.retain(|id| caught.contains(id));
        }
        if let Some((then_body, else_body)) = node.if_branches() {
            let mut then_available = available.clone();
            let mut else_available = available.clone();
            validate_sequence(
                document,
                then_body,
                &mut then_available,
                Sequence::Branch {
                    parent: node.id(),
                    branch: Branch::Then,
                },
                depth + 1,
                observe,
            )?;
            validate_sequence(
                document,
                else_body,
                &mut else_available,
                Sequence::Branch {
                    parent: node.id(),
                    branch: Branch::Else,
                },
                depth + 1,
                observe,
            )?;
            // A literal condition cannot exempt the untaken arm from admission.
            then_available.retain(|id| else_available.contains(id));
            *available = then_available;
        }
    }
    observe(Cursor::End(location), available);
    Ok(())
}
