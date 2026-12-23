//! Narrow Runtime V1 authoring admission for prior-produced Text.
//! Not a runtime executor, general variable mode, or capability grant.
use super::{
    all_nodes, Action, Binding, Branch, Change, Command, EditError, EditorSession, Id, Input,
    InsertionSlot, Node, Scalar, Scope, WorkflowDocument,
};
use lensweft_catalog::{self as catalog, Field, FieldType, Kind, Role};
use std::collections::HashSet;

/// Exact editor coordinate for the prior-produced Text source Picker.
/// Studio must also keep its current document-instance and form-visit pin.
#[derive(Clone, Copy, Debug)]
pub enum PriorTextTarget<'a> {
    Insert(&'a InsertionSlot),
    Saved {
        workflow: &'a Id,
        revision: u64,
        node: &'a Id,
    },
}

/// Read-only authoring availability of a declared variable at one exact
/// supported prior-Text coordinate. Never a selection permit or mutation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriorSourceAvailability {
    AvailablePrior,
    WrongType {
        expected: Scalar,
        actual: Scalar,
    },
    OwnDestination,
    /// Input authoring is a separate existing route; that route decides
    /// whether the current field can offer this variable.
    WorkflowInputSeparate,
    NoDeclaredWriter,
    /// Existing definite-assignment proof is absent; do not infer whether
    /// a later, one-branch or unsupported writer caused that absence.
    NotProvenBefore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriorSourceAdvisory<'a> {
    pub variable: &'a super::Variable,
    pub availability: PriorSourceAvailability,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sequence<'a> {
    Root,
    Branch { parent: &'a Id, branch: Branch },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cursor<'a> {
    Before(&'a Id),
    End(Sequence<'a>),
}

impl EditorSession {
    /// Prior-produced Local/Output Text IDs available at the exact coordinate,
    /// in declaration order. Workflow Inputs are a different, existing mode.
    /// Neither a selection permit nor an edit; Apply revalidates the command.
    pub fn prior_produced_text_sources(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
    ) -> Result<Vec<&Id>, EditError> {
        let document = self.document();
        let (cursor, saved_bindings) = match target {
            PriorTextTarget::Insert(slot) => {
                self.check_target(&slot.workflow, slot.revision)?;
                (slot_cursor(document, slot)?, None)
            }
            PriorTextTarget::Saved {
                workflow,
                revision,
                node,
            } => {
                self.check_target(workflow, revision)?;
                let Some(Node::Action {
                    id,
                    action: Action::Catalog(saved),
                }) = all_nodes(document.body()).find(|candidate| candidate.id() == node)
                else {
                    return Err(EditError::InvalidScope);
                };
                if (saved.id, saved.version) != (action, version) {
                    return Err(EditError::InvalidBinding);
                }
                (Cursor::Before(id), Some(saved.bindings()))
            }
        };
        let entry =
            catalog::resolve(action, Some(version)).map_err(|_| EditError::InvalidBinding)?;
        let Kind::Action(descriptor) = &entry.kind else {
            return Err(EditError::InvalidBinding);
        };
        if !consumer_field(entry.id, descriptor.version, field.key)
            || field.role != Role::Input
            || field.ty != FieldType::Text
            || (entry.id == "text.case" && field.key != "text")
            || !descriptor.fields.iter().any(|row| std::ptr::eq(row, field))
        {
            return Err(EditError::InvalidBinding);
        }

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
                variable.ty == Scalar::Text
                    && matches!(variable.scope, Scope::Local | Scope::Output)
                    && available.contains(&variable.id)
                    && staged_destination != Some(&variable.id)
                    && saved_bindings.is_none_or(|bindings| {
                        !bindings
                            .outputs
                            .values()
                            .any(|destination| destination == &variable.id)
                    })
            })
            .map(|variable| &variable.id)
            .collect())
    }
    /// Explain the exact existing prior-Text source query. The original query
    /// authenticates the field and live insertion/saved coordinate first.
    /// This projection adds reasons, not field, type, scope or Runtime grants.
    pub fn prior_source_advisories(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
    ) -> Result<Vec<PriorSourceAdvisory<'_>>, EditError> {
        use PriorSourceAvailability as A;
        let available: HashSet<_> = self
            .prior_produced_text_sources(target, action, version, field, staged_destination)?
            .into_iter()
            .collect();
        let document = self.document();
        let saved_outputs = match target {
            PriorTextTarget::Insert(_) => None,
            PriorTextTarget::Saved { node, .. } => {
                match all_nodes(document.body()).find(|candidate| candidate.id() == node) {
                    Some(Node::Action {
                        action: Action::Catalog(saved),
                        ..
                    }) => Some(&saved.bindings().outputs),
                    _ => return Err(EditError::InvalidScope),
                }
            }
        };
        // A declared output is not a proof of a usable writer. This scan
        // exists solely to justify the negative no-declared-writer reason.
        let declared_writers: HashSet<_> = all_nodes(document.body())
            .filter_map(|node| match node {
                Node::Action {
                    action: Action::Catalog(action),
                    ..
                } => Some(action.bindings().outputs.values()),
                _ => None,
            })
            .flatten()
            .collect();
        Ok(document
            .variables()
            .iter()
            .map(|variable| {
                let availability = if variable.ty != Scalar::Text {
                    A::WrongType {
                        expected: Scalar::Text,
                        actual: variable.ty,
                    }
                } else if staged_destination == Some(&variable.id)
                    || saved_outputs
                        .is_some_and(|outputs| outputs.values().any(|id| id == &variable.id))
                {
                    A::OwnDestination
                } else if variable.scope == Scope::Input {
                    A::WorkflowInputSeparate
                } else if available.contains(&variable.id) {
                    A::AvailablePrior
                } else if !declared_writers.contains(&variable.id) {
                    A::NoDeclaredWriter
                } else {
                    A::NotProvenBefore
                };
                PriorSourceAdvisory {
                    variable,
                    availability,
                }
            })
            .collect())
    }
}

