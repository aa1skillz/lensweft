//! Structural leaves. A jump belongs to the nearest loop in this document.
use super::subflow::{publish_call, Walk};
use super::{if_v2, prior_text, Action, EditError, Id, Node, WorkflowDocument};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Stop,
    Break,
    Continue,
}

impl Control {
    pub fn catalog_id(self) -> &'static str {
        match self {
            Self::Stop => "control.stop",
            Self::Break => "control.break",
            Self::Continue => "control.continue",
        }
    }

    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::Break => "break",
            Self::Continue => "continue",
        }
    }
}

// Called separately for each subflow, even when no step calls it. A loop's
// entire subtree has a lexical target, regardless of which arms are taken.
pub(super) fn validate(body: &[Node]) -> Result<(), EditError> {
    let mut pending = vec![body];
    while let Some(nodes) = pending.pop() {
        for node in nodes {
            match node {
                Node::Control {
                    kind: Control::Break | Control::Continue,
                    ..
                } => return Err(EditError::InvalidScope),
                Node::ForEach { .. } => (),
                _ => pending.extend(node.arms().map(|(_, arm)| arm)),
            }
        }
    }
    Ok(())
}

impl WorkflowDocument {
    // Only called on depth-checked arms. Signatures summarize earlier
    // subflows so a shared call tree is never expanded here.
    pub(super) fn falls_through(&self, body: &[Node]) -> bool {
        body.iter().all(|node| match node {
            Node::Control { .. } => false,
            Node::Call { subflow, .. } => self.signature(subflow).is_none_or(|s| s.returns),
            Node::Action { .. } | Node::ForEach { .. } => true,
            _ => node.arms().any(|(_, arm)| self.falls_through(arm)),
        })
    }

    pub(super) fn join_arms<'a>(
        &self,
        left: &[Node],
        right: &[Node],
        first: &mut Facts<'a>,
        second: Facts<'a>,
    ) {
        match (self.falls_through(left), self.falls_through(right)) {
            (false, true) => *first = second,
            (true, false) => (),
            // Still check the remaining steps when neither arm falls through.
            _ => first.retain(|id| second.contains(id)),
        }
    }
}

type Facts<'a> = HashSet<&'a Id>;

// The first round and the empty path both start with the incoming facts.
// Continue can affect another round. Break can affect only the steps outside.
pub(super) struct LoopFacts<'a> {
    pub next: Facts<'a>,
    pub after: Facts<'a>,
}

impl Walk {
    pub(super) fn at_end<'a>(self, document: &'a WorkflowDocument) -> Result<Facts<'a>, EditError> {
        let mut facts = Facts::new();
        let mut exits = LoopFacts {
            next: Facts::new(),
            after: Facts::new(),
        };
        self.collect(document, document.body(), &mut facts, &mut exits, 0)?;
        Ok(facts)
    }

    pub(super) fn through<'a>(
        self,
        document: &WorkflowDocument,
        body: &'a [Node],
        facts: &mut Facts<'a>,
    ) -> Result<bool, EditError> {
        let mut exits = LoopFacts {
            next: Facts::new(),
            after: Facts::new(),
        };
        self.collect(document, body, facts, &mut exits, 0)
    }

    pub(super) fn loop_facts<'a>(
        self,
        document: &WorkflowDocument,
        body: &'a [Node],
        before: &Facts<'a>,
        depth: usize,
    ) -> Result<LoopFacts<'a>, EditError> {
        let mut exits = LoopFacts {
            next: before.clone(),
            after: before.clone(),
        };
        let mut facts = before.clone();
        if self.collect(document, body, &mut facts, &mut exits, depth)? {
            exits.next.retain(|id| facts.contains(id));
        }
        exits.after.retain(|id| exits.next.contains(id));
        Ok(exits)
    }

    // Summarize writes and revocations. The separate admission walks still
    // validate every read, including steps after an unconditional jump.
    fn collect<'a>(
        self,
        document: &WorkflowDocument,
        nodes: &'a [Node],
        facts: &mut Facts<'a>,
        exits: &mut LoopFacts<'a>,
        depth: usize,
    ) -> Result<bool, EditError> {
        if depth > crate::workflow::MAX_JSON_DEPTH {
            return Err(EditError::InvalidScope);
        }
        for node in nodes {
            match node {
                Node::Control { kind, .. } => {
                    match kind {
                        Control::Continue => exits.next.retain(|id| facts.contains(id)),
                        Control::Break => exits.after.retain(|id| facts.contains(id)),
                        Control::Stop => (),
                    }
                    return Ok(false);
                }
                Node::Action {
                    action: Action::Catalog(action),
                    ..
                } => match self {
                    Walk::Reads => prior_text::publish_outputs(document, action, facts)?,
                    Walk::Conditions => if_v2::publish_outputs(document, action, facts)?,
                    Walk::Values => facts.extend(action.bindings().outputs.values()),
                },
                Node::Action { .. } => (),
                Node::Call {
                    subflow, outputs, ..
                } => {
                    if document.signature(subflow).is_some_and(|s| !s.returns) {
                        return Ok(false);
                    }
                    publish_call(document, subflow, outputs, facts, self);
                }
                Node::ForEach { body, .. } => {
                    *facts = self.loop_facts(document, body, facts, depth + 1)?.after
                }
                Node::Try {
                    body: left,
                    catch_body: right,
                    ..
                }
                | Node::If {
                    then_body: left,
                    else_body: right,
                    ..
                }
                | Node::IfV2 {
                    then_body: left,
                    else_body: right,
                    ..
                } => {
                    let mut other = facts.clone();
                    let first = self.collect(document, left, facts, exits, depth + 1)?;
                    let second = self.collect(document, right, &mut other, exits, depth + 1)?;
                    match (first, second) {
                        (false, false) => return Ok(false),
                        (false, true) => *facts = other,
                        (true, false) => (),
                        (true, true) => facts.retain(|id| other.contains(id)),
                    }
                }
            }
        }
        Ok(true)
    }
}
