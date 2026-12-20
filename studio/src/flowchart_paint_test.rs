use super::{Camera, Document, Draft, Graph, Kind, Locale, Studio, View, ZoomOut, bind_keys};
use gpui::{TestAppContext, VisualTestContext, point, px, size};
use lensweft_editor::{
    Action, EditorSession, Id, Node, Orientation, WorkflowDocument, workflow::WorkflowDraft,
};

#[gpui::test]
fn flowchart_merge_port_stays_readable_and_centered_at_minimum_zoom(cx: &mut TestAppContext) {
    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, orientation, width, height, keys) in [
        (
            Locale::En,
            Orientation::Vertical,
            960.,
            540.,
            "alt-1 ctrl-0",
        ),
        (
            Locale::Vi,
            Orientation::Horizontal,
            352.,
            320.,
            "alt-2 ctrl-0",
        ),
    ] {
        let node_id = Id::new("join-origin").unwrap();
        let action = |id: &str| Node::Action {
            id: Id::new(id).unwrap(),
            action: Action::Log {
                message: "Authored branch fixture".into(),
            },
        };
        let fixture = WorkflowDocument::new(
            Id::new("one-flowchart-merge").unwrap(),
            0,
            vec![
                Node::If {
                    id: Id::new("choose-path").unwrap(),
                    condition: true,
                    then_body: vec![action("join-origin")],
                    else_body: vec![action("other-path")],
                },
                action("continues-after-merge"),
            ],
        )
        .unwrap();
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        studio.update_in(test, |s, w, c| {
            let mut draft =
                Draft::new(WorkflowDraft::new("One merge", EditorSession::new(fixture)));
            draft.selected = Some(node_id.clone());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_keystrokes(keys);
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        let measure = |test: &mut VisualTestContext, scale: f32| {
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
            let port = test
                .debug_bounds("flowchart-merge-port")
                .expect("SETUP: one mounted merge port");
            test.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(d.editor().orientation(), orientation);
                assert!(d.view == View::Flowchart);
                assert_eq!(d.selected.as_ref(), Some(&node_id));
                let graph = Graph::new(d.root(), orientation);
                let center = |origin: (f32, f32), extent: (f32, f32)| {
                    point(
                        px((origin.0 + extent.0 / 2.) * scale),
                        px((origin.1 + extent.1 / 2.) * scale),
                    )
                };
                let join = graph
                    .items
                    .iter()
                    .find(|item| matches!(item.kind, Kind::Join))
                    .unwrap();
                let card = graph
                    .items
                    .iter()
                    .find(|item| matches!(&item.kind, Kind::Node(node, _) if node.id() == &node_id))
                    .unwrap();
                let painted_card = s.canvas_controls.borrow()["node-join-origin"].bounds.get();
                let expected = painted_card.center() + center(join.origin, join.size)
                    - center(card.origin, card.size);
                assert!(
                    f32::from(port.center().x - expected.x).abs() <= 1.
                        && f32::from(port.center().y - expected.y).abs() <= 1.,
                    "MERGE_PAINT_CENTER_MOVED: {locale:?} expected {expected:?}, got {port:?}",
                );
            });
            port
        };
        let before = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.camera == Camera::Actual);
            (d.workflow_bytes(), d.editor().history_state())
        });
        let normal = measure(test, 1.);
        assert!(
            f32::from(normal.size.width - px(8.)).abs() <= 0.05
                && f32::from(normal.size.height - px(8.)).abs() <= 0.05
        );
        for _ in 0..8 {
            test.dispatch_action(ZoomOut);
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
        }
        let small = measure(test, 0.4);
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.camera == Camera::Manual(0.4));
            assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            assert_eq!(d.editor().undo_depth(), 0);
        });
        assert!(
            small.size.width >= px(5.95) && small.size.height >= px(5.95),
            "FLOWCHART_MERGE_PORT_SHRANK_BELOW_PAINT_FLOOR ({locale:?}): {small:?}",
        );
    }
}
