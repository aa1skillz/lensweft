use super::*;
use gpui::{TestAppContext, VisualTestContext};

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1600.), px(1000.)));
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    cx.update(|w, _| assert!(w.is_window_active()));
    (studio, cx)
}

fn reveal_row(studio: &Entity<Studio>, cx: &mut VisualTestContext, action: &'static str) -> usize {
    let row = studio.read_with(cx, |s, app| {
        let handle = &s.library_rows[&(action, 1)];
        s.library_stops(app)
            .find_map(|(slot, candidate)| std::ptr::eq(handle, candidate).then_some(slot))
            .expect("current insertable action row")
    });
    studio.update(cx, |s, cx| {
        s.library_scroll.scroll_to_item(row);
        cx.notify();
    });
    cx.run_until_parked();
    row
}

fn visible_row_center(s: &Studio, row: usize) -> Point<Pixels> {
    // ScrollHandle stores the child layout bounds before applying its paint offset.
    s.library_scroll.bounds_for_item(row).unwrap().center() + s.library_scroll.offset()
}

fn drag(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    action: &'static str,
    key: &str,
) -> Point<Pixels> {
    let row = reveal_row(studio, cx, action);
    let (start, end) = studio.read_with(cx, |s, _| {
        let start = visible_row_center(s, row);
        let end = s.canvas_controls.borrow()[key].bounds.get().center();
        assert!(
            s.library_scroll.bounds().contains(&start),
            "{action} source {start:?} outside Library viewport {:?} with offset {:?}",
            s.library_scroll.bounds(),
            s.library_scroll.offset()
        );
        assert!(
            s.scroll.bounds().contains(&end),
            "{key} target {end:?} outside canvas viewport {:?}",
            s.scroll.bounds()
        );
        (start, end)
    });
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(
        start + point(px(12.), px(0.)),
        MouseButton::Left,
        Default::default(),
    );
    cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
    cx.update(|_, app| assert!(app.has_active_drag()));
    end
}

#[gpui::test]
fn library_drag_stages_exact_gap_then_inserts_once(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    // Include authoring-only actions in this mixed drag exercise.
    studio.update(cx, |s, c| {
        s.library_show_all = true;
        c.notify();
    });
    cx.run_until_parked();
    for (action, keys, view) in [
        ("system.log", "x enter", "alt-1"),
        // The result has a ready name, so one value is all that is missing.
        ("file.checksum", "x enter", "alt-2"),
        ("file.read_text", "x enter", "alt-3"),
        ("file.exists", "x enter", "alt-1"),
        ("csv.read", "", "alt-1"),
    ] {
        cx.simulate_keystrokes(view);
        if view != "alt-3" {
            cx.dispatch_action(ResetZoom);
            cx.dispatch_action(ZoomOut);
            cx.dispatch_action(ZoomOut);
            assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Manual(0.8))));
        }
        let key = "insert/intake_valid/else/~";
        let end = drag(&studio, cx, action, key);
        cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
        studio.read_with(cx, |s, _| {
            assert_eq!(s.picker.as_ref().unwrap().target.key(), key);
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
        if action == "csv.read" {
            use crate::studio::table_form::presses::SOME_FILE;
            cx.simulate_input(SOME_FILE);
            cx.run_until_parked();
            let add = cx.debug_bounds("table-form-apply").unwrap().center();
            cx.simulate_click(add, Default::default());
        } else {
            cx.simulate_keystrokes(keys);
        }
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form(), "{action}");
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 1, "{action}");
            let Node::If { else_body, .. } = &d.document().body()[1] else {
                panic!()
            };
            let Node::Action { action: added, .. } = &else_body[0] else {
                panic!()
            };
            assert_eq!(added.id(), action);
        });
        cx.simulate_keystrokes("ctrl-z");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 0);
            assert_eq!(d.document().body(), Draft::sample().document().body());
        });
    }
}

