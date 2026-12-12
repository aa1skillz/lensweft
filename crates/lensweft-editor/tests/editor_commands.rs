use lensweft_editor::{
    Action, Branch, BranchStep, Command, EditError, EditorSession, Id, InsertionSlot, Node,
    Orientation, WorkflowDocument,
};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn log(message: &str) -> Action {
    Action::Log {
        message: message.into(),
    }
}

fn log_node(node_id: &str) -> Node {
    Node::Action {
        id: id(node_id),
        action: log(node_id),
    }
}

fn conditional(then_body: Vec<Node>) -> Node {
    Node::If {
        id: id("condition"),
        condition: true,
        then_body,
        else_body: vec![log_node("else_anchor")],
    }
}

fn document() -> WorkflowDocument {
    WorkflowDocument::new(
        id("workflow"),
        7,
        vec![conditional(vec![log_node("left"), log_node("right")])],
    )
    .unwrap()
}

fn slot() -> InsertionSlot {
    InsertionSlot {
        workflow: id("workflow"),
        revision: 7,
        scope: vec![BranchStep {
            parent: id("condition"),
            branch: Branch::Then,
        }],
        left: Some(id("left")),
        right: Some(id("right")),
    }
}

fn insert(slot: InsertionSlot, node_id: &str) -> Command {
    Command::InsertAction {
        slot,
        node_id: id(node_id),
        action: log(node_id),
    }
}

#[test]
fn inserts_one_validated_action_and_undoes_it_in_one_command() {
    let original = document();
    let mut editor = EditorSession::new(original.clone());
    assert_eq!(log("new").id(), "system.log");
    assert_eq!(log("new").version(), 1);

    editor.dispatch(insert(slot(), "new")).unwrap();
    assert_eq!(editor.document().revision(), 8);
    assert_eq!(
        editor.document().body(),
        &[conditional(vec![
            log_node("left"),
            log_node("new"),
            log_node("right"),
        ])],
    );

    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(editor.document().revision(), 9);
    assert_eq!(editor.document().body(), original.body());
    assert_eq!(
        editor.dispatch(Command::Undo),
        Err(EditError::NothingToUndo)
    );
}

#[test]
fn rejects_stale_slot_after_insert_and_after_undo() {
    let mut editor = EditorSession::new(document());
    let original_slot = slot();
    editor
        .dispatch(insert(original_slot.clone(), "new"))
        .unwrap();
    let inserted = editor.document().clone();
    assert_eq!(
        editor.dispatch(insert(original_slot.clone(), "late")),
        Err(EditError::StaleRevision {
            expected: 7,
            actual: 8
        }),
    );
    assert_eq!(editor.document(), &inserted);

    editor.dispatch(Command::Undo).unwrap();
    let restored = editor.document().clone();
    assert_eq!(
        editor.dispatch(insert(original_slot, "late")),
        Err(EditError::StaleRevision {
            expected: 7,
            actual: 9
        }),
    );
    assert_eq!(editor.document(), &restored);
    assert_eq!(
        editor.dispatch(Command::Undo),
        Err(EditError::NothingToUndo)
    );
}

#[test]
fn undo_invalidates_a_slot_captured_after_insert_in_an_unchanged_branch() {
    let original = document();
    let mut editor = EditorSession::new(original.clone());
    editor.dispatch(insert(slot(), "new")).unwrap();
    let pending = InsertionSlot {
        revision: editor.document().revision(),
        scope: vec![BranchStep {
            parent: id("condition"),
            branch: Branch::Else,
        }],
        left: Some(id("else_anchor")),
        right: None,
        ..slot()
    };

    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(editor.document().body(), original.body());
    let restored = editor.document().clone();
    assert_eq!(
        editor.dispatch(insert(pending.clone(), "late")),
        Err(EditError::StaleRevision {
            expected: 8,
            actual: 9,
        })
    );
    assert_eq!(editor.document(), &restored);
    assert_eq!(
        editor.dispatch(Command::Undo),
        Err(EditError::NothingToUndo)
    );

    let refreshed = InsertionSlot {
        revision: restored.revision(),
        ..pending
    };
    editor.dispatch(insert(refreshed, "late")).unwrap();
    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(editor.document().body(), original.body());
    assert!(!editor.can_undo());
}

#[test]
fn invalid_workflow_scope_anchors_and_ids_leave_draft_and_undo_unchanged() {
    let original = document();
    let mut editor = EditorSession::new(original.clone());
    let cases = [
        (
            InsertionSlot {
                workflow: id("other"),
                ..slot()
            },
            "new",
            EditError::WrongWorkflow,
        ),
        (
            InsertionSlot {
                scope: vec![BranchStep {
                    parent: id("missing"),
                    branch: Branch::Then,
                }],
                ..slot()
            },
            "new",
            EditError::InvalidScope,
        ),
        (
            InsertionSlot {
                right: Some(id("else_anchor")),
                ..slot()
            },
            "new",
            EditError::InvalidAnchors,
        ),
        (
            InsertionSlot {
                left: None,
                ..slot()
            },
            "new",
            EditError::InvalidAnchors,
        ),
        (
            slot(),
            "else_anchor",
            EditError::DuplicateNode(id("else_anchor")),
        ),
    ];

    for (slot, node_id, error) in cases {
        assert_eq!(editor.dispatch(insert(slot, node_id)), Err(error));
        assert_eq!(editor.document(), &original);
        assert_eq!(
            editor.dispatch(Command::Undo),
            Err(EditError::NothingToUndo)
        );
    }
    assert_eq!(Id::new("invalid.id"), Err(EditError::InvalidId));
}

#[test]
fn orientation_preserves_draft_revision_and_slot_and_survives_undo() {
    let original = document();
    let mut vertical = EditorSession::new(original.clone());
    let mut horizontal = EditorSession::new(original.clone());
    let insertion = insert(slot(), "new");

    horizontal
        .dispatch(Command::SetOrientation(Orientation::Horizontal))
        .unwrap();
    assert_eq!(horizontal.document(), &original);
    assert_eq!(
        horizontal.dispatch(Command::Undo),
        Err(EditError::NothingToUndo)
    );
    assert_eq!(vertical.orientation(), Orientation::Vertical);

    vertical.dispatch(insertion.clone()).unwrap();
    horizontal.dispatch(insertion).unwrap();
    assert_eq!(horizontal.document(), vertical.document());

    horizontal.dispatch(Command::Undo).unwrap();
    assert_eq!(horizontal.document().body(), original.body());
    assert_eq!(horizontal.document().revision(), 9);
    assert_eq!(horizontal.orientation(), Orientation::Horizontal);
}

#[test]
fn empty_root_accepts_an_unanchored_slot() {
    let mut editor = EditorSession::new(WorkflowDocument::new(id("workflow"), 7, vec![]).unwrap());
    let empty = InsertionSlot {
        scope: vec![],
        left: None,
        right: None,
        ..slot()
    };

    editor.dispatch(insert(empty, "first")).unwrap();
    assert_eq!(editor.document().body(), &[log_node("first")]);
}
