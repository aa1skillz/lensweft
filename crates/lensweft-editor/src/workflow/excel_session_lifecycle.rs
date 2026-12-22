//! Ordered, symbolic Excel Session authoring. No workbook or runtime handle exists here.

use std::collections::{hash_map::Entry, HashMap, HashSet};

use crate::{
    all_nodes, Action, EditError, Id, Input, InsertionSlot, Node, Variable, WorkflowDocument,
};

use super::excel_session::{
    validate_bindings, CLOSE_ID, CREATE_ID, LIST_SHEETS_ID, OPEN_ID, READ_RANGE_ID,
};

/// Nonblocking warning data, in authored Create order. Display names cannot
/// identify a session. These IDs are not a runtime lease or an Excel handle.
#[derive(Debug, Eq, PartialEq)]
pub struct ExcelSessionSummary {
    unclosed_session_ids: Vec<Id>,
}

impl ExcelSessionSummary {
    pub fn unclosed_session_ids(&self) -> &[Id] {
        &self.unclosed_session_ids
    }
}

/// Stable identifiers for directing the user to a workflow step. Opaque
/// sheet/range contents, names, and workbook data are never included.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExcelSessionIssue {
    InvalidBindings { node: Id },
    InvalidDeclaration { node: Id },
    NestedStep { node: Id },
    MissingPriorCreate { node: Id, session: Id },
    DuplicateCreate { node: Id, session: Id },
    UseAfterClose { node: Id, session: Id },
    DuplicateClose { node: Id, session: Id },
}

impl ExcelSessionIssue {
    fn edit_error(self) -> EditError {
        match self {
            Self::InvalidDeclaration { .. } | Self::NestedStep { .. } => EditError::InvalidScope,
            Self::InvalidBindings { .. }
            | Self::MissingPriorCreate { .. }
            | Self::DuplicateCreate { .. }
            | Self::UseAfterClose { .. }
            | Self::DuplicateClose { .. } => EditError::InvalidBinding,
        }
    }
}

/// Validate the exact current document. An unclosed Local warns but does not
/// reject an otherwise valid edit or canonical workflow Save/Open.
pub fn validate_excel_sessions(
    document: &WorkflowDocument,
) -> Result<ExcelSessionSummary, EditError> {
    check_excel_sessions(document).map_err(ExcelSessionIssue::edit_error)
}

/// Same check with precise, non-effectful diagnostic data for authoring.
pub fn check_excel_sessions(
    document: &WorkflowDocument,
) -> Result<ExcelSessionSummary, ExcelSessionIssue> {
    check_sequence(document.body(), document.variables())
}

/// Eligible stable Local IDs at a particular top-level gap, without binding
/// anything automatically. Closing must also leave later consumers valid.
#[derive(Debug, Eq, PartialEq)]
pub struct ExcelSessionChoices {
    readable: Vec<Id>,
    closable: Vec<Id>,
    unbound: Vec<Id>,
}

impl ExcelSessionChoices {
    pub fn readable_session_ids(&self) -> &[Id] {
        &self.readable
    }

    pub fn closable_session_ids(&self) -> &[Id] {
        &self.closable
    }

    /// Existing symbolic Local declarations not owned by any Create/Open
    /// action in this document, even after Close. No runtime handle or lease.
    pub fn unbound_session_ids(&self) -> &[Id] {
        &self.unbound
    }
}

/// Query an exact insertion slot, not a whole-document warning or a saved
/// session claim. Apply must still validate its prospective workflow.
pub fn excel_sessions_before(
    document: &WorkflowDocument,
    slot: &InsertionSlot,
) -> Result<ExcelSessionChoices, EditError> {
    let gap = exact_root_gap(document, slot)?;
    analyze_sequence(document.body(), document.variables(), Some(gap))
        .map(|(_, choices)| choices)
        .map_err(ExcelSessionIssue::edit_error)
}

pub(super) fn exact_root_gap(
    document: &WorkflowDocument,
    slot: &InsertionSlot,
) -> Result<usize, EditError> {
    if &slot.workflow != document.id() {
        return Err(EditError::WrongWorkflow);
    }
    if slot.revision != document.revision() {
        return Err(EditError::StaleRevision {
            expected: slot.revision,
            actual: document.revision(),
        });
    }
    if !slot.scope.is_empty() {
        return Err(EditError::InvalidScope);
    }
    slot.index_in(document.body())
}

