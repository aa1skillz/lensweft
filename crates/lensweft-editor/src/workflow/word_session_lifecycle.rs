//! Ordered symbolic Word session custody, separate from Excel and runtime.
use super::word_session::{self, CLOSE_ID, OPEN_ID, VERSION};
use crate::{
    all_nodes, Action, EditError, Id, Input, InsertionSlot, Node, Scalar, Scope, WorkflowDocument,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WordSessionIssue {
    InvalidBindings { node: Id },
    InvalidDeclaration { node: Id },
    NestedStep { node: Id },
    MissingPriorOpen { node: Id, session: Id },
    DuplicateOpen { node: Id, session: Id },
    UseAfterClose { node: Id, session: Id },
    DuplicateClose { node: Id, session: Id },
}
impl WordSessionIssue {
    fn edit_error(self) -> EditError {
        match self {
            Self::InvalidDeclaration { .. } | Self::NestedStep { .. } => EditError::InvalidScope,
            _ => EditError::InvalidBinding,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct WordSessionSummary {
    unclosed: Vec<Id>,
}
impl WordSessionSummary {
    pub fn unclosed_session_ids(&self) -> &[Id] {
        &self.unclosed
    }
}
#[derive(Debug, Eq, PartialEq)]
pub struct WordSessionChoices {
    live: Vec<Id>,
    closable: Vec<Id>,
    unbound: Vec<Id>,
}
impl WordSessionChoices {
    pub fn live_session_ids(&self) -> &[Id] {
        &self.live
    }
    pub fn closable_session_ids(&self) -> &[Id] {
        &self.closable
    }
    pub fn unbound_session_ids(&self) -> &[Id] {
        &self.unbound
    }
}

pub fn check_word_sessions(
    document: &WorkflowDocument,
) -> Result<WordSessionSummary, WordSessionIssue> {
    analyze(document, None, None).map(|(summary, _)| summary)
}
pub fn validate_word_sessions(
    document: &WorkflowDocument,
) -> Result<WordSessionSummary, EditError> {
    check_word_sessions(document).map_err(WordSessionIssue::edit_error)
}
pub fn word_sessions_before(
    document: &WorkflowDocument,
    slot: &InsertionSlot,
) -> Result<WordSessionChoices, EditError> {
    let gap = super::excel_session_lifecycle::exact_root_gap(document, slot)?;
    analyze(document, Some(gap), None)
        .map(|(_, choices)| choices)
        .map_err(WordSessionIssue::edit_error)
}
pub fn word_sessions_for_saved_close(
    document: &WorkflowDocument,
    slot: &InsertionSlot,
    node_id: &Id,
) -> Result<Vec<Id>, EditError> {
    let gap = super::excel_session_lifecycle::exact_root_gap(document, slot)?;
    if slot.right.as_ref() != Some(node_id)
        || !matches!(document.body().get(gap),Some(Node::Action{id,action}) if id==node_id&&(action.id(),action.version())==(CLOSE_ID,VERSION))
    {
        return Err(EditError::InvalidBinding);
    }
    analyze(document, Some(gap), Some(gap))
        .map(|(_, choices)| choices.closable)
        .map_err(WordSessionIssue::edit_error)
}
fn analyze(
    document: &WorkflowDocument,
    gap: Option<usize>,
    saved_close: Option<usize>,
) -> Result<(WordSessionSummary, WordSessionChoices), WordSessionIssue> {
    // A symbolic Local can be created exactly once even after retirement.
    let mut states: HashMap<&Id, bool> = HashMap::new();
    let mut ordered: Vec<&Id> = Vec::new();
    let mut before = Vec::new();
    let mut later = HashSet::new();
    for (index, node) in document.body().iter().enumerate() {
        if gap == Some(index) {
            before = ordered
                .iter()
                .copied()
                .filter(|id| states.get(id) == Some(&true))
                .collect();
        }
        let Node::Action { id, action } = node else {
            if let Node::If {
                then_body,
                else_body,
                ..
            } = node
            {
                if let Some(n) = all_nodes(then_body).chain(all_nodes(else_body)).find(
                    |n| matches!(n,Node::Action{action,..} if word_session::is_id(action.id())),
                ) {
                    return Err(WordSessionIssue::NestedStep {
                        node: n.id().clone(),
                    });
                }
            }
            continue;
        };
        if !word_session::is_id(action.id()) {
            continue;
        }
        let invalid = || WordSessionIssue::InvalidBindings { node: id.clone() };
        let Action::Catalog(step) = action else {
            return Err(invalid());
        };
        word_session::validate_bindings(
            action.id(),
            action.version(),
            step.bindings(),
            document.variables(),
        )
        .map_err(|e| {
            if e == EditError::InvalidScope {
                WordSessionIssue::InvalidDeclaration { node: id.clone() }
            } else {
                invalid()
            }
        })?;
        if action.id() == OPEN_ID {
            let session = step.bindings().outputs.get("session").ok_or_else(invalid)?;
            if states.insert(session, true).is_some() {
                return Err(WordSessionIssue::DuplicateOpen {
                    node: id.clone(),
                    session: session.clone(),
                });
            }
            ordered.push(session);
            continue;
        }
        let Some(Input::Variable(session)) = step.bindings().inputs.get("session") else {
            return Err(invalid());
        };
        if gap.is_some_and(|g| index >= g) && saved_close != Some(index) {
            later.insert(session);
        }
        let Some(active) = states.get_mut(session) else {
            return Err(WordSessionIssue::MissingPriorOpen {
                node: id.clone(),
                session: session.clone(),
            });
        };
        if !*active {
            return Err(if action.id() == CLOSE_ID {
                WordSessionIssue::DuplicateClose {
                    node: id.clone(),
                    session: session.clone(),
                }
            } else {
                WordSessionIssue::UseAfterClose {
                    node: id.clone(),
                    session: session.clone(),
                }
            });
        }
        if action.id() == CLOSE_ID {
            *active = false;
        }
    }
    let unclosed = ordered
        .iter()
        .copied()
        .filter(|id| states.get(id) == Some(&true))
        .cloned()
        .collect::<Vec<_>>();
    if gap == Some(document.body().len()) {
        before = ordered
            .iter()
            .copied()
            .filter(|id| states.get(id) == Some(&true))
            .collect();
    }
    let choices = WordSessionChoices {
        live: before.iter().copied().cloned().collect(),
        closable: before
            .iter()
            .copied()
            .filter(|id| !later.contains(id))
            .cloned()
            .collect(),
        unbound: document
            .variables()
            .iter()
            .filter(|v| {
                v.ty == Scalar::WordSession
                    && v.scope == Scope::Local
                    && !states.contains_key(&v.id)
            })
            .map(|v| v.id.clone())
            .collect(),
    };
    Ok((WordSessionSummary { unclosed }, choices))
}
