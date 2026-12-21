use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

const CARD: &str = "node-resize-tail";

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
}

fn advance_layout(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.simulate_next_frame(c);
        w.draw(c).clear(c);
    });
}

fn mount(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    let id = |value: &str| Id::new(value).unwrap();
    let action = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Identical authored label".into(),
        },
    };
    let doc = WorkflowDocument::new(
        id("resize-focus"),
        0,
        vec![Node::If {
            id: id("outer"),
            condition: false,
            then_body: vec![action("not-selected")],
            else_body: (0..30)
                .map(|i| action(&format!("prefix-{i:02}")))
                .chain(std::iter::once(action("resize-tail")))
                .collect(),
        }],
    )
    .unwrap();
    let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(1320.), px(768.)));
    studio.update_in(test, |s, w, c| {
        let draft = Draft::new(WorkflowDraft::new(
            "Resize keeps the focused card",
            EditorSession::new(doc),
        ));
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
        w.activate_window();
    });
    test.simulate_keystrokes("alt-1 ctrl-0 end");
    draw(test);
    (studio, test)
}

#[gpui::test]
fn narrowing_flowchart_across_two_layouts_keeps_exact_focused_card_visible(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let (studio, test) = mount(cx, locale);
        let (focus, wire, history) = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let card = &controls[CARD];
            let area = s.flow_bounds().unwrap();
            assert!(w.is_window_active() && card.focus.is_focused(w));
            assert!(area.contains(&card.bounds.get().center()));
            assert!(s.scroll.offset().y < px(0.) && matches!(s.camera, Camera::Actual));
            (
                card.focus.clone(),
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
            )
        });

        test.simulate_resize(size(px(640.), px(480.)));
        // Deliver one real frame in between native resize notifications.
        // Its layout clips the old point before the deferred correction.
        advance_layout(test);
        studio.read_with(test, |s, _| {
            assert!(
                !s.flow_bounds()
                    .unwrap()
                    .contains(&s.canvas_controls.borrow()[CARD].bounds.get().center()),
                "SETUP: first actual resized layout clips the old card"
            )
        });
        test.simulate_resize(size(px(352.), px(320.)));
        advance_layout(test);
        advance_layout(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&s.canvas_controls.borrow()[CARD].bounds.get().center()),
                "{locale:?}: compact viewport must expose the exact focused card"
            );
            assert!(focus.is_focused(w) && matches!(s.camera, Camera::Actual));
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "resize-tail");
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn narrowing_flowchart_reveals_the_tabbed_card_without_replacing_selected_properties(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let (studio, test) = mount(cx, locale);
        let card_key = "node-prefix-29";
        for _ in 0..4 {
            if test.update(|w, c| {
                studio.read(c).canvas_controls.borrow()[card_key]
                    .focus
                    .is_focused(w)
            }) {
                break;
            }
            test.simulate_keystrokes("shift-tab");
            draw(test);
        }
        let (focus, wire, history) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let cards = s.canvas_controls.borrow();
            let tabbed = &cards[card_key];
            assert!(tabbed.focus.is_focused(w) && !cards[CARD].focus.is_focused(w));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "resize-tail");
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&tabbed.bounds.get().center())
            );
            (
                tabbed.focus.clone(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
            )
        });
        test.simulate_resize(size(px(640.), px(480.)));
        advance_layout(test);
        studio.read_with(test, |s, _| {
            assert!(
                !s.flow_bounds()
                    .unwrap()
                    .contains(&s.canvas_controls.borrow()[card_key].bounds.get().center()),
                "SETUP: first resized layout clips the previously visible Tab-owned card"
            );
        });
        test.simulate_resize(size(px(352.), px(320.)));
        for _ in 0..4 {
            advance_layout(test);
        }
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let cards = s.canvas_controls.borrow();
            assert!(focus.is_focused(w) && focus == cards[card_key].focus);
            assert!(
                s.flow_bounds().unwrap().contains(&cards[card_key].bounds.get().center()),
                "{locale:?}: compact resize must not strand the exact unselected card that owns focus"
            );
            assert!(matches!(s.camera, Camera::Actual));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "resize-tail");
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn resizing_keeps_the_fitting_focused_card_fully_visible_without_recentering(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::En, 1320., 768.), (Locale::Vi, 640., 480.)] {
        let (studio, test) = mount(cx, locale);
        // Exercise the same trim both with a wide dock and with a compact
        // workbench, after the preceding band transition has settled.
        test.simulate_resize(size(px(width), px(height)));
        for _ in 0..4 {
            advance_layout(test);
        }
        let (focus, wire, history) = studio.update_in(test, |s, w, _| {
            let draft = s.document.editable().unwrap();
            let cards = s.canvas_controls.borrow();
            let card = &cards[CARD];
            let viewport = s.flow_bounds().unwrap();
            assert!(w.is_window_active() && card.focus.is_focused(w));
            assert!(matches!(s.camera, Camera::Actual));
            // Seed the real scroll handle to a measured eight-DIP gap. The
            // viewport observer and subsequent repair use actual native resize.
            let dy = viewport.bottom() - card.bounds.get().bottom() - px(8.);
            s.scroll_to(s.scroll.offset() + point(px(0.), dy), w);
            (
                card.focus.clone(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
            )
        });
        draw(test);
        studio.read_with(test, |s, _| {
            let viewport = s.flow_bounds().unwrap();
            let card = s.canvas_controls.borrow()[CARD].bounds.get();
            assert!(
                (viewport.bottom() - card.bottom() - px(8.)).abs() <= px(0.05),
                "SETUP: measured focused card starts fully visible"
            );
        });

        test.simulate_resize(size(px(width), px(height - 16.)));
        advance_layout(test);
        let (seeded, clipped_by) = studio.read_with(test, |s, _| {
            let viewport = s.flow_bounds().unwrap();
            let card = s.canvas_controls.borrow()[CARD].bounds.get();
            let clipped_by = card.bottom() - viewport.bottom();
            assert!(
                clipped_by > px(0.)
                    && viewport.contains(&card.center())
                    && card.size.height <= viewport.size.height,
                "SETUP: the real resized aperture clips only the edge of the fitting card"
            );
            (s.scroll.offset(), clipped_by)
        });
        for _ in 0..3 {
            advance_layout(test);
        }
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let cards = s.canvas_controls.borrow();
            let viewport = s.flow_bounds().unwrap();
            let card = cards[CARD].bounds.get();
            assert!(
                card.bottom() <= viewport.bottom() + px(0.05),
                "RESIZE_CLIPPED_FOCUSED_CARD_EDGE"
            );
            assert_eq!(s.scroll.offset().x, seeded.x);
            assert!((s.scroll.offset().y - seeded.y + clipped_by).abs() <= px(0.05));
            assert!(focus.is_focused(w) && focus == cards[CARD].focus);
            assert!(matches!(s.camera, Camera::Actual) && s.navigation.resize_focus.is_none());
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "resize-tail");
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn camera_reset_retires_pending_resized_card_visibility(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::Vi);
    test.simulate_resize(size(px(352.), px(320.)));
    advance_layout(test);
    // A newer explicit 1:1 reset owns the origin; no pending resize may
    // restore the old focused card after it.
    test.simulate_keystrokes("ctrl-0");
    advance_layout(test);
    advance_layout(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert_eq!(s.scroll.offset(), Point::default());
        assert!(matches!(s.camera, Camera::Actual));
        assert!(s.canvas_controls.borrow()[CARD].focus.is_focused(w));
        assert_eq!(d.selected.as_ref().unwrap().as_str(), "resize-tail");
        assert_eq!(d.editor().undo_depth(), 0);
    });
}