fn session_action(id: &str) -> bool {
    matches!(
        id,
        CREATE_ID | OPEN_ID | LIST_SHEETS_ID | READ_RANGE_ID | CLOSE_ID
    )
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum State {
    Active,
    Closed,
}

fn check_sequence(
    body: &[Node],
    variables: &[Variable],
) -> Result<ExcelSessionSummary, ExcelSessionIssue> {
    analyze_sequence(body, variables, None).map(|(summary, _)| summary)
}

fn active_sessions<'a>(created: &[&'a Id], by_id: &HashMap<&Id, State>) -> Vec<&'a Id> {
    created
        .iter()
        .copied()
        .filter(|id| by_id.get(id) == Some(&State::Active))
        .collect()
}

fn analyze_sequence(
    body: &[Node],
    variables: &[Variable],
    gap: Option<usize>,
) -> Result<(ExcelSessionSummary, ExcelSessionChoices), ExcelSessionIssue> {
    let mut by_id = HashMap::new();
    let mut created = Vec::new();
    let mut before_gap = Vec::new();
    let mut later_consumers = HashSet::new();
    for (index, step) in body.iter().enumerate() {
        if gap == Some(index) {
            before_gap = active_sessions(&created, &by_id);
        }
        let Node::Action { id, action } = step else {
            if let Node::If {
                then_body,
                else_body,
                ..
            } = step
            {
                if let Some(node) = all_nodes(then_body)
                    .chain(all_nodes(else_body))
                    .find(|node| matches!(node, Node::Action { action, .. } if session_action(action.id())))
                {
                    return Err(ExcelSessionIssue::NestedStep { node: node.id().clone() });
                }
            }
            continue;
        };
        if !session_action(action.id()) {
            continue;
        }
        let invalid = || ExcelSessionIssue::InvalidBindings { node: id.clone() };
        let Action::Catalog(step) = action else {
            return Err(invalid());
        };
        // Current exact version and directed fields, explicit discard-only
        // Close, and uniquely declared local ExcelSession come from one validator.
        validate_bindings(action.id(), action.version(), &step.bindings, variables).map_err(
            |error| match error {
                EditError::InvalidScope => {
                    ExcelSessionIssue::InvalidDeclaration { node: id.clone() }
                }
                _ => invalid(),
            },
        )?;

        if matches!(action.id(), CREATE_ID | OPEN_ID) {
            let session = step.bindings.outputs.get("session").ok_or_else(invalid)?;
            let Entry::Vacant(next) = by_id.entry(session) else {
                return Err(ExcelSessionIssue::DuplicateCreate {
                    node: id.clone(),
                    session: session.clone(),
                });
            };
            next.insert(State::Active);
            created.push(session);
            continue;
        }
        let Some(Input::Variable(session)) = step.bindings.inputs.get("session") else {
            return Err(invalid());
        };
        if gap.is_some_and(|gap| index >= gap) {
            later_consumers.insert(session);
        }
        let Some(state) = by_id.get_mut(session) else {
            return Err(ExcelSessionIssue::MissingPriorCreate {
                node: id.clone(),
                session: session.clone(),
            });
        };
        match (*state, action.id()) {
            (State::Active, CLOSE_ID) => *state = State::Closed,
            (State::Closed, CLOSE_ID) => {
                return Err(ExcelSessionIssue::DuplicateClose {
                    node: id.clone(),
                    session: session.clone(),
                });
            }
            (State::Closed, _) => {
                return Err(ExcelSessionIssue::UseAfterClose {
                    node: id.clone(),
                    session: session.clone(),
                });
            }
            (State::Active, _) => {}
        }
    }
    let unclosed = active_sessions(&created, &by_id);
    if gap == Some(body.len()) {
        before_gap = unclosed.clone();
    }
    Ok((
        ExcelSessionSummary {
            unclosed_session_ids: unclosed.into_iter().cloned().collect(),
        },
        ExcelSessionChoices {
            closable: before_gap
                .iter()
                .copied()
                .filter(|id| !later_consumers.contains(id))
                .cloned()
                .collect(),
            readable: before_gap.into_iter().cloned().collect(),
            unbound: variables
                .iter()
                .filter(|v| {
                    v.ty == crate::Scalar::ExcelSession
                        && v.scope == crate::Scope::Local
                        && !by_id.contains_key(&v.id)
                })
                .map(|v| v.id.clone())
                .collect(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bindings, Scalar, Scope};

    fn id(s: &str) -> Id {
        Id::new(s).unwrap()
    }

    fn vars() -> Vec<Variable> {
        [
            ("local_a", Scope::Local, Scalar::ExcelSession),
            ("local_b", Scope::Local, Scalar::ExcelSession),
            ("local_c", Scope::Local, Scalar::ExcelSession),
            ("table", Scope::Output, Scalar::DataTable),
        ]
        .into_iter()
        .map(|(name, scope, ty)| Variable {
            id: id(name),
            name: "Same name".into(),
            scope,
            ty,
        })
        .collect()
    }

    fn step(node: &str, profile: &str, session: &str) -> Node {
        let session = id(session);
        let mut bindings = Bindings::default();
        if profile == CREATE_ID {
            bindings.outputs.insert("session".into(), session);
        } else {
            bindings
                .inputs
                .insert("session".into(), Input::Variable(session));
            if profile == READ_RANGE_ID {
                bindings
                    .inputs
                    .insert("sheet".into(), Input::Text("  Opaque sheet  ".into()));
                bindings
                    .inputs
                    .insert("range".into(), Input::Text("  A1:B2  ".into()));
                bindings.outputs.insert("table".into(), id("table"));
            } else {
                bindings.inputs.insert("save".into(), Input::Boolean(false));
            }
        }
        Node::Action {
            id: id(node),
            action: Action::catalog(profile, 1, bindings).unwrap(),
        }
    }

    #[test]
    fn unclosed_warning_is_nonblocking_and_uses_create_order_not_names() {
        let body = vec![
            step("create_b", CREATE_ID, "local_b"),
            step("create_c", CREATE_ID, "local_c"),
            step("create_a", CREATE_ID, "local_a"),
            step("read_a", READ_RANGE_ID, "local_a"),
            step("close_c", CLOSE_ID, "local_c"),
        ];
        let document = WorkflowDocument::with_variables(id("workflow"), 9, body, vars()).unwrap();
        let summary = validate_excel_sessions(&document).unwrap();
        assert_eq!(
            summary.unclosed_session_ids(),
            &[id("local_b"), id("local_a")]
        );
        assert_eq!(document.revision(), 9);
    }

    #[test]
    fn declaration_or_future_producer_cannot_authorize_read_or_close() {
        for consumer in [READ_RANGE_ID, CLOSE_ID] {
            let body = [
                step("consumer", consumer, "local_a"),
                step("later", CREATE_ID, "local_a"),
            ];
            assert_eq!(
                check_sequence(&body, &vars()),
                Err(ExcelSessionIssue::MissingPriorCreate {
                    node: id("consumer"),
                    session: id("local_a"),
                })
            );
        }
        let body = [
            step("other", CREATE_ID, "local_b"),
            step("read", READ_RANGE_ID, "local_a"),
        ];
        assert_eq!(
            check_sequence(&body, &vars()),
            Err(ExcelSessionIssue::MissingPriorCreate {
                node: id("read"),
                session: id("local_a"),
            })
        );
    }

    #[test]
    fn close_is_terminal_and_duplicate_close_is_distinguishable() {
        for (profile, expected) in [
            (
                READ_RANGE_ID,
                ExcelSessionIssue::UseAfterClose {
                    node: id("late"),
                    session: id("local_a"),
                },
            ),
            (
                CLOSE_ID,
                ExcelSessionIssue::DuplicateClose {
                    node: id("late"),
                    session: id("local_a"),
                },
            ),
        ] {
            let mut body = vec![
                step("create", CREATE_ID, "local_a"),
                step("read", READ_RANGE_ID, "local_a"),
                step("close", CLOSE_ID, "local_a"),
            ];
            assert!(check_sequence(&body, &vars())
                .unwrap()
                .unclosed_session_ids()
                .is_empty());
            body.push(step("late", profile, "local_a"));
            assert_eq!(check_sequence(&body, &vars()), Err(expected));
        }
    }

    #[test]
    fn second_create_cannot_replace_a_stable_local_producer() {
        for closed in [false, true] {
            let mut body = vec![step("first", CREATE_ID, "local_a")];
            if closed {
                body.push(step("close", CLOSE_ID, "local_a"));
            }
            body.push(step("again", CREATE_ID, "local_a"));
            assert_eq!(
                check_sequence(&body, &vars()),
                Err(ExcelSessionIssue::DuplicateCreate {
                    node: id("again"),
                    session: id("local_a"),
                })
            );
        }
    }

    #[test]
    fn nested_excel_is_refused_even_if_the_branch_would_not_be_taken() {
        let body = [Node::If {
            id: id("branch"),
            condition: true,
            then_body: vec![],
            else_body: vec![Node::If {
                id: id("deeper"),
                condition: false,
                then_body: vec![step("nested", CREATE_ID, "local_a")],
                else_body: vec![],
            }],
        }];
        assert_eq!(
            check_sequence(&body, &vars()),
            Err(ExcelSessionIssue::NestedStep { node: id("nested") })
        );
        let unrelated = [Node::If {
            id: id("unrelated"),
            condition: false,
            then_body: vec![Node::Action {
                id: id("log"),
                action: Action::Log {
                    message: "ordinary".into(),
                },
            }],
            else_body: vec![],
        }];
        assert!(check_sequence(&unrelated, &vars())
            .unwrap()
            .unclosed_session_ids()
            .is_empty());
    }

    #[test]
    fn lifecycle_rechecks_the_exact_declaration_and_versioned_close_contract() {
        let mut declarations = vars();
        let mut body = vec![
            step("create", CREATE_ID, "local_a"),
            step("close", CLOSE_ID, "local_a"),
        ];
        declarations.remove(0);
        assert!(
            matches!(check_sequence(&body, &declarations), Err(ExcelSessionIssue::InvalidBindings { node } | ExcelSessionIssue::InvalidDeclaration { node }) if node == id("create"))
        );
        let set_close = |step: &mut Node, save: bool, version: u32| {
            let Node::Action {
                action: Action::Catalog(action),
                ..
            } = step
            else {
                panic!("catalog fixture")
            };
            action
                .bindings
                .inputs
                .insert("save".into(), Input::Boolean(save));
            action.version = version;
        };
        set_close(&mut body[1], true, 1);
        assert!(
            matches!(check_sequence(&body, &vars()), Err(ExcelSessionIssue::InvalidBindings { node }) if node == id("close"))
        );
        set_close(&mut body[1], false, 2);
        assert!(
            matches!(check_sequence(&body, &vars()), Err(ExcelSessionIssue::InvalidBindings { node }) if node == id("close"))
        );
    }

    #[test]
    fn choices_use_live_root_gap_and_do_not_offer_close_before_later_consumers() {
        let body = vec![
            step("create_b", CREATE_ID, "local_b"),
            step("create_a", CREATE_ID, "local_a"),
            step("read_a", READ_RANGE_ID, "local_a"),
            step("close_a", CLOSE_ID, "local_a"),
        ];
        let document = WorkflowDocument::with_variables(id("workflow"), 9, body, vars()).unwrap();
        let slot = |left: Option<&str>, right: Option<&str>| InsertionSlot {
            workflow: id("workflow"),
            revision: 9,
            scope: vec![],
            left: left.map(id),
            right: right.map(id),
        };
        let first = excel_sessions_before(&document, &slot(None, Some("create_b"))).unwrap();
        assert!(first.readable_session_ids().is_empty() && first.closable_session_ids().is_empty());
        let middle =
            excel_sessions_before(&document, &slot(Some("create_a"), Some("read_a"))).unwrap();
        assert_eq!(
            middle.readable_session_ids(),
            &[id("local_b"), id("local_a")]
        );
        assert_eq!(middle.closable_session_ids(), &[id("local_b")]);
        let last = excel_sessions_before(&document, &slot(Some("close_a"), None)).unwrap();
        assert_eq!(last.readable_session_ids(), &[id("local_b")]);
        assert_eq!(last.closable_session_ids(), &[id("local_b")]);
        let mut stale = slot(Some("close_a"), None);
        stale.revision = 8;
        assert_eq!(
            excel_sessions_before(&document, &stale),
            Err(EditError::StaleRevision {
                expected: 8,
                actual: 9
            })
        );
        stale.revision = 9;
        stale.workflow = id("different_workflow");
        assert_eq!(
            excel_sessions_before(&document, &stale),
            Err(EditError::WrongWorkflow)
        );
        assert_eq!(
            excel_sessions_before(&document, &slot(Some("create_a"), Some("close_a"))),
            Err(EditError::InvalidAnchors)
        );
        let mut nested = slot(Some("close_a"), None);
        nested.scope.push(crate::BranchStep {
            parent: id("branch"),
            branch: crate::Branch::Then,
        });
        assert_eq!(
            excel_sessions_before(&document, &nested),
            Err(EditError::InvalidScope)
        );
    }
}
