use lensweft_editor::{
    workflow::{
        decode, open, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError,
        MAX_WORKFLOW_BYTES,
    },
    Action, Branch, BranchStep, Command, EditError, EditorSession, Id, InsertionSlot, Node,
    WorkflowDocument,
};
use serde_json::{json, Value};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn log(name: &str) -> Node {
    Node::Action {
        id: id(name),
        action: Action::Log {
            message: name.into(),
        },
    }
}

fn nested() -> Vec<BranchStep> {
    vec![
        BranchStep {
            parent: id("outer"),
            branch: Branch::Then,
        },
        BranchStep {
            parent: id("inner"),
            branch: Branch::Else,
        },
    ]
}

fn tree(children: Vec<Node>) -> Vec<Node> {
    vec![
        log("root"),
        Node::If {
            id: id("outer"),
            condition: true,
            then_body: vec![Node::If {
                id: id("inner"),
                condition: false,
                then_body: vec![log("other")],
                else_body: children,
            }],
            else_body: vec![],
        },
    ]
}

fn editor(body: Vec<Node>) -> EditorSession {
    EditorSession::new(WorkflowDocument::new(id("flow"), 5, body).unwrap())
}

fn slot(revision: u64, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision,
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    }
}

fn mov(name: &str, slot: InsertionSlot) -> Command {
    Command::MoveAction {
        node_id: id(name),
        slot,
    }
}

fn delete(name: &str, revision: u64, scope: Vec<BranchStep>) -> Command {
    Command::DeleteAction {
        node_id: id(name),
        workflow: id("flow"),
        revision,
        scope,
    }
}

#[test]
fn every_root_gap_uses_pre_removal_neighbors_and_one_inverse() {
    let names = ["a", "b", "c", "d"];
    for source in names {
        for gap in 0..=names.len() {
            let original = names.map(log).to_vec();
            let mut session = editor(original.clone());
            let root = session.history_state();
            let (before, after) = names.split_at(gap);
            let target = slot(5, before.last().copied(), after.first().copied());
            session.dispatch(mov(source, target)).unwrap();
            let others = |part: &[&str]| {
                part.iter()
                    .filter(|&&s| s != source)
                    .map(|s| log(s))
                    .collect::<Vec<_>>()
            };
            let expected = [others(before), vec![log(source)], others(after)].concat();
            assert_eq!(session.document().body(), expected);
            let changed = expected != original;
            assert_eq!(session.undo_depth(), usize::from(changed));
            assert_eq!(session.document().revision(), 5 + u64::from(changed));
            assert_eq!(session.history_state() != root, changed);
            if changed {
                session.dispatch(Command::Undo).unwrap();
                assert_eq!(session.document().body(), original);
                assert_eq!(session.document().revision(), 7);
                assert_eq!(session.history_state(), root);
                assert!(!session.can_undo());
            }
        }
    }
}

#[test]
fn nested_move_delete_to_empty_and_undo_each_predecessor() {
    let original = tree(vec![log("a"), log("b")]);
    let mut session = editor(original.clone());
    let root = session.history_state();
    let mut target = slot(5, None, Some("a"));
    target.scope = nested();
    session.dispatch(mov("b", target)).unwrap();
    let moved = session.history_state();
    assert_ne!(moved, root);
    assert_eq!(session.document().body(), tree(vec![log("b"), log("a")]));
    session.dispatch(delete("b", 6, nested())).unwrap();
    let single = session.history_state();
    assert_ne!(single, moved);
    session.dispatch(delete("a", 7, nested())).unwrap();
    assert_eq!(session.document().body(), tree(vec![]));
    assert_eq!(session.undo_depth(), 3);
    for (revision, state, body) in [
        (9, single, tree(vec![log("a")])),
        (10, moved, tree(vec![log("b"), log("a")])),
        (11, root, original),
    ] {
        session.dispatch(Command::Undo).unwrap();
        assert_eq!(session.history_state(), state);
        assert_eq!(session.document().revision(), revision);
        assert_eq!(session.document().body(), body);
    }
}

