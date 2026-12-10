use lensweft_editor::{
    Action, Branch, BranchStep, Command, EditError, EditorSession, Id, InsertionSlot, Node,
    Orientation, WorkflowDocument,
};

include!(concat!(env!("OUT_DIR"), "/log_metadata.rs"));
pub const DOCUMENT_NAME: &str = "Intake review";

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum View {
    #[default]
    Flowchart,
    Steps,
}

pub struct Draft {
    pub editor: EditorSession,
    pub view: View,
    pub selected: Option<Id>,
}

#[derive(Clone)]
pub struct Target {
    pub slot: InsertionSlot,
    pub label: String,
    pub scope: String,
}

impl Target {
    // Key by structural path and left anchor, so focus can return to the same
    // location after an insertion adds a new gap to its right.
    pub fn key(&self) -> String {
        let mut key = String::from("insert");
        for step in &self.slot.scope {
            key.push('/');
            key.push_str(step.parent.as_str());
            key.push_str(match step.branch {
                Branch::Then => "/then",
                Branch::Else => "/else",
            });
        }
        key.push('/');
        key.push_str(self.slot.left.as_ref().map_or("~", Id::as_str));
        key
    }

    pub fn description(&self) -> String {
        format!("{} · {}", self.label, self.scope)
    }
}

impl Draft {
    pub fn sample() -> Self {
        let node = |key, message: &str| Node::Action {
            id: id(key),
            action: Action::Log {
                message: message.into(),
            },
        };
        let body = vec![
            node("intake", "Intake received"),
            Node::If {
                id: id("intake_valid"),
                condition: true,
                then_body: vec![node("accepted", "Record accepted")],
                else_body: vec![node("review", "Send to manual review")],
            },
        ];
        Self {
            editor: EditorSession::new(
                WorkflowDocument::new(id("intake_review"), 0, body).unwrap(),
            ),
            view: View::Flowchart,
            selected: Some(id("intake")),
        }
    }

    pub fn document(&self) -> &WorkflowDocument {
        self.editor.document()
    }

    pub fn select_view(&mut self, view: View) {
        self.view = view;
    }

    pub fn orient(&mut self, orientation: Orientation) {
        self.editor
            .dispatch(Command::SetOrientation(orientation))
            .expect("orientation is presentation state");
        self.select_view(View::Flowchart);
    }

    pub fn insert(&mut self, target: &Target, message: &str) -> Result<(), &'static str> {
        let message = message.trim();
        if message.is_empty() {
            return Err("Enter a message before adding this action.");
        }
        let node_id = Id::new(&format!("log_{}", self.document().revision()))
            .expect("generated node identifier is valid");
        let action = Action::Log {
            message: message.into(),
        };
        debug_assert_eq!(action.id(), LOG_ID);
        debug_assert_eq!(u64::from(action.version()), LOG_VERSION);
        self.editor
            .dispatch(Command::InsertAction {
                slot: target.slot.clone(),
                node_id: node_id.clone(),
                action,
            })
            .map_err(edit_message)?;
        self.selected = Some(node_id);
        Ok(())
    }

    pub fn undo(&mut self) -> Result<(), &'static str> {
        self.editor.dispatch(Command::Undo).map_err(edit_message)?;
        if self.selected_node().is_none() {
            self.selected = None;
        }
        Ok(())
    }

    pub fn selected_node(&self) -> Option<&Node> {
        find_node(self.document().body(), self.selected.as_ref()?)
    }

    pub fn target_after_selection(&self) -> Target {
        let root = Sequence::root(self.document());
        self.selected
            .as_ref()
            .and_then(|selected| root.after(selected))
            .unwrap_or_else(|| root.target(root.nodes.len()))
    }

    pub fn drop_target(&self, target: Target, started_at: u64) -> Result<Target, &'static str> {
        if started_at != self.document().revision() || started_at != target.slot.revision {
            return Err(edit_message(EditError::StaleRevision {
                expected: started_at,
                actual: self.document().revision(),
            }));
        }
        Ok(target)
    }
}

fn id(value: &str) -> Id {
    Id::new(value).expect("valid sample ID")
}

fn edit_message(error: EditError) -> &'static str {
    match error {
        EditError::StaleRevision { .. } | EditError::InvalidScope | EditError::InvalidAnchors => {
            "The insertion point changed. Choose a new + and try again."
        }
        EditError::NothingToUndo => "There are no insertions to undo.",
        _ => "The editor rejected this action. The draft was kept as-is.",
    }
}

fn find_node<'a>(nodes: &'a [Node], id: &Id) -> Option<&'a Node> {
    for node in nodes {
        if node.id() == id {
            return Some(node);
        }
        if let Node::If {
            then_body,
            else_body,
            ..
        } = node
            && let Some(found) = find_node(then_body, id).or_else(|| find_node(else_body, id))
        {
            return Some(found);
        }
    }
    None
}

