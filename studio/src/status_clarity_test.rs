use super::*;
use gpui::TestAppContext;

#[gpui::test]
fn a_notice_over_the_canvas_and_the_saved_state_stay_readable_without_empty_controls(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width, dark) in [(Locale::En, 1440., false), (Locale::Vi, 640., true)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(600.)));
        let before = studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            // Actual status label emitted by the existing lost-save path;
            // no filesystem operation is needed to test this presentation.
            s.set_notice(Msg::SaveExternalChange, true);
            w.activate_window();
            c.notify();
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().history_state())
        });
        test.run_until_parked();
        test.simulate_accessibility_activation();
        test.update(|w, c| w.draw(c).clear(c));
        let bar = test.debug_bounds("studio-status").expect("native status");
        let msg = test
            .debug_bounds("status-message")
            .expect("actual error message");
        let doc = test
            .debug_bounds("studio-document-status")
            .expect("document state");
        assert!(msg.size.width > px(0.) && doc.size.width > px(0.));
        let shell_bar = test.debug_bounds("studio-document-titlebar").unwrap();
        assert!(bar.contains(&msg.center()) && shell_bar.contains(&doc.center()));
        assert!(doc.bottom() <= bar.top());
        assert!(msg.top() >= bar.top() && msg.bottom() <= bar.bottom());
        test.update(|w, c| {
            let s = studio.read(c);
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            for (role, label) in [
                ("Alert", locale.label(Msg::SaveExternalChange).to_owned()),
                ("Status", s.document_status()),
            ] {
                assert!(tree["nodes"].as_object().unwrap().values().any(|n| {
                    n["aria"]["role"] == role && n["aria"]["label"] == label.as_str()
                }));
            }
        });
        // A problem stays until it is closed; news leaves by itself.
        test.executor()
            .advance_clock(std::time::Duration::from_secs(60));
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("status-message").is_some());
        // Hover exact clipped document status: full tooltip remains
        // available and separate from the actual error notice.
        test.simulate_mouse_move(doc.center(), None, Default::default());
        test.run_until_parked();
        test.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        test.update(|w, c| {
            let expected = studio.read(c).document_status();
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    // Save stands there now, and tells the state as well.
                    .any(|n| n["aria"]["role"] == "Tooltip"
                        && n["aria"]["label"]
                            .as_str()
                            .is_some_and(|label| label.ends_with(&expected)))
            );
        });
        let close = test.debug_bounds("studio-status-close").unwrap();
        test.simulate_click(close.center(), Default::default());
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("studio-status").is_none());
        studio.update_in(test, |s, _, c| {
            s.set_notice(Msg::UpdatedLog, false);
            c.notify();
        });
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("status-message").is_some());
        test.executor()
            .advance_clock(std::time::Duration::from_secs(7));
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("studio-status").is_none());
        studio.update_in(test, |s, _, c| {
            s.set_status("", false);
            c.notify();
        });
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("status-message").is_none());
        assert!(test.debug_bounds("studio-document-status").is_some());
        test.update(|w, c| {
            let s = studio.read(c);
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|n| {
                n["aria"]["role"] == "Status"
                    && n["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label.starts_with(&s.document_status()))
            }));
            let draft = s.document.editable().unwrap();
            assert_eq!(
                (draft.workflow_bytes(), draft.editor().history_state()),
                before
            );
        });
    }
}