#[test]
fn rejected_targets_leave_prior_history_intact() {
    let body = tree(vec![log("a"), log("b")]);
    let mut session = editor(body.clone());
    session
        .dispatch(mov("root", slot(5, Some("outer"), None)))
        .unwrap();
    let saved = session.history_state();
    let current = session.document().clone();
    let start = slot(6, None, Some("outer"));
    let wrong = InsertionSlot {
        workflow: id("wrong"),
        ..start.clone()
    };
    let cross = InsertionSlot {
        scope: nested(),
        ..slot(6, Some("b"), None)
    };
    let bad_path = vec![BranchStep {
        parent: id("root"),
        branch: Branch::Then,
    }];
    use EditError::*;
    for (cmd, error) in [
        (mov("root", wrong), WrongWorkflow),
        (
            Command::DeleteAction {
                workflow: id("wrong"),
                revision: 6,
                scope: vec![],
                node_id: id("root"),
            },
            WrongWorkflow,
        ),
        (mov("root", cross), InvalidScope),
        (mov("outer", start.clone()), InvalidScope),
        (mov("missing", start.clone()), InvalidScope),
        (delete("a", 6, vec![]), InvalidScope),
        (delete("outer", 6, vec![]), InvalidScope),
        (delete("missing", 6, nested()), InvalidScope),
        (delete("root", 6, bad_path.clone()), InvalidScope),
        (
            mov(
                "root",
                InsertionSlot {
                    scope: bad_path,
                    ..start.clone()
                },
            ),
            InvalidScope,
        ),
        (mov("root", slot(6, None, None)), InvalidAnchors),
        (mov("root", slot(6, Some("outer"), None)), InvalidAnchors),
        (
            mov("root", slot(6, Some("root"), Some("root"))),
            InvalidAnchors,
        ),
        (mov("root", slot(6, Some("missing"), None)), InvalidAnchors),
        (mov("root", slot(6, None, Some("a"))), InvalidAnchors),
        (
            Command::InsertAction {
                slot: start,
                node_id: id("other"),
                action: Action::Log {
                    message: String::new(),
                },
            },
            DuplicateNode(id("other")),
        ),
    ] {
        assert_eq!(session.dispatch(cmd), Err(error));
        assert_eq!(session.document(), &current);
        assert_eq!(session.history_state(), saved);
        assert_eq!(session.undo_depth(), 1);
    }
    session.dispatch(Command::Undo).unwrap();
    assert_eq!(session.document().body(), body);
    assert_eq!(
        WorkflowDocument::new(id("flow"), 0, tree(vec![log("root")])),
        Err(DuplicateNode(id("root")))
    );
}

#[test]
fn slots_expire_across_move_undo_and_divergent_delete_at_saved_depth() {
    let mut session = editor(vec![log("a"), log("b"), log("c")]);
    let pending = |revision| mov("a", slot(revision, Some("c"), None));
    session
        .dispatch(mov("b", slot(5, None, Some("a"))))
        .unwrap();
    let saved = session.history_state();
    let stale = |expected, actual| Err(EditError::StaleRevision { expected, actual });
    assert_eq!(session.dispatch(pending(5)), stale(5, 6));
    session.dispatch(Command::Undo).unwrap();
    assert_eq!(session.dispatch(pending(6)), stale(6, 7));
    assert_eq!(session.dispatch(delete("b", 5, vec![])), stale(5, 7));
    session.dispatch(delete("b", 7, vec![])).unwrap();
    assert_eq!(session.dispatch(pending(7)), stale(7, 8));
    assert_eq!(session.dispatch(pending(6)), stale(6, 8));
    assert_ne!(session.history_state(), saved);
    assert_eq!(session.undo_depth(), 1);
    assert_eq!(session.document().revision(), 8);
    assert_eq!(session.document().body(), [log("a"), log("c")]);
}

