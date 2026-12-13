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
    Graph::layout(draft.root(), orientation, Widths::Recursive)
}

#[test]
fn cached_layout_matches_recursive_layout() {
    cases(|name, draft| {
        for orientation in [Orientation::Vertical, Orientation::Horizontal] {
            let old = baseline(draft, orientation);
            let new = Graph::new(draft.root(), orientation);
            assert_eq!(old.orientation, new.orientation);
            assert_eq!(old.size, new.size);
            assert_eq!(old.segments, new.segments);
            assert_eq!(old.arrows, new.arrows);
            assert_eq!(old.items.len(), new.items.len());
            for (a, b) in old.items.iter().zip(&new.items) {
                assert_eq!(a.origin, b.origin);
                assert_eq!(a.size, b.size);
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