pub(super) fn slot_cursor<'a>(
    document: &'a WorkflowDocument,
    slot: &InsertionSlot,
) -> Result<Cursor<'a>, EditError> {
    if slot.scope.len() > crate::workflow::MAX_JSON_DEPTH {
        return Err(EditError::InvalidScope);
    }
    let mut body = document.body();
    let mut location = Sequence::Root;
    for step in &slot.scope {
        let parent = body
            .iter()
            .find(|node| node.id() == &step.parent)
            .ok_or(EditError::InvalidScope)?;
        let (then_body, else_body) = parent.if_branches().ok_or(EditError::InvalidScope)?;
        location = Sequence::Branch {
            parent: parent.id(),
            branch: step.branch,
        };
        body = match step.branch {
            Branch::Then => then_body,
            Branch::Else => else_body,
        };
    }
    let index = slot.index_in(body)?;
    Ok(body
        .get(index)
        .map_or(Cursor::End(location), |node| Cursor::Before(node.id())))
}

fn produces_text(action: &str, version: u32) -> bool {
    matches!(
        (action, version),
        ("text.trim" | "text.replace" | "text.case", 1)
    )
}

pub(super) fn consumer_field(action: &str, version: u32, key: &str) -> bool {
    matches!(
        (action, version, key),
        ("text.trim" | "text.case", 1, "text")
            | ("text.replace", 1, "text" | "from" | "to")
            | (catalog::TEXT_COMPARE_ID, 1, "left" | "right")
    )
}

fn catalog_action_has_read(document: &WorkflowDocument, node: &super::CatalogAction) -> bool {
    node.bindings().inputs.iter().any(|(key, input)| {
        consumer_field(node.id, node.version, key) && is_produced_reference(document, input)
    })
}

fn is_produced_reference(document: &WorkflowDocument, input: &Input) -> bool {
    let Input::Variable(id) = input else {
        return false;
    };
    // Unknown IDs also need the guarded path (the ordinary scope check
    // rejects them); this covers an inline prospective Local as well.
    document
        .variables
        .by_id
        .get(id)
        .map(|index| &document.variables.ordered[*index])
        .is_none_or(|variable| variable.scope != Scope::Input)
}

fn action_has_read(document: &WorkflowDocument, action: &Action) -> bool {
    let Action::Catalog(node) = action else {
        return false;
    };
    catalog_action_has_read(document, node)
}