// Let the production viewport observer and actual rendered layout expose a
// temporarily empty Flowchart while the desktop window is still active.
fn shrink_below_canvas_chrome(test: &mut VisualTestContext) {
    test.simulate_resize(size(px(352.), px(40.)));
    for _ in 0..3 {
        advance_layout(test);
    }
}

#[gpui::test]
fn focused_flowchart_card_survives_an_empty_aperture_until_real_resize(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let (studio, test) = mount(cx, locale);
        let (focus, wire, history, pose) = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let card = &controls[CARD];
            assert!(card.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            (
                card.focus.clone(),
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                s.camera_pose(),
            )
        });
        shrink_below_canvas_chrome(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(w.is_window_active() && focus.is_focused(w));
            assert_eq!(w.viewport_size(), size(px(352.), px(40.)));
            assert!(
                s.flow_bounds().is_none(),
                "{locale:?}: measured aperture is not empty"
            );
            assert_eq!(s.scroll.offset(), pose.offset, "no pan without an aperture");
            assert!(
                s.navigation.resize_focus.is_some(),
                "{locale:?}: an empty aperture must not consume the focused-card receipt"
            );
        });
        test.simulate_resize(size(px(352.), px(320.)));
        for _ in 0..4 {
            advance_layout(test);
        }
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let card = &s.canvas_controls.borrow()[CARD];
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert!(focus.is_focused(w) && card.focus == focus && s.camera == pose.camera);
            assert!(s.navigation.resize_focus.is_none());
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "resize-tail");
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn leaving_flowchart_during_an_empty_aperture_retires_its_resize_visit(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::Vi);
    let before = studio.read_with(test, |s, _| {
        let d = s.document.editable().unwrap();
        (d.portable_test_wire().unwrap(), d.editor().history_state())
    });
    shrink_below_canvas_chrome(test);
    studio.read_with(test, |s, _| {
        assert!(s.flow_bounds().is_none());
        assert!(
            s.navigation.resize_focus.is_some(),
            "requires a pending Flowchart visit"
        );
    });
    // An explicit physical view switch supersedes this candidate; reopening
    // Flowchart must not silently reawaken that old card reveal.
    test.simulate_keystrokes("alt-3");
    advance_layout(test);
    studio.read_with(test, |s, _| {
        assert!(s.document.editable().unwrap().view == View::Steps);
        assert!(s.navigation.resize_focus.is_none());
    });
    test.simulate_resize(size(px(352.), px(320.)));
    advance_layout(test);
    test.simulate_keystrokes("alt-1");
    for _ in 0..4 {
        advance_layout(test);
    }
    studio.read_with(test, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.view == View::Flowchart && matches!(s.camera, Camera::Actual));
        assert_eq!(s.scroll.offset(), Point::default());
        assert!(s.navigation.resize_focus.is_none());
        assert_eq!(d.selected.as_ref().unwrap().as_str(), "resize-tail");
        assert_eq!(
            (d.portable_test_wire().unwrap(), d.editor().history_state()),
            before
        );
        assert_eq!(d.editor().undo_depth(), 0);
    });
}
