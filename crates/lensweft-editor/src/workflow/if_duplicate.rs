//! Exact metadata-free root duplication. Not a generic copy or an executor.
use super::{json, v1, DraftEditError, WorkflowDraft, WorkflowError};
use crate::{all_nodes, Action, EditError, Id, InsertionSlot, Node, UndoEntry};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DuplicateIfV2Error {
    Draft(DraftEditError),
    /// Copying an authored occurrence would require an explicit metadata policy.
    SourceMetadata,
    /// No nested typed If or Catalog action is copied by this first slice.
    UnsupportedSubtree,
    /// Not a complete ordered source-to-fresh ID map, or a colliding fresh ID.
    InvalidNodeMap,
}

impl From<EditError> for DuplicateIfV2Error {
    fn from(error: EditError) -> Self {
        Self::Draft(DraftEditError::Edit(error))
    }
}

fn wire_refusal(error: WorkflowError) -> DraftEditError {
    if matches!(error, WorkflowError::TooLarge) {
        DraftEditError::WireTooLarge
    } else {
        DraftEditError::Edit(EditError::InvalidBinding)
    }
}

impl WorkflowDraft {
    /// Copy one metadata-free typed If at the exact root gap after itself.
    ///
    /// IDs are caller-supplied (old, fresh) pairs in authored preorder:
    /// parent, Then descendants, Else descendants. Every node must be
    /// named exactly once; new IDs cannot collide with live nodes, declarations,
    /// layout groups, the workflow, or subtrees still retained for Delete Undo.
    /// Boolean declaration references are unchanged.
    /// No layouts, labels, explicit disabled flags, or group memberships
    /// belong to this contract; the method refuses those rather than dropping
    /// them. There is intentionally no bare Editor command bypassing this
    /// durable metadata check.
    pub fn duplicate_metadata_free_if_v2(
        &mut self,
        slot: InsertionSlot,
        source_id: &Id,
        node_ids: &[(Id, Id)],
    ) -> Result<(), DuplicateIfV2Error> {
        self.editor.check_target(&slot.workflow, slot.revision)?;
        if !slot.scope.is_empty() {
            return Err(EditError::InvalidScope.into());
        }
        let document = self.editor.document();
        let body = document.body();
        let source_index = crate::if_v2_index(body, source_id)?;
        let index = slot.index_in(body)?;
        if source_index + 1 != index {
            return Err(EditError::InvalidAnchors.into());
        }

        // The canonical bounded snapshot is authoritative for V1 node-keyed
        // metadata, including explicit disabled:false, which is not in Node.
        let current = self
            .to_bytes()
            .map_err(|error| DuplicateIfV2Error::Draft(wire_refusal(error)))?;
        let wire = json::parse_workflow(&current)
            .map_err(|error| DuplicateIfV2Error::Draft(wire_refusal(error.into_workflow())))?;
        let source_wire = wire
            .get("body")
            .and_then(Value::as_array)
            .and_then(|nodes| nodes.get(source_index))
            .filter(|node| node.get("id").and_then(Value::as_str) == Some(source_id.as_str()))
            .ok_or(EditError::InvalidBinding)?;
        let mut source_ids = HashSet::new();
        check_node_metadata(source_wire, &mut source_ids)?;
        if has_layout_metadata(self.layout(), &source_ids) {
            return Err(DuplicateIfV2Error::SourceMetadata);
        }

        if node_ids.len() != source_ids.len() {
            return Err(DuplicateIfV2Error::InvalidNodeMap);
        }
        let deleted = self
            .editor
            .undo
            .iter()
            .filter_map(|(_, entry)| match entry {
                UndoEntry::Deletion { node, .. } => Some(node),
                _ => None,
            });
        let mut occupied: HashSet<&Id> = all_nodes(body)
            .chain(deleted.flat_map(|node| all_nodes(std::slice::from_ref(node))))
            .map(Node::id)
            .chain(document.variables().iter().map(|variable| &variable.id))
            .chain(std::iter::once(document.id()))
            .collect();
        let groups: HashSet<_> = self
            .layout()
            .get("groups")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|group| group.get("id").and_then(Value::as_str))
            .collect();
        if node_ids
            .iter()
            .any(|(_, fresh)| groups.contains(fresh.as_str()))
        {
            return Err(DuplicateIfV2Error::InvalidNodeMap);
        }
        let mut pairs = node_ids.iter();
        let duplicate = copy_node(&body[source_index], true, &mut pairs, &mut occupied)?;
        if pairs.next().is_some() {
            return Err(DuplicateIfV2Error::InvalidNodeMap);
        }

