//! The Actions panel at the pointer and at the keyboard: where an action
//! would go is shown before it is added, and looking changes nothing.
use super::*;
use gpui::{TestAppContext, VisualTestContext};

type Written = (Vec<u8>, usize);

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    }
    cx.run_until_parked();
}

/// The bundled sample with Actions open. No step is chosen.
fn mount(
    app: &mut TestAppContext,
    (width, height): (f32, f32),
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(width), px(height)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        w.activate_window();
        s.document.editable_mut().unwrap().selected = None;
        if !s.show_panel(Panel::Actions, w) {
            s.toggle_panel(Panel::Actions, w, c);
        }
        c.notify();
    });
    settle(cx);
    (studio, cx)
}

fn select(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &str) {
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new(id).unwrap());
        c.notify();
    });
    settle(cx);
}

fn written(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Written {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (draft.workflow_bytes(), draft.editor().undo_depth())
    })
}

fn center(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    cx.debug_bounds(selector).expect(selector).center()
}

fn hover(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Default::default());
    settle(cx);
}

/// The names of the buttons that would add this action.
fn names(cx: &mut VisualTestContext, title: &str) -> Vec<String> {
    cx.update(|w, _| {
        let tree: serde_json::Value =
            serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .filter(|node| node["aria"]["role"] == "Button")
            .filter_map(|node| node["aria"]["label"].as_str())
            .filter(|label| label.starts_with(title))
            .map(str::to_owned)
            .collect()
    })
}

const TRIM: (&str, u32) = ("text.trim", 1);

#[gpui::test]
fn the_plus_shows_the_place_and_adds_only_when_pressed(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    select(&studio, cx, "intake");
    let before = written(&studio, cx);
    let after = studio.read_with(cx, |s, _| {
        s.document
            .editable()
            .unwrap()
            .target_after_selection()
            .key()
    });
    let goes = |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| s.library_goes.clone());
    assert_eq!(goes(cx), None, "nothing is aimed at rest");
    // What the canvas drew at each place: a small ring, or a plus.
    let pluses = |cx: &mut VisualTestContext| {
        flowchart_paint::take_gaps();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
        let drawn = flowchart_paint::take_gaps();
        drawn.into_iter().filter(|side| *side == Some(24.)).count()
    };
    let rest = pluses(cx);

    let plus = center(cx, "library-add-text.trim");
    hover(cx, plus);
    assert_eq!(goes(cx), Some(after.clone()));
    assert_eq!(pluses(cx), rest + 1, "the canvas shows one place more");
    // On the row beside the plus the name can be read in peace.
    let name = center(cx, "library-text.trim");
    hover(cx, name);
    assert_eq!(goes(cx), None);
    assert_eq!(written(&studio, cx), before, "a look is no change");

    hover(cx, plus);
    cx.simulate_click(plus, Default::default());
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.picker.as_ref().unwrap().target.key(), after);
        assert_eq!(s.library_goes, None, "the dashed card shows it now");
        assert!(s.ghost_place().is_some());
    });
    assert_eq!(written(&studio, cx), before, "the form is not applied yet");
}

#[gpui::test]
fn one_press_chooses_a_row_and_two_add_it(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let before = written(&studio, cx);
    let at = center(cx, "library-text.trim");
    cx.simulate_click(at, Default::default());
    settle(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.no_open_form());
        assert_eq!(s.library_selected, Some(TRIM));
        assert!(s.library_rows[&TRIM].is_focused(w));
    });
    assert_eq!(center(cx, "library-text.trim"), at, "the row stays put");
    double_click(cx, at);
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
    assert_eq!(written(&studio, cx), before);
}

#[gpui::test]
fn the_keyboard_sees_the_place_and_the_name_says_it(app: &mut TestAppContext) {
    for viewport in [(1440., 900.), (640., 430.)] {
        let (studio, cx) = mount(app, viewport);
        let before = written(&studio, cx);
        assert_eq!(names(cx, "Trim text"), ["Trim text. Add at the end"]);
        select(&studio, cx, "intake");
        assert_eq!(names(cx, "Trim text"), ["Trim text. Add after step 1"]);

        cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
        cx.simulate_keystrokes("down");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let key = s
                .document
                .editable()
                .unwrap()
                .target_after_selection()
                .key();
            assert!(
                s.library_held
                    .is_some_and(|id| s.library_rows[&id].is_focused(w))
            );
            assert_eq!(s.library_goes, Some(key));
        });
        cx.simulate_keystrokes("ctrl-up");
        settle(cx);
        studio.read_with(cx, |s, _| assert_eq!(s.library_goes, None));
        assert_eq!(written(&studio, cx), before);
    }
}