fn insert_if(slot: InsertionSlot, node_id: &str, condition: bool) -> Command {
    Command::InsertIf {
        slot,
        node_id: id(node_id),
        condition,
    }
}

#[test]
fn root_boolean_if_is_one_edit_and_reopens_as_the_existing_v1_node() {
    for condition in [false, true] {
        let original = tree(vec![log("existing-child")]);
        let mut draft = WorkflowDraft::new("Structural edits", editor(original.clone()));
        let initial_history = draft.editor().history_state();
        draft
            .dispatch(insert_if(
                slot(5, Some("root"), Some("outer")),
                "review",
                condition,
            ))
            .unwrap();

        let mut expected = original.clone();
        expected.insert(
            1,
            Node::If {
                id: id("review"),
                condition,
                then_body: vec![],
                else_body: vec![],
            },
        );
        assert_eq!(draft.editor().document().body(), expected);
        assert_eq!(draft.editor().document().revision(), 6);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_ne!(draft.editor().history_state(), initial_history);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("root-if.lwflow");
        draft.save_as(&path).unwrap();
        let saved = std::fs::read(&path).unwrap();
        let wire: Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(
            wire["body"][1],
            json!({
                "id": "review",
                "kind": "if",
                "condition": {"kind": "literal", "value": {"type": "Boolean", "value": condition}},
                "then": [],
                "else": []
            })
        );
        let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
            panic!("existing v1 codec must reopen the authored If as editable");
        };
        assert_eq!(reopened.editor().document(), draft.editor().document());
        assert_eq!(reopened.to_bytes().unwrap(), saved);
        assert_eq!(reopened.editor().undo_depth(), 0);

        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().document().body(), original);
        assert_eq!(draft.editor().document().revision(), 7);
        assert_eq!(draft.editor().history_state(), initial_history);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(std::fs::read(path).unwrap(), saved);
    }
}

#[test]
fn root_boolean_if_accepts_an_exact_empty_root_gap() {
    let mut session = editor(vec![]);
    session
        .dispatch(insert_if(slot(5, None, None), "first", false))
        .unwrap();
    assert_eq!(
        session.document().body(),
        [Node::If {
            id: id("first"),
            condition: false,
            then_body: vec![],
            else_body: vec![]
        }]
    );
    session.dispatch(Command::Undo).unwrap();
    assert!(session.document().body().is_empty());
    assert_eq!(session.undo_depth(), 0);
}

#[test]
fn root_boolean_if_refusals_preserve_bytes_revision_and_prior_history() {
    let original = tree(vec![log("leaf")]);
    let mut draft = WorkflowDraft::new("Structural refusals", editor(original.clone()));
    draft
        .dispatch(mov("root", slot(5, Some("outer"), None)))
        .unwrap();
    let snapshot = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let current = slot(6, None, Some("outer"));
    for (candidate, node_id, error) in [
        (
            InsertionSlot {
                workflow: id("wrong"),
                ..current.clone()
            },
            "review",
            EditError::WrongWorkflow,
        ),
        (
            slot(5, None, Some("outer")),
            "review",
            EditError::StaleRevision {
                expected: 5,
                actual: 6,
            },
        ),
        (
            InsertionSlot {
                scope: nested(),
                ..slot(6, None, Some("leaf"))
            },
            "review",
            EditError::InvalidScope,
        ),
        (
            slot(6, None, Some("leaf")),
            "review",
            EditError::InvalidAnchors,
        ),
        (
            slot(6, Some("root"), Some("outer")),
            "review",
            EditError::InvalidAnchors,
        ),
        (
            current.clone(),
            "outer",
            EditError::DuplicateNode(id("outer")),
        ),
        (current, "leaf", EditError::DuplicateNode(id("leaf"))),
    ] {
        assert_eq!(
            draft.dispatch(insert_if(candidate, node_id, true)),
            Err(error)
        );
        assert_eq!(draft.to_bytes().unwrap(), snapshot);
        assert_eq!(draft.editor().document().revision(), 6);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 1);
    }
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), original);
    assert_eq!(
        draft.dispatch(insert_if(
            slot(5, Some("root"), Some("outer")),
            "review",
            true
        )),
        Err(EditError::StaleRevision {
            expected: 5,
            actual: 7
        })
    );
    assert_eq!(draft.editor().document().body(), original);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn root_boolean_if_revision_exhaustion_is_atomic() {
    let mut session =
        EditorSession::new(WorkflowDocument::new(id("flow"), u64::MAX, vec![log("root")]).unwrap());
    let initial = session.document().clone();
    let history = session.history_state();
    assert_eq!(
        session.dispatch(insert_if(
            slot(u64::MAX, None, Some("root")),
            "review",
            true
        )),
        Err(EditError::RevisionExhausted)
    );
    assert_eq!(session.document(), &initial);
    assert_eq!(session.history_state(), history);
    assert_eq!(session.undo_depth(), 0);
}

