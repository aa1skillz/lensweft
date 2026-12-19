use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value, json};

const SELECTED: &str = "return-overview-34";
const CARD: &str = "node-return-overview-34";

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
}

fn mount<'a>(
    app: &'a mut TestAppContext,
    locale: Locale,
    mode: &str,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    let mut wire: Value =
        serde_json::from_str(include_str!("../../samples/route-request.lwflow")).unwrap();
    let sample = wire["body"][0]["else"][0].clone();
    wire["body"][0]["else"] = Value::Array(
        (0..35)
            .map(|i| {
                let mut step = sample.clone();
                step["id"] = json!(format!("return-overview-{i:02}"));
                step
            })
            .collect(),
    );
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("SETUP: editable Flowchart");
    };
    test.simulate_resize(size(px(1640.), px(900.)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Fixture",
            w,
            c,
        );
        w.activate_window();
    });
    test.simulate_keystrokes(&format!("{mode} ctrl-0 end"));
    draw(test);
    (studio, test)
}

fn open_overview(test: &mut VisualTestContext) {
    let toggle = test.debug_bounds("flowchart-overview-toggle").unwrap();
    test.simulate_click(toggle.center(), Default::default());
    draw(test);
}

#[gpui::test]
fn overview_back_restores_exact_original_position_and_card_in_both_orientations(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, orientation) in [(Locale::En, "alt-1"), (Locale::Vi, "alt-2")] {
        let (studio, test) = mount(cx, locale, orientation);
        let (pose, wire, history, focus) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let card = &controls[CARD];
            assert!(card.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert_ne!(s.scroll.offset(), Point::default());
            assert!(matches!(s.camera, Camera::Actual));
            (
                s.camera_pose(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
                card.focus.clone(),
            )
        });
        open_overview(test);
        let map = test.debug_bounds("flowchart-overview-map").unwrap();
        let back = test.debug_bounds("flowchart-overview-back").unwrap();
        let reveal = test.debug_bounds("flowchart-overview-reveal").unwrap();
        assert!(back.right() < reveal.left() && back.bottom() < map.top());
        test.simulate_keystrokes("home");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let controls = s.canvas_controls.borrow();
            assert!(
                !s.flow_bounds()
                    .unwrap()
                    .contains(&controls[CARD].bounds.get().center())
            );
            assert_ne!(s.scroll.offset(), pose.offset);
            assert!(
                s.navigation
                    .overview
                    .current
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .focus
                    .is_focused(w)
            );
        });

        if locale == Locale::Vi {
            test.simulate_keystrokes("ctrl-enter");
        } else {
            test.simulate_click(back.center(), Default::default());
        }
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            assert!(s.camera_pose() == pose && focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&controls[CARD].bounds.get().center())
            );
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), SELECTED);
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn overview_back_refuses_a_retired_same_id_epoch_and_escape_keeps_pan(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, "alt-1");
    open_overview(test);
    assert!(test.debug_bounds("flowchart-overview-back").is_some());
    test.simulate_keystrokes("home");
    draw(test);
    let explored = studio.read_with(test, |s, _| s.camera_pose());

    // A legitimately different selection gets a new epoch. Even restoring
    // the same stable ID cannot reactivate the retired opening receipt.
    for node in ["return-overview-33", SELECTED] {
        studio.update_in(test, |s, _, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new(node).unwrap());
            c.notify();
        });
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-back").is_none());
    }
    test.simulate_keystrokes("ctrl-enter");
    draw(test);
    assert!(test.debug_bounds("flowchart-overview-map").is_some());
    test.simulate_keystrokes("escape");
    draw(test);
    assert!(test.debug_bounds("flowchart-overview-map").is_none());
    test.update(|w, c| {
        let s = studio.read(c);
        assert!(s.camera_pose() == explored);
        assert!(s.navigation.overview.toggle.get().unwrap().is_focused(w));
        assert_eq!(
            s.document
                .editable()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .as_str(),
            SELECTED
        );
    });

    // A fresh Overview from an already-offscreen card offers stock Reveal,
    // not Back to an origin that never exposed the selected step.
    open_overview(test);
    assert!(test.debug_bounds("flowchart-overview-reveal").is_some());
    assert!(test.debug_bounds("flowchart-overview-back").is_none());
}

