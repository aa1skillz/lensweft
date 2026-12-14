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

fn set_message(revision: u64, node: &str, value: &str) -> Command {
    Command::SetBinding {
        workflow: id("workflow"),
        revision,
        node_id: id(node),
        binding: lensweft_editor::Binding::LogMessage(value.to_owned()),
    }
}

#[test]
fn set_binding_and_insertion_share_one_history_without_replacing_nodes() {
    let original = document();
    let mut editor = EditorSession::new(original.clone());
    editor.dispatch(insert(slot(), "new")).unwrap();
    let inserted = editor.document().clone();
    assert_eq!(editor.undo_depth(), 1);
    let value = "  Cà phê ☕\r\n\tĐã nhận  ";
    editor.dispatch(set_message(8, "new", value)).unwrap();
    assert_eq!(editor.undo_depth(), 2);
    editor.dispatch(set_message(9, "new", value)).unwrap();
    assert_eq!(editor.undo_depth(), 2);
    assert_eq!(editor.document().revision(), 9);
    assert_eq!(
        editor.document().body(),
        &[conditional(vec![
            log_node("left"),
            Node::Action {
                id: id("new"),
                action: log(value)
            },
            log_node("right")
        ])]
    );
    editor
        .dispatch(Command::SetOrientation(Orientation::Horizontal))
        .unwrap();
    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(editor.document().body(), inserted.body());
    assert_eq!(editor.document().revision(), 10);
    assert_eq!(editor.undo_depth(), 1);
    assert_eq!(editor.orientation(), Orientation::Horizontal);
    assert!(matches!(
        editor.dispatch(set_message(8, "new", "late")),
        Err(EditError::StaleRevision { .. })
    ));
    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(editor.document().body(), original.body());
    assert!(!editor.can_undo());
}

#[test]
fn invalid_bindings_do_not_change_revision_or_undo() {
    let original = document();
    let mut editor = EditorSession::new(original.clone());
    for (node, value) in [
        ("missing", "x"),
        ("condition", "x"),
        ("left", ""),
        ("else_anchor", " \n\t"),
    ] {
        assert_eq!(
            editor.dispatch(set_message(7, node, value)),
            Err(EditError::InvalidBinding)
        );
    }
    assert_eq!(
        editor.dispatch(Command::SetBinding {
            workflow: id("other"),
            revision: 7,
            node_id: id("left"),
            binding: lensweft_editor::Binding::LogMessage("x".into())
        }),
        Err(EditError::WrongWorkflow)
    );
    assert_eq!(
        editor.dispatch(set_message(6, "left", "late")),
        Err(EditError::StaleRevision {
            expected: 6,
            actual: 7
        })
    );
    assert_eq!(editor.document(), &original);
    assert!(!editor.can_undo());
    editor.dispatch(set_message(7, "else_anchor", "x")).unwrap();
    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(editor.document().body(), original.body());
    assert!(!editor.can_undo());
}

#[test]
fn exhausted_revision_preserves_current_binding_and_history() {
    let mut editor = EditorSession::new(
        WorkflowDocument::new(id("workflow"), u64::MAX - 1, vec![log_node("left")]).unwrap(),
    );
    editor
        .dispatch(set_message(u64::MAX - 1, "left", "last"))
        .unwrap();
    let committed = editor.document().clone();
    assert_eq!(
        editor.dispatch(set_message(u64::MAX, "left", "overflow")),
        Err(EditError::RevisionExhausted)
    );
    assert_eq!(
        editor.dispatch(Command::Undo),
        Err(EditError::RevisionExhausted)
    );
    assert_eq!(editor.document(), &committed);
    assert_eq!(editor.undo_depth(), 1);
    assert!(editor.can_undo());
}

#[test]
fn condition_literal_keeps_both_branches_and_rejects_stale_or_wrong_targets() {
    use lensweft_editor::Binding;
    let before = document();
    let mut editor = EditorSession::new(before.clone());
    let change = |node, value| Command::SetBinding {
        workflow: id("workflow"),
        revision: 7,
        node_id: id(node),
        binding: Binding::Condition(value),
    };
    editor.dispatch(change("condition", true)).unwrap();
    assert_eq!(
        editor.dispatch(change("left", false)),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(editor.undo_depth(), 0);
    editor.dispatch(change("condition", false)).unwrap();
    assert!(matches!(
        editor.document().body(),
        [Node::If {
            condition: false,
            ..
        }]
    ));
    assert!(matches!(
        editor.dispatch(change("condition", true)),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(editor.undo_depth(), 1);
    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(editor.document().body(), before.body());
    assert_eq!(editor.document().revision(), 9);
}