        let metadata = &self.metadata;
        let mut wire_error = None;
        self.editor
            .preflight_authoring_edit(
                |candidate| {
                    candidate.check_target(&slot.workflow, slot.revision)?;
                    let index = slot.index_in(candidate.document().body())?;
                    let revision = candidate.next_revision()?;
                    let state = candidate.last_issued.next()?;
                    candidate.document.body.insert(index, duplicate);
                    candidate.record_edit(
                        revision,
                        state,
                        UndoEntry::Insertion {
                            scope: slot.scope,
                            index,
                            added_local: false,
                        },
                    );
                    Ok(())
                },
                |candidate| {
                    // Keep the same symbolic-session check as other structural edits.
                    super::excel_session_lifecycle::check_excel_sessions(candidate.document())
                        .map_err(EditError::ExcelSession)?;
                    v1::encode(candidate, metadata)
                        .map(|_| ())
                        .map_err(|error| {
                            wire_error = Some(wire_refusal(error));
                            EditError::InvalidBinding
                        })
                },
            )
            .map_err(|error| {
                DuplicateIfV2Error::Draft(wire_error.unwrap_or(DraftEditError::Edit(error)))
            })
    }
}

fn check_node_metadata<'a>(
    root: &'a Value,
    ids: &mut HashSet<&'a str>,
) -> Result<(), DuplicateIfV2Error> {
    let mut pending = vec![root];
    while let Some(value) = pending.pop() {
        let node = value.as_object().ok_or(EditError::InvalidBinding)?;
        let id = node
            .get("id")
            .and_then(Value::as_str)
            .ok_or(EditError::InvalidBinding)?;
        if !ids.insert(id) {
            return Err(DuplicateIfV2Error::InvalidNodeMap);
        }
        let allowed: &[&str] = match node.get("kind").and_then(Value::as_str) {
            Some("if") => {
                for key in ["then", "else"] {
                    pending.extend(
                        node.get(key)
                            .and_then(Value::as_array)
                            .ok_or(EditError::InvalidBinding)?,
                    );
                }
                &["kind", "id", "version", "condition", "then", "else"]
            }
            Some("action") => &["kind", "id", "action", "version", "inputs", "outputs"],
            _ => return Err(EditError::InvalidBinding.into()),
        };
        if node.keys().any(|key| !allowed.contains(&key.as_str())) {
            return Err(DuplicateIfV2Error::SourceMetadata);
        }
    }
    Ok(())
}

fn has_layout_metadata(layout: &Value, source: &HashSet<&str>) -> bool {
    ["positions", "horizontal_positions"]
        .into_iter()
        .any(|key| {
            layout
                .get(key)
                .and_then(Value::as_object)
                .is_some_and(|positions| positions.keys().any(|id| source.contains(id.as_str())))
        })
        || layout
            .get("groups")
            .and_then(Value::as_array)
            .is_some_and(|groups| {
                groups
                    .iter()
                    .filter_map(|group| group.get("members").and_then(Value::as_array))
                    .flatten()
                    .filter_map(Value::as_str)
                    .any(|id| source.contains(id))
            })
}

fn copy_node<'a>(
    source: &Node,
    root: bool,
    pairs: &mut impl Iterator<Item = &'a (Id, Id)>,
    occupied: &mut HashSet<&'a Id>,
) -> Result<Node, DuplicateIfV2Error> {
    let (old, fresh) = pairs.next().ok_or(DuplicateIfV2Error::InvalidNodeMap)?;
    if old != source.id() || !occupied.insert(fresh) {
        return Err(DuplicateIfV2Error::InvalidNodeMap);
    }
    let id = fresh.clone();
    let mut copy_arm = |nodes: &[Node]| -> Result<Vec<Node>, DuplicateIfV2Error> {
        nodes
            .iter()
            .map(|node| copy_node(node, false, pairs, occupied))
            .collect()
    };
    match source {
        Node::IfV2 {
            condition,
            then_body,
            else_body,
            ..
        } if root => Ok(Node::IfV2 {
            id,
            condition: condition.clone(),
            then_body: copy_arm(then_body)?,
            else_body: copy_arm(else_body)?,
        }),
        Node::If {
            condition,
            then_body,
            else_body,
            ..
        } if !root => Ok(Node::If {
            id,
            condition: *condition,
            then_body: copy_arm(then_body)?,
            else_body: copy_arm(else_body)?,
        }),
        Node::Action {
            action: action @ Action::Log { .. },
            ..
        } if !root => Ok(Node::Action {
            id,
            action: action.clone(),
        }),
        // Direct catalog output rebinding, symbolic provider operations and
        // nested typed If creation have no authorization in this narrow copy.
        _ => Err(DuplicateIfV2Error::UnsupportedSubtree),
    }
}
