//! Headless slice of the R3 insertion, binding and undo contract.
//!
//! Models ordered root and if/else sequences, supporting the catalog's
//! `system.log` v1 action with its required literal Text message.

use std::collections::HashSet;

pub mod workflow;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Id(String);

impl Id {
    pub fn new(value: &str) -> Result<Self, EditError> {
        let mut bytes = value.bytes();
        if !matches!(bytes.next(), Some(first) if first.is_ascii_alphabetic())
            || value.len() > 96
            || !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        {
            return Err(EditError::InvalidId);
        }
        Ok(Self(value.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    Log { message: String },
}

impl Action {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Log { .. } => "system.log",
        }
    }

    pub fn version(&self) -> u32 {
        match self {
            Self::Log { .. } => 1,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Node {
    Action {
        id: Id,
        action: Action,
    },
    If {
        id: Id,
        condition: bool,
        then_body: Vec<Node>,
        else_body: Vec<Node>,
    },
}

impl Node {
    pub fn id(&self) -> &Id {
        match self {
            Self::Action { id, .. } | Self::If { id, .. } => id,
        }
    }

    fn children(&self) -> impl Iterator<Item = &Node> {
        let (then_body, else_body): (&[Node], &[Node]) = match self {
            Self::Action { .. } => (&[], &[]),
            Self::If {
                then_body,
                else_body,
                ..
            } => (then_body, else_body),
        };
        then_body.iter().chain(else_body)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Branch {
    Then,
    Else,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BranchStep {
    pub parent: Id,
    pub branch: Branch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InsertionSlot {
    pub workflow: Id,
    pub revision: u64,
    /// The ordered path of stable parent IDs and branch roles from the root.
    /// An empty path targets the root body.
    pub scope: Vec<BranchStep>,
    pub left: Option<Id>,
    pub right: Option<Id>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Orientation {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Binding {
    /// system.log@1, inputs.message, literal Text. Other keys, directions and
    /// binding kinds cannot be constructed for this action.
    LogMessage(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    SetBinding {
        workflow: Id,
        revision: u64,
        node_id: Id,
        binding: Binding,
    },
    InsertAction {
        slot: InsertionSlot,
        node_id: Id,
        action: Action,
    },
    Undo,
    SetOrientation(Orientation),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EditError {
    InvalidId,
    DuplicateNode(Id),
    WrongWorkflow,
    StaleRevision { expected: u64, actual: u64 },
    InvalidScope,
    InvalidBinding,
    InvalidAnchors,
    NothingToUndo,
    RevisionExhausted,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowDocument {
    id: Id,
    revision: u64,
    body: Vec<Node>,
}

impl WorkflowDocument {
    pub fn new(id: Id, revision: u64, body: Vec<Node>) -> Result<Self, EditError> {
        let mut seen = HashSet::new();
        for node in all_nodes(&body) {
            if !seen.insert(node.id()) {
                return Err(EditError::DuplicateNode(node.id().clone()));
            }
        }
        Ok(Self { id, revision, body })
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn body(&self) -> &[Node] {
        &self.body
    }
}

pub struct EditorSession {
    document: WorkflowDocument,
    orientation: Orientation,
    undo: Vec<UndoEntry>,
}

enum UndoEntry {
    Insertion {
        scope: Vec<BranchStep>,
        index: usize,
    },
    Binding {
        node_id: Id,
        previous: Binding,
    },
}

impl EditorSession {
    pub fn new(document: WorkflowDocument) -> Self {
        Self {
            document,
            orientation: Orientation::default(),
            undo: Vec::new(),
        }
    }

    pub fn document(&self) -> &WorkflowDocument {
        &self.document
    }

    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn dispatch(&mut self, command: Command) -> Result<(), EditError> {
        match command {
            Command::InsertAction {
                slot,
                node_id,
                action,
            } => self.insert(slot, node_id, action),
            Command::SetBinding {
                workflow,
                revision,
                node_id,
                binding,
            } => {
                self.check_target(&workflow, revision)?;
                self.set_binding(node_id, binding)
            }
            Command::Undo => self.undo(),
            Command::SetOrientation(orientation) => {
                self.orientation = orientation;
                Ok(())
            }
        }
    }

    fn insert(
        &mut self,
        slot: InsertionSlot,
        node_id: Id,
        action: Action,
    ) -> Result<(), EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        if all_nodes(&self.document.body).any(|node| node.id() == &node_id) {
            return Err(EditError::DuplicateNode(node_id));
        }

        let revision = self.next_revision()?;
        let body = body_at(&mut self.document.body, &slot.scope)?;
        let index = match &slot.left {
            Some(left) => {
                body.iter()
                    .position(|node| node.id() == left)
                    .ok_or(EditError::InvalidAnchors)?
                    + 1
            }
            None => 0,
        };
        if body.get(index).map(Node::id) != slot.right.as_ref() {
            return Err(EditError::InvalidAnchors);
        }

        body.insert(
            index,
            Node::Action {
                id: node_id,
                action,
            },
        );
        self.document.revision = revision;
        self.undo.push(UndoEntry::Insertion {
            scope: slot.scope,
            index,
        });
        Ok(())
    }

    fn check_target(&self, workflow: &Id, revision: u64) -> Result<(), EditError> {
        if workflow != &self.document.id {
            return Err(EditError::WrongWorkflow);
        }
        if revision != self.document.revision {
            return Err(EditError::StaleRevision {
                expected: revision,
                actual: self.document.revision,
            });
        }
        Ok(())
    }

    fn set_binding(&mut self, node_id: Id, binding: Binding) -> Result<(), EditError> {
        let Binding::LogMessage(value) = binding;
        let next_revision = self.next_revision();
        let message = log_message(&mut self.document.body, &node_id)?;
        if message == &value {
            return Ok(());
        }
        if value.trim().is_empty() {
            return Err(EditError::InvalidBinding);
        }
        let revision = next_revision?;
        let previous = Binding::LogMessage(std::mem::replace(message, value));
        self.undo.push(UndoEntry::Binding { node_id, previous });
        self.document.revision = revision;
        Ok(())
    }

    fn undo(&mut self) -> Result<(), EditError> {
        let entry = self.undo.last().ok_or(EditError::NothingToUndo)?;
        let revision = self.next_revision()?;
        match entry {
            UndoEntry::Insertion { scope, index } => {
                // Reversing edits in order restores the sequence and index of each entry.
                body_at(&mut self.document.body, scope)?.remove(*index);
            }
            UndoEntry::Binding {
                node_id,
                previous: Binding::LogMessage(previous),
            } => {
                log_message(&mut self.document.body, node_id)?.clone_from(previous);
            }
        }
        self.document.revision = revision;
        self.undo.pop();
        Ok(())
    }

    fn next_revision(&self) -> Result<u64, EditError> {
        self.document
            .revision
            .checked_add(1)
            .ok_or(EditError::RevisionExhausted)
    }
}

fn log_message<'a>(body: &'a mut [Node], node_id: &Id) -> Result<&'a mut String, EditError> {
    let mut pending: Vec<_> = body.iter_mut().collect();
    while let Some(node) = pending.pop() {
        match node {
            Node::Action {
                id,
                action: Action::Log { message },
            } if id == node_id => return Ok(message),
            Node::If {
                then_body,
                else_body,
                ..
            } => {
                pending.extend(then_body);
                pending.extend(else_body);
            }
            _ => {}
        }
    }
    Err(EditError::InvalidBinding)
}

fn all_nodes(body: &[Node]) -> impl Iterator<Item = &Node> {
    let mut pending: Vec<_> = body.iter().collect();
    std::iter::from_fn(move || {
        let node = pending.pop()?;
        pending.extend(node.children());
        Some(node)
    })
}

fn body_at<'a>(
    mut body: &'a mut Vec<Node>,
    scope: &[BranchStep],
) -> Result<&'a mut Vec<Node>, EditError> {
    for step in scope {
        let Some(Node::If {
            then_body,
            else_body,
            ..
        }) = body.iter_mut().find(|node| node.id() == &step.parent)
        else {
            return Err(EditError::InvalidScope);
        };
        body = match step.branch {
            Branch::Then => then_body,
            Branch::Else => else_body,
        };
    }
    Ok(body)
}
