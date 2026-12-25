use super::*;
use crate::model::{Document, Draft};
use lensweft_editor::{Action, EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};
use std::{hint::black_box, time::Instant};

fn branch(depth: usize, balanced: bool, index: usize) -> Node {
    let mut then_body = Vec::new();
    let mut else_body = Vec::new();
    if depth > 1 {
        then_body.push(branch(depth - 1, balanced, index * 2));
        if balanced {
            else_body.push(branch(depth - 1, balanced, index * 2 + 1));
        } else if depth.is_multiple_of(2) {
            std::mem::swap(&mut then_body, &mut else_body);
        }
        then_body.push(Node::Action {
            id: Id::new(&format!("log{index}")).unwrap(),
            action: Action::Log {
                message: "ok".into(),
            },
        });
    }
    Node::If {
        id: Id::new(&format!("fork{index}")).unwrap(),
        condition: true,
        then_body,
        else_body,
    }
}

fn cases(mut check: impl FnMut(&str, &Draft)) {
    check("sample", &Draft::sample());
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in [
        ("empty", vec![]),
        ("mixed", vec![branch(3, true, 2), branch(5, false, 3)]),
        ("large", vec![branch(9, true, 1)]),
        ("deep", vec![branch(24, false, 1)]),
    ] {
        let doc = WorkflowDocument::new(Id::new(name).unwrap(), 17, body).unwrap();
        let path = dir.path().join(format!("{name}.lwflow"));
        WorkflowDraft::new(name, EditorSession::new(doc))
            .save_as(&path)
            .unwrap();
        let reopened = Document::open(path).unwrap();
        check(name, reopened.editable().unwrap());
    }
}

fn baseline(draft: &Draft, orientation: Orientation) -> Graph<'_> {
    Graph::layout(draft.root(), orientation, Widths::Recursive, Rc::default())
}

#[test]
fn cached_layout_matches_recursive_layout() {
    cases(|name, draft| {
        for orientation in [Orientation::Vertical, Orientation::Horizontal] {
            let old = baseline(draft, orientation);
            let new = Graph::new(draft.root(), orientation);
            assert_eq!(old.orientation, new.orientation);
            assert_eq!(old.size, new.size);
            let id = |source: Source| source.map(|node| node.id().clone());
            let segments = |graph: &Graph| {
                let lines = graph.segments.iter();
                lines
                    .map(|line| (line.from, line.to, id(line.source)))
                    .collect::<Vec<_>>()
            };
            let arrows = |graph: &Graph| {
                let arrows = graph.arrows.iter().chain(&graph.returns);
                arrows
                    .map(|arrow| (arrow.tip, id(arrow.source)))
                    .collect::<Vec<_>>()
            };
            assert_eq!(segments(&old), segments(&new));
            assert_eq!(arrows(&old), arrows(&new));
            assert_eq!(old.items.len(), new.items.len());
            for (a, b) in old.items.iter().zip(&new.items) {
                assert_eq!(a.origin, b.origin);
                assert_eq!(a.size, b.size);
                assert_eq!(id(a.source), id(b.source));
                match (&a.kind, &b.kind) {
                    (Kind::Start, Kind::Start)
                    | (Kind::End, Kind::End)
                    | (Kind::Join, Kind::Join) => {}
                    (Kind::Branch(x), Kind::Branch(y)) => assert_eq!(x, y),
                    (Kind::Node(x, s), Kind::Node(y, t)) => {
                        assert!(std::ptr::eq(*x, *y));
                        assert_eq!(s, t);
                    }
                    (Kind::Slot(x), Kind::Slot(y)) => {
                        assert_eq!(x.slot, y.slot);
                        assert_eq!(x.key(), y.key());
                        assert_eq!(x.label, y.label);
                        assert_eq!(x.scope, y.scope);
                    }
                    _ => panic!("item order changed in {name} {orientation:?}"),
                }
            }
        }
    });
}