pub fn node_title(node: &Node) -> &'static str {
    match node.id().as_str() {
        "intake" => "Log intake",
        "intake_valid" => "Is the record valid?",
        "accepted" => "Log acceptance",
        "review" => "Log manual review",
        _ => LOG_NAME,
    }
}

pub fn node_detail(node: &Node) -> &str {
    match node {
        Node::Action {
            action: Action::Log { message },
            ..
        } => message,
        Node::If {
            condition: true, ..
        } => "Condition · True",
        Node::If { .. } => "Condition · False",
    }
}

pub struct Sequence<'a> {
    pub document: &'a WorkflowDocument,
    pub nodes: &'a [Node],
    pub scope: Vec<BranchStep>,
}

impl<'a> Sequence<'a> {
    pub fn root(document: &'a WorkflowDocument) -> Self {
        Self {
            document,
            nodes: document.body(),
            scope: Vec::new(),
        }
    }

    pub fn branch(&self, id: &Id, branch: Branch, nodes: &'a [Node]) -> Self {
        let mut scope = self.scope.clone();
        scope.push(BranchStep {
            parent: id.clone(),
            branch,
        });
        Self {
            document: self.document,
            nodes,
            scope,
        }
    }

    pub fn name(&self) -> &'static str {
        match self.scope.last().map(|step| step.branch) {
            Some(Branch::Then) => "Then branch",
            Some(Branch::Else) => "Else branch",
            None => "Main",
        }
    }

    fn after(&self, selected: &Id) -> Option<Target> {
        for (index, node) in self.nodes.iter().enumerate() {
            if node.id() == selected {
                return Some(self.target(index + 1));
            }
            if let Node::If {
                id,
                then_body,
                else_body,
                ..
            } = node
                && let Some(target) = self
                    .branch(id, Branch::Then, then_body)
                    .after(selected)
                    .or_else(|| self.branch(id, Branch::Else, else_body).after(selected))
            {
                return Some(target);
            }
        }
        None
    }

    pub fn target(&self, gap: usize) -> Target {
        let left = gap.checked_sub(1).and_then(|i| self.nodes.get(i));
        let right = self.nodes.get(gap);
        let label = match (left, right) {
            (_, Some(node)) => format!("Before {}", node_title(node)),
            (Some(node), None) => format!("After {}", node_title(node)),
            (None, None) => "First action".into(),
        };
        Target {
            slot: InsertionSlot {
                workflow: self.document.id().clone(),
                revision: self.document.revision(),
                scope: self.scope.clone(),
                left: left.map(|n| n.id().clone()),
                right: right.map(|n| n.id().clone()),
            },
            label,
            scope: self.name().into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_insertion_crosses_views_and_undoes_once() {
        let mut draft = Draft::sample();
        let original = draft.document().clone();
        let root = Sequence::root(draft.document());
        let Node::If { id, then_body, .. } = &root.nodes[1] else {
            panic!("expected sample branch");
        };
        let target = root.branch(id, Branch::Then, then_body).target(0);
        draft.orient(Orientation::Horizontal);
        draft.select_view(View::Steps);
        assert_eq!(draft.document(), &original);
        assert!(draft.insert(&target, "   ").is_err());
        assert!(!draft.editor.can_undo());

        draft.insert(&target, "Đã kiểm tra").unwrap();
        assert_eq!(draft.document().revision(), 1);
        assert_eq!(node_detail(draft.selected_node().unwrap()), "Đã kiểm tra");
        let Node::If { then_body, .. } = &draft.document().body()[1] else {
            panic!("expected sample branch");
        };
        assert_eq!(then_body[0].id(), draft.selected.as_ref().unwrap());
        assert_eq!(then_body[1].id().as_str(), "accepted");
        assert!(draft.insert(&target, "Stale configuration").is_err());
        draft.undo().unwrap();
        assert_eq!(draft.document().body(), original.body());
        assert_eq!(draft.document().revision(), 2);
        assert_eq!(draft.editor.orientation(), Orientation::Horizontal);
        assert!(!draft.editor.can_undo());
    }

    #[test]
    fn stale_drag_cannot_open_a_fresh_slot_after_undo() {
        let mut draft = Draft::sample();
        let target = Sequence::root(draft.document()).target(1);
        draft.insert(&target, "Temporary").unwrap();
        let started_at = draft.document().revision();
        draft.undo().unwrap();
        let target = Sequence::root(draft.document()).target(1);
        assert!(draft.drop_target(target.clone(), started_at).is_err());
        assert_eq!(draft.document().revision(), 2);
        assert!(!draft.editor.can_undo());
        assert!(draft.drop_target(target, 2).is_ok());
    }
}
