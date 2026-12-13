use lensweft_editor::{
    Action, Branch, BranchStep, Command, EditError, EditorSession, Id, InsertionSlot, Node,
    WorkflowDocument,
};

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