#[test]
fn nested_selection_and_gap_survive_view_changes_and_one_edit_round_trips() {
    use crate::model::View;

    // 63 If nodes and 31 Log actions. Follow four Else branches, then a Then.
    let doc =
        WorkflowDocument::new(Id::new("nested").unwrap(), 17, vec![branch(6, true, 1)]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested.lwflow");
    WorkflowDraft::new("Nested", EditorSession::new(doc.clone()))
        .save_as(&path)
        .unwrap();
    let mut source = Document::open(path.clone()).unwrap();
    let draft = source.editable_mut().unwrap();
    draft.select_view(View::Steps);
    draft.selected = Some(Id::new("log31").unwrap());
    let target = draft.target_after_selection();
    assert!(target.slot.scope.iter().map(|step| step.branch).eq([
        Branch::Else,
        Branch::Else,
        Branch::Else,
        Branch::Else,
        Branch::Then,
    ]));
    assert_eq!(target.slot.left, draft.selected);

    for orientation in [Orientation::Vertical, Orientation::Horizontal] {
        draft.orient(orientation);
        assert!(draft.view == View::Flowchart);
        let selected = draft.selected_node().unwrap();
        assert_eq!(selected.id().as_str(), "log31");
        let graph = Graph::new(draft.root(), draft.editor().orientation());
        let nodes = graph.items.iter().filter_map(|item| match item.kind {
            Kind::Node(node, _) => Some(node),
            _ => None,
        });
        assert_eq!(nodes.clone().count(), 94);
        assert_eq!(
            nodes.filter(|node| std::ptr::eq(*node, selected)).count(),
            1
        );
        assert!(
            graph
                .items
                .iter()
                .any(|item| matches!(&item.kind, Kind::Slot(gap) if gap.slot == target.slot))
        );
        draft.select_view(View::Steps);
        assert!(draft.view == View::Steps);
        assert_eq!(draft.target_after_selection().slot, target.slot);
        assert_eq!(draft.document(), &doc);
        assert!(!draft.editor().can_undo());
    }

    draft
        .insert(&target, &crate::catalog::LOG, "Nested edit")
        .unwrap();
    assert_eq!(draft.target_after_selection().slot.scope, target.slot.scope);
    draft.select_view(View::Flowchart);
    draft.save().unwrap();
    let copy = Document::open(path).unwrap();
    let reopened = copy.editable().unwrap();
    assert_eq!(reopened.document(), draft.document());
    assert_eq!(reopened.editor().orientation(), Orientation::Horizontal);
    assert!(reopened.selected.is_none()); // Selection is session-only.
    draft.undo().unwrap();
    assert_eq!(draft.document().body(), doc.body());
    assert_eq!(draft.document().revision(), doc.revision() + 2);
    assert!(!draft.editor().can_undo());
}

#[test]
fn sequence_edge_move_retains_nested_scope_and_rejects_pre_undo_slot() {
    // The original 94-node parity fixture, plus a new sibling at depth five.
    let doc =
        WorkflowDocument::new(Id::new("nested").unwrap(), 17, vec![branch(6, true, 1)]).unwrap();
    let mut draft = Draft::new(WorkflowDraft::new("Nested", EditorSession::new(doc)));
    draft.selected = Some(Id::new("log31").unwrap());
    let after = draft.target_after_selection();
    draft
        .insert(&after, &crate::catalog::LOG, "Keep my identity")
        .unwrap();
    let original = draft.document().clone();
    let action = draft.action_target().unwrap();
    let edge = draft.sequence_edge(&action.node_id, false).unwrap();
    assert_eq!(edge.scope, after.slot.scope);
    assert_eq!(edge.scope.len(), 5);
    assert!(edge.left.is_none());
    assert_eq!(edge.right.as_ref().unwrap().as_str(), "fork62");
    assert!(
        draft
            .sequence_edge(&Id::new("gone").unwrap(), true)
            .is_none()
    );

    draft.move_action(&action, &edge).unwrap();
    assert_eq!(draft.editor().undo_depth(), 2);
    for orientation in [Orientation::Vertical, Orientation::Horizontal] {
        draft.orient(orientation);
        let moved = draft.sequence_edge(&action.node_id, false).unwrap();
        assert_eq!(moved.scope, edge.scope);
        assert_eq!(moved.right.as_ref(), Some(&action.node_id));
        let graph = Graph::new(draft.root(), orientation);
        assert!(
            graph
                .items
                .iter()
                .any(|item| matches!(&item.kind, Kind::Slot(gap) if gap.slot == moved))
        );
    }
    draft.undo().unwrap();
    let restored = draft.document().clone();
    assert_eq!(restored.body(), original.body());
    assert_eq!(restored.revision(), original.revision() + 2);
    // A new action target cannot make the captured gap current again.
    let fresh = draft.action_target().unwrap();
    assert!(draft.move_action(&fresh, &edge).is_err());
    assert_eq!(draft.document(), &restored);
    assert_eq!(draft.editor().undo_depth(), 1);
    let current = draft.sequence_edge(&fresh.node_id, false).unwrap();
    draft.move_action(&fresh, &current).unwrap();
    assert_eq!(draft.editor().undo_depth(), 2);
    assert_eq!(draft.document().revision(), restored.revision() + 1);
}

#[test]
#[ignore = "manual paired layout timings, run with --release --ignored --nocapture"]
fn layout_timings() {
    cases(|name, draft| {
        for orientation in [Orientation::Vertical, Orientation::Horizontal] {
            let batch = match name {
                "large" => 1,
                "deep" => 8,
                _ => 128,
            };
            let mut samples = [Vec::new(), Vec::new()];
            for round in 0..111 {
                for mode in [round % 2, 1 - round % 2] {
                    let start = Instant::now();
                    for _ in 0..batch {
                        black_box(if mode == 0 {
                            baseline(draft, orientation)
                        } else {
                            Graph::new(draft.root(), orientation)
                        });
                    }
                    if round >= 10 {
                        samples[mode].push(start.elapsed().as_nanos() / batch);
                    }
                }
            }
            for (mode, mut times) in ["recursive", "cached"].into_iter().zip(samples) {
                println!("{name} {orientation:?} {mode} batch={batch} ns={times:?}");
                times.sort_unstable();
                println!(
                    "{name} {orientation:?} {mode} median={} p95={} ns",
                    times[50], times[95]
                );
            }
        }
    });
}