#[test]
fn root_boolean_if_draft_preflights_the_actual_wire_before_recording_undo() {
    const NAME: &str = "Structural edits";

    fn seeded(message_len: usize) -> WorkflowDraft {
        WorkflowDraft::new(
            NAME,
            editor(vec![Node::Action {
                id: id("root"),
                action: Action::Log {
                    message: "x".repeat(message_len),
                },
            }]),
        )
    }
    let insert = |condition| insert_if(slot(5, Some("root"), None), "review", condition);

    // Calibrate against the actual v1 serialization, including the compact
    // fallback at the cap. Only the ASCII filler string changes size.
    let mut calibration = seeded(1);
    calibration.dispatch(insert(true)).unwrap();
    let wire: Value = serde_json::from_slice(&calibration.to_bytes().unwrap()).unwrap();
    let compact_len = serde_json::to_vec(&wire).unwrap().len();
    let padding = MAX_WORKFLOW_BYTES - compact_len + 1;

    let mut draft = seeded(padding);
    let original = draft.editor().document().clone();
    let initial_history = draft.editor().history_state();
    let initial_wire = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(opened) = decode(&initial_wire).unwrap() else {
        panic!("fixture initially persists as an editable v1 workflow");
    };
    assert_eq!(opened.editor().document(), &original);

    // The structure-only path still permits the root action; the persisted
    // draft alone must refuse the one extra byte in the false literal.
    let mut structure_only = EditorSession::new(original.clone());
    structure_only.dispatch(insert(false)).unwrap();
    assert!(matches!(
        WorkflowDraft::new(NAME, structure_only).to_bytes(),
        Err(WorkflowError::TooLarge)
    ));
    assert_eq!(
        draft.dispatch_with_diagnostic(insert(false)),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.editor().document(), &original);
    assert_eq!(draft.editor().history_state(), initial_history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.to_bytes().unwrap(), initial_wire);

    for (draft, literal) in [(&mut draft, true), (&mut seeded(padding - 1), false)] {
        let original = draft.editor().document().clone();
        let history = draft.editor().history_state();
        draft.dispatch_with_diagnostic(insert(literal)).unwrap();
        assert_eq!(draft.editor().document().revision(), 6);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_ne!(draft.editor().history_state(), history);
        let bytes = draft.to_bytes().unwrap();
        assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("exact-fit Boolean If must reopen as editable");
        };
        assert_eq!(reopened.editor().document(), draft.editor().document());
        assert_eq!(
            reopened.editor().document().body()[1],
            Node::If {
                id: id("review"),
                condition: literal,
                then_body: vec![],
                else_body: vec![],
            }
        );

        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().document().body(), original.body());
        assert_eq!(draft.editor().document().revision(), 7);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}