#[gpui::test]
fn cancel_command_search_from_overview_keeps_the_exact_exploration_and_back_target(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, orientation) in [(Locale::En, "alt-1"), (Locale::Vi, "alt-2")] {
        let (studio, test) = mount(cx, locale, orientation);
        let (opening, focus, wire, history) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let paint = &s.canvas_controls.borrow()[CARD];
            assert!(paint.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&paint.bounds.get().center())
            );
            (
                s.camera_pose(),
                paint.focus.clone(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
            )
        });
        open_overview(test);
        assert!(test.debug_bounds("flowchart-overview-back").is_some());
        test.simulate_keystrokes("home");
        draw(test);
        let (visit, explored) = test.update(|w, c| {
            let s = studio.read(c);
            let visit = s.navigation.overview.current.borrow().clone().unwrap();
            assert!(visit.focus.is_focused(w));
            assert!(s.camera_pose() != opening);
            assert!(
                !s.flow_bounds()
                    .unwrap()
                    .contains(&s.canvas_controls.borrow()[CARD].bounds.get().center())
            );
            (visit, s.camera_pose())
        });

        test.simulate_keystrokes("ctrl-k");
        test.simulate_input(if locale == Locale::En {
            "Focus selected step"
        } else {
            "Đặt tiêu điểm vào bước đã chọn"
        });
        draw(test);
        assert!(test.debug_bounds("command-palette").is_some());
        assert!(test.debug_bounds("command-active").is_some());
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.palette.is_some() && w.is_window_active());
            assert!(!visit.focus.is_focused(w) && s.camera_pose() == explored);
        });
        test.simulate_keystrokes("escape");
        draw(test);
        assert!(test.debug_bounds("command-palette").is_none());
        assert!(
            test.debug_bounds("flowchart-overview-map").is_some(),
            "{locale:?}: A90_INTENDED_STOCK_RED: Cancel lost the exact Overview after command lookup"
        );
        test.update(|w, c| {
            let s = studio.read(c);
            let current = s.navigation.overview.current.borrow().clone().unwrap();
            assert!(Rc::ptr_eq(&visit, &current) && current.focus.is_focused(w));
            assert!(s.camera_pose() == explored);
        });
        assert!(test.debug_bounds("flowchart-overview-back").is_some());
        test.simulate_keystrokes("ctrl-enter");
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.camera_pose() == opening && focus.is_focused(w));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), SELECTED);
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn accepted_focus_selected_command_does_not_restore_the_overview_it_replaces(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, "alt-1");
    let (wire, history) = studio.read_with(test, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            draft.portable_test_wire().unwrap(),
            draft.editor().history_state(),
        )
    });
    open_overview(test);
    test.simulate_keystrokes("home");
    draw(test);
    test.simulate_keystrokes("ctrl-k");
    test.simulate_input("Focus selected step");
    draw(test);
    assert!(test.debug_bounds("command-active").is_some());
    test.simulate_keystrokes("enter");
    draw(test);
    assert!(test.debug_bounds("command-palette").is_none());
    assert!(test.debug_bounds("flowchart-overview-map").is_none());
    test.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let card = &s.canvas_controls.borrow()[CARD];
        assert!(card.focus.is_focused(w));
        assert!(
            s.flow_bounds()
                .unwrap()
                .contains(&card.bounds.get().center())
        );
        assert!(matches!(s.camera, Camera::Actual));
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), SELECTED);
        assert_eq!(draft.portable_test_wire().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
    });
}
