use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

fn paint(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
}

fn authored_document() -> WorkflowDocument {
    let id = |value: &str| Id::new(value).unwrap();
    let action = |value: &str| Node::Action {
        id: id(value),
        action: Action::Log {
            message: "Identical workflow title".into(),
        },
    };
    WorkflowDocument::new(
        id("designer-sequence-peer-navigation"),
        0,
        vec![Node::If {
            id: id("enclosing"),
            condition: false,
            then_body: vec![
                action("then-head"),
                Node::If {
                    id: id("nested-if"),
                    condition: true,
                    then_body: (0..24).map(|i| action(&format!("nested-{i:02}"))).collect(),
                    else_body: vec![action("nested-else")],
                },
                action("then-tail"),
            ],
            else_body: vec![action("outside-arm")],
        }],
    )
    .unwrap()
}

#[gpui::test]
fn designer_moves_between_real_same_sequence_peers_and_preserves_normal_navigation(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let workflow = authored_document();
    for (locale, width, height, view, change) in [
        (Locale::Vi, 352., 320., View::Steps, "alt-3"),
        (Locale::En, 1320., 780., View::Flowchart, "alt-1"),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            let draft = Draft::new(WorkflowDraft::new(
                "Peer navigation",
                EditorSession::new(workflow.clone()),
            ));
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_keystrokes(&format!("alt-1 {change} home right"));
        paint(test);
        let (wire, history) = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(d.view == view);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "then-head");
            (d.portable_test_wire().unwrap(), d.editor().history_state())
        });

        for (keys, expected) in [
            ("ctrl-up", "then-head"), // no ancestor or other arm
            ("ctrl-down", "nested-if"),
            ("down", "nested-00"), // ordinary traversal still enters descendants
            ("left", "nested-if"),
            ("ctrl-down", "then-tail"), // skip the entire nested subtree
            ("ctrl-down", "then-tail"), // don't spill into Else
            ("down", "outside-arm"),    // ordinary traversal still crosses branches
            ("left right", "then-head"),
            ("ctrl-down", "nested-if"),
            ("ctrl-up", "then-head"),
        ] {
            test.simulate_keystrokes(keys);
            paint(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                let controls = s.canvas_controls.borrow();
                let row = &controls[&format!("node-{expected}")];
                assert_eq!(
                    draft.selected.as_ref().unwrap().as_str(),
                    expected,
                    "{keys}"
                );
                assert!(row.focus.is_focused(w), "{keys}");
                assert!(
                    s.scroll.bounds().contains(&row.bounds.get().center()),
                    "{keys}: focused peer should remain physically exposed"
                );
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
                assert_eq!(draft.editor().history_state(), history);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }

        // A focused top-level Designer view control has no node ownership;
        // Ctrl+Down must not use an unrelated retained selection.
        studio.update_in(test, |s, w, c| {
            assert!(s.steps_focus.is_rendered(w));
            w.focus(&s.steps_focus, c);
        });
        let before = studio.read_with(test, |s, _| s.scroll.offset());
        test.simulate_keystrokes("ctrl-down");
        paint(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.steps_focus.is_focused(w));
            assert_eq!(s.scroll.offset(), before);
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "then-head");
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
        });
    }
}