#[gpui::test]
fn the_list_starts_with_what_runs_and_wears_no_badge(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.read_with(cx, |s, c| {
        assert!(!s.library_show_all);
        assert!(
            s.library_results(c)
                .iter()
                .all(|entry| entry.can_insert() && RunSupport::of(entry).runs())
        );
    });
    assert!(cx.debug_bounds("library-catalog-inventory").is_none());
    let row = cx.debug_bounds("library-text.trim").unwrap();
    assert_eq!(row.size.height, px(36.));
}

#[gpui::test]
fn tab_goes_from_search_over_the_filter_into_the_list(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
    cx.simulate_keystrokes("tab");
    cx.update(|w, c| assert!(studio.read(c).library_families.filter.is_focused(w)));
    cx.simulate_keystrokes("tab");
    settle(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let (slot, first) = s.library_stops(c).next().unwrap();
        assert!(slot == 1 && first.is_focused(w));
        assert!(s.library_goes.is_some(), "the canvas shows the place");
    });
}

#[gpui::test]
fn a_search_offers_the_matches_that_cannot_run_yet(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let before = written(&studio, cx);
    cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
    // Nothing that runs fits these words. Two other actions do.
    cx.simulate_input("write csv");
    settle(cx);
    assert!(cx.debug_bounds("library-csv.read").is_none());
    assert!(cx.debug_bounds("library-csv.write").is_none());
    let more = center(cx, "library-show-view-only");
    cx.simulate_click(more, Default::default());
    settle(cx);
    assert!(cx.debug_bounds("library-csv.write").is_some());
    assert!(cx.debug_bounds("library-show-view-only").is_none());
    // Among other matches the offer stands at the end of the list.
    studio.update(cx, |s, _| s.library_show_all = false);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("csv");
    settle(cx);
    let (listed, all) = studio.read_with(cx, |s, c| {
        (
            s.library_results(c).len(),
            s.library_catalog_results(c).len(),
        )
    });
    assert!(0 < listed && listed < all);
    let more = cx.debug_bounds("library-show-view-only").unwrap();
    let last = cx.debug_bounds("library-csv.read").unwrap();
    assert!(more.top() >= last.bottom() && more.right() <= last.right());
    // Nothing is hidden for these words, so nothing is offered.
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("trim text");
    settle(cx);
    assert!(cx.debug_bounds("library-text.trim").is_some());
    assert!(cx.debug_bounds("library-show-view-only").is_none());
    assert_eq!(written(&studio, cx), before);
}

#[gpui::test]
fn the_place_is_forgotten_with_the_plus_that_showed_it(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let goes = |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| s.library_goes.is_some());
    let aim = |cx: &mut VisualTestContext| {
        hover(cx, point(px(700.), px(80.)));
        assert!(!goes(cx));
        let plus = center(cx, "library-add-text.trim");
        hover(cx, plus);
        assert!(goes(cx));
        plus
    };
    // A key belongs to where the keyboard is, not to the pointer.
    aim(cx);
    cx.simulate_keystrokes("shift");
    cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
    cx.simulate_keystrokes("home");
    settle(cx);
    assert!(!goes(cx));
    // Another screen comes in front, and nothing tells the plus.
    aim(cx);
    cx.simulate_keystrokes("ctrl-alt-f5");
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.test_panel.is_some());
        assert!(s.library_aim.is_none() && s.library_goes.is_none());
    });
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.test_panel.is_none()));
    hover(cx, point(px(700.), px(80.)));
    assert!(!goes(cx));
    // The list moves away under the pointer.
    let plus = aim(cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: plus,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-400.))),
        ..Default::default()
    });
    settle(cx);
    hover(cx, point(px(700.), px(80.)));
    assert!(!goes(cx));
    studio.update(cx, |s, _| {
        s.library_scroll.set_offset(Default::default());
    });
    settle(cx);
    // The row goes, by a search and with the whole panel.
    aim(cx);
    cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
    cx.simulate_input("read csv");
    settle(cx);
    assert!(!goes(cx));
    cx.simulate_keystrokes("ctrl-a backspace");
    settle(cx);
    aim(cx);
    studio.update_in(cx, |s, w, c| s.toggle_panel(Panel::Actions, w, c));
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.library_aim.is_none()
        && s.library_goes.is_none()));
}