#[gpui::test]
fn library_drop_on_the_end_of_a_branch_stays_in_the_branch(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_keystrokes("alt-3");
    let bounds = |cx: &VisualTestContext, key: &str| {
        studio.read_with(cx, |s, _| s.canvas_controls.borrow()[key].bounds.get())
    };
    // Bring a step behind the condition, so that a place follows its branch.
    cx.simulate_click(bounds(cx, "node-intake").center(), Default::default());
    cx.simulate_keystrokes("alt-end");
    cx.run_until_parked();
    let (end, after) = ("insert/intake_valid/else/review", "insert/intake_valid");
    drag(&studio, cx, "csv.read", end);
    let (pill, place) = (bounds(cx, end), bounds(cx, after));
    assert!(pill.bottom() <= place.top(), "{pill:?} {place:?}");
    for (aim, key) in [
        (point(pill.center().x, pill.bottom() - px(1.)), end),
        (place.center(), after),
    ] {
        drag(&studio, cx, "csv.read", key);
        cx.simulate_mouse_move(aim, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(aim, MouseButton::Left, Default::default());
        studio.read_with(cx, |s, _| {
            assert_eq!(s.picker.as_ref().unwrap().target.key(), key);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn library_drag_cancels_without_configuration(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let row = reveal_row(&studio, cx, "csv.read");
    let start = studio.read_with(cx, |s, _| visible_row_center(s, row));
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(start + point(px(12.), px(0.)), None, Default::default());
    cx.update(|_, app| assert!(!app.has_active_drag()));
    cx.simulate_mouse_up(start, MouseButton::Left, Default::default());
    for cancel in [
        "escape",
        "button lost",
        "wrong release",
        "invalid gap",
        "deactivate",
    ] {
        let mut end = drag(&studio, cx, "csv.read", "insert/intake_valid/then/~");
        let mut button = MouseButton::Left;
        match cancel {
            "escape" => cx.simulate_keystrokes("escape"),
            "button lost" => cx.simulate_mouse_move(end, None, Default::default()),
            "wrong release" => button = MouseButton::Right,
            "invalid gap" => end = point(px(1.), px(1.)),
            _ => cx.deactivate_window(),
        }
        cx.simulate_mouse_up(end, button, Default::default());
        cx.update(|_, app| {
            let state = studio.read(app);
            assert!(
                !app.has_active_drag() && state.no_open_form() && state.landing.is_none(),
                "{cancel}"
            );
            assert!(!state.document.editable().unwrap().is_dirty());
        });
    }
}

#[gpui::test]
fn library_drag_from_filtered_drawer_uses_visible_zoomed_gap(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_resize(size(px(911.), px(720.)));
    cx.run_until_parked();
    cx.update(|w, c| {
        studio.update(c, |s, c| {
            s.change_zoom(Some(-0.25), w, c);
            s.toggle_panel(Panel::Actions, w, c);
        })
    });
    cx.simulate_keystrokes("c s v");
    let key = "insert/intake_valid/else/~";
    let end = drag(&studio, cx, "csv.read", key);
    cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert_eq!(picker.target.key(), key);
        assert!(picker.table_form.is_some(), "the form of Read CSV");
    });
    cx.simulate_keystrokes("escape");
    studio.read_with(cx, |s, c| {
        assert_eq!(s.library_search.value(c), "csv");
        assert!(!s.document.editable().unwrap().is_dirty());
    });
}

#[gpui::test]
fn control_leaf_library_drag_checks_the_drop_slot_and_inserts_stop_once(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let key = "insert/intake_valid/else/~";
    let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    for action in ["control.break", "control.continue"] {
        let end = drag(&studio, cx, action, key);
        cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.no_open_form());
            assert_eq!(draft.editor().undo_depth(), 0);
            assert_eq!(draft.workflow_bytes(), before);
        });
    }
    let end = drag(&studio, cx, "control.stop", key);
    cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(s.no_open_form());
        assert_eq!(draft.editor().undo_depth(), 1);
        let next = draft.target_after_selection();
        assert_eq!(next.slot.left, draft.selected);
        assert!(next.key().starts_with("insert/intake_valid/else/stop_"));
    });
}

#[gpui::test]
fn drag_preview_opens_a_card_between_steps_and_accepts_the_same_gap(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let key = "insert/intake";
    let distance = |cx: &VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let controls = s.canvas_controls.borrow();
            let a = controls["node-intake"].bounds.get().center();
            let b = controls["node-intake_valid"].bounds.get().center();
            (b.x - a.x).abs() + (b.y - a.y).abs()
        })
    };
    let before = distance(cx);
    let at = drag(&studio, cx, "system.log", key);
    cx.run_until_parked();
    cx.update(|w, c| w.draw(c).clear(c));
    let card = cx.debug_bounds("action-landing").expect("a reserved card");
    assert!(distance(cx) > before + px(20.));
    studio.read_with(cx, |s, _| {
        assert_eq!(s.landing.as_ref().unwrap().target.key(), key);
        assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
    });
    cx.simulate_mouse_move(at, MouseButton::Left, Default::default());
    for i in 1..=24 {
        let mouse = at + (card.center() - at) * (i as f32 / 24.);
        cx.simulate_mouse_move(mouse, MouseButton::Left, Default::default());
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.landing
                    .as_ref()
                    .expect("continuous drop area")
                    .target
                    .key(),
                key
            );
        });
    }
    cx.simulate_mouse_up(card.center(), MouseButton::Left, Default::default());
    studio.read_with(cx, |s, _| {
        assert!(s.landing.is_none());
        assert_eq!(s.picker.as_ref().unwrap().target.key(), key);
        assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
    });
    cx.simulate_keystrokes("x enter");
    studio.read_with(cx,|s,_|{
        let draft=s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(),1);
        assert!(matches!(&draft.document().body()[1],Node::Action {action,..} if action.id()=="system.log"));
    });
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.document().body(), Draft::sample().document().body());
    });
}
#[gpui::test]
fn drag_preview_retires_the_old_anchor_on_scroll(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let at = drag(&studio, cx, "system.log", "insert/intake");
    assert!(studio.read_with(cx, |s, _| s.landing.is_some()));
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-100.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(studio.read_with(cx, |s, _| s.landing.is_none()));
}