pub(super) fn has_reads(document: &WorkflowDocument) -> bool {
    all_nodes(document.body()).any(|node| {
        matches!(node, Node::Action { action, .. }
        if action_has_read(document, action))
    })
}

pub(super) fn introduces_read(document: &WorkflowDocument, command: &Command) -> bool {
    match command {
        Command::InsertAction { action, .. } | Command::InsertActionWithLocal { action, .. } => {
            action_has_read(document, action)
        }
        Command::SetBinding {
            binding: Binding::Catalog(node),
            ..
        } => catalog_action_has_read(document, node),
        Command::SetBinding {
            binding:
                Binding::Field {
                    action,
                    version,
                    change:
                        Change::Input {
                            key,
                            value: Some(input),
                        },
                },
            ..
        } => consumer_field(action, *version, key) && is_produced_reference(document, input),
        _ => false,
    }
}

pub(super) fn validate(document: &WorkflowDocument) -> Result<(), EditError> {
    if !has_reads(document) {
        return Ok(());
    }
    let mut available = HashSet::new();
    validate_sequence(
        document,
        document.body(),
        &mut available,
        Sequence::Root,
        0,
        &mut |_, _| {},
    )
}

fn validate_sequence<'a>(
    document: &WorkflowDocument,
    nodes: &'a [Node],
    available: &mut HashSet<&'a Id>,
    location: Sequence<'a>,
    depth: usize,
    observe: &mut impl FnMut(Cursor<'a>, &HashSet<&'a Id>),
) -> Result<(), EditError> {
    // The persisted workflow decoder is already depth bounded. The public
    // in-memory constructor must not permit uncontrolled recursion either.
    if depth > crate::workflow::MAX_JSON_DEPTH {
        return Err(EditError::InvalidScope);
    }
    for node in nodes {
        observe(Cursor::Before(node.id()), available);
        match node {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => {
                let bindings = action.bindings();
                for (key, input) in &bindings.inputs {
                    if !consumer_field(action.id, action.version, key)
                        || !is_produced_reference(document, input)
                    {
                        continue;
                    }
                    let Input::Variable(source) = input else {
                        unreachable!()
                    };
                    if !available.contains(source)
                        || bindings
                            .outputs
                            .values()
                            .any(|destination| destination == source)
                    {
                        return Err(EditError::InvalidScope);
                    }
                }
                // Any other writer invalidates earlier proven provenance.
                // Only exact supported Text producer Actions can create
                // this authoring fact; no effects or generic output authority.
                // Set Variable is admitted as a *producer* in the existing
                // exact literal-Text subset only. It is not a new source mode
                // or an interpretation of Catalog Any.
                let set_text = (action.id, action.version) == (crate::SET_VARIABLE_ID, 1)
                    && crate::set_variable_text_fields().is_some_and(|[input, output]| {
                        bindings.inputs.len() == 1
                            && bindings.outputs.len() == 1
                            && matches!(bindings.inputs.get(input.key), Some(Input::Text(_)))
                            && bindings.outputs.contains_key(output.key)
                    });
                for destination in bindings.outputs.values() {
                    if produces_text(action.id, action.version) || set_text {
                        available.insert(destination);
                    } else {
                        available.remove(destination);
                    }
                }
            }
            Node::Action {
                action: Action::Log { .. },
                ..
            } => (),
            Node::If {
                id,
                then_body,
                else_body,
                ..
            }
            | Node::IfV2 {
                id,
                then_body,
                else_body,
                ..
            } => {
                let mut then_available = available.clone();
                let mut else_available = available.clone();
                validate_sequence(
                    document,
                    then_body,
                    &mut then_available,
                    Sequence::Branch {
                        parent: id,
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
                        parent: id,
                        branch: Branch::Else,
                    },
                    depth + 1,
                    observe,
                )?;
                // Both paths must prove assignment; the literal condition
                // does not make an untaken branch exempt from validation.
                then_available.retain(|id| else_available.contains(id));
                *available = then_available;
            }
        }
    }
    observe(Cursor::End(location), available);
    Ok(())
}