#[gpui::test]
fn a_shaky_press_on_the_plus_still_adds(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let plus = center(cx, "library-add-text.trim");
    hover(cx, plus);
    let moved = plus + point(px(4.), px(3.));
    cx.simulate_mouse_down(plus, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
    cx.update(|_, c| assert!(!c.has_active_drag()));
    cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
}

#[gpui::test]
fn a_press_on_the_pinned_family_name_reaches_no_row(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update(cx, |s, c| {
        s.library_scroll.set_offset(point(px(0.), px(-60.)));
        c.notify();
    });
    settle(cx);
    let name = center(cx, "library-pinned-family-Excel");
    let under = cx.debug_bounds("library-excel.read_file").unwrap();
    assert!(under.contains(&name), "a row lies below the name");
    double_click(cx, name);
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.no_open_form() && s.library_selected.is_none());
    });
}

#[gpui::test]
fn a_match_in_another_family_that_cannot_run_is_found_in_two_steps(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update(cx, |s, c| {
        s.library_families.only = Some(crate::catalog::Group::Data);
        c.notify();
    });
    cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
    cx.simulate_input("browser.navigate");
    settle(cx);
    for step in ["library-all-families", "library-show-view-only"] {
        let at = center(cx, step);
        cx.simulate_click(at, Default::default());
        settle(cx);
    }
    studio.read_with(cx, |s, c| {
        let found = s.library_results(c);
        assert!(matches!(found.as_slice(), [entry] if entry.id == "browser.navigate"));
    });
}

/// Delete and the key that adds a step belong to the canvas.
#[gpui::test]
fn no_key_of_the_canvas_works_on_the_filter(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let step = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        draft.document().body()[0].id().as_str().to_owned()
    });
    select(&studio, cx, &step);
    let before = written(&studio, cx);
    let quiet = |cx: &mut VisualTestContext, place: &str| {
        for key in ["delete", "a", "backspace"] {
            cx.simulate_keystrokes(key);
            settle(cx);
            assert_eq!(written(&studio, cx), before, "{key} on {place}");
            studio.read_with(cx, |s, _| assert!(s.no_open_form(), "{key} on {place}"));
        }
    };
    cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
    settle(cx);
    cx.simulate_keystrokes("tab");
    settle(cx);
    let filter = studio.read_with(cx, |s, _| s.library_families.filter.clone());
    cx.update(|w, _| assert!(filter.is_focused(w)));
    quiet(cx, "the button");
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.library_families.menu_open));
    quiet(cx, "the menu");
    cx.simulate_keystrokes("escape");
    settle(cx);
}

/// Rows that cannot be added take no focus. The keyboard still gets there.
#[gpui::test]
fn a_page_of_the_list_reaches_what_cannot_be_added(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 430.));
    studio.update(cx, |s, c| {
        s.library_show_all = true;
        c.notify();
    });
    settle(cx);
    cx.update(|w, c| w.focus(&studio.read(c).library_search.focus_handle(c), c));
    cx.simulate_keystrokes("tab tab");
    settle(cx);
    let place = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let scroll = &s.library_scroll;
            (scroll.offset().y, -scroll.max_offset().y)
        })
    };
    let mut last = place(cx).0;
    loop {
        cx.simulate_keystrokes("pagedown");
        settle(cx);
        let (now, end) = place(cx);
        if now == end {
            break;
        }
        assert!(now < last, "each page goes on");
        last = now;
    }
    cx.simulate_keystrokes("pageup");
    settle(cx);
    assert!(place(cx).0 > place(cx).1);
}
