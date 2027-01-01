//! The Add popup: beside its place, in words of the user, by mouse and keys.
use super::*;
use gpui::{TestAppContext, VisualTestContext};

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

fn press(cx: &mut VisualTestContext, keys: &[&'static str]) {
    for key in keys {
        cx.simulate_keystrokes(key);
        settle(cx);
    }
}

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
        w.focus(&s.focus, c);
        c.notify();
    });
    settle(cx);
    (studio, cx)
}

/// Open the popup at one place, as a press on its ring does.
fn add_after(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &str) -> Target {
    let target = studio.update_in(cx, |s, w, c| {
        let draft = s.document.editable().unwrap();
        let (seq, index) = draft.root().locate(&Id::new(id).unwrap()).unwrap();
        let target = seq.target(index + 1);
        s.open_picker(target.clone(), w.focused(c), true, w, c);
        target
    });
    settle(cx);
    target
}

fn written(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<u8>, usize) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (draft.workflow_bytes(), draft.editor().undo_depth())
    })
}

fn focused(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Option<&'static str> {
    cx.update(|w, c| {
        let picker = studio.read(c).picker.as_ref().unwrap();
        picker
            .search_results(c)
            .into_iter()
            .find(|entry| picker.result_focus(entry).is_focused(w))
            .map(|entry| entry.id)
    })
}

#[test]
fn the_popup_leaves_the_outline_of_the_step_in_view() {
    let around = |x: f32, y: f32, w: f32, h: f32| {
        Bounds::new(point(px(x - w / 2.), px(y - h / 2.)), size(px(w), px(h)))
    };
    for (window, middles) in [
        (
            (1440., 900.),
            vec![(691., 353.), (691., 860.), (1180., 200.), (300., 80.)],
        ),
        ((1024., 768.), vec![(512., 300.), (900., 700.)]),
    ] {
        for (x, y) in middles {
            let outline = around(x, y, 180., 28.);
            let ring = around(x, y, 28., 28.);
            for ends_first in [false, true] {
                let spot = spot(
                    size(px(window.0), px(window.1)),
                    px(12.),
                    Some((outline, ring)),
                    ends_first,
                    WIDTH,
                );
                let mut popup = Bounds::new(spot.at, spot.room);
                match spot.corner {
                    Anchor::TopRight => popup.origin.x -= spot.room.width,
                    Anchor::BottomLeft => popup.origin.y -= spot.room.height,
                    _ => {}
                }
                assert!(!popup.intersects(&outline), "{popup:?} {outline:?}");
                assert!(popup.left() >= px(12.) && popup.top() >= px(12.));
                assert!(popup.right() <= px(window.0 - 12.));
                assert!(popup.bottom() <= px(window.1 - 12.));
                assert!(spot.room.width >= px(WIDTH) && spot.room.height >= px(300.));
            }
        }
    }
    // The least window has no room for that. The ring itself stays in view.
    let (outline, ring) = (around(342., 216., 180., 28.), around(342., 216., 28., 28.));
    let least = spot(
        size(px(640.), px(430.)),
        px(12.),
        Some((outline, ring)),
        false,
        WIDTH,
    );
    assert_eq!(least.corner, Anchor::TopLeft);
    assert!(least.at.x >= ring.right() && least.room.width >= px(NARROW));
    // The form that follows is wider and higher, and leaves the ring in view too.
    let form = spot(
        size(px(640.), px(430.)),
        px(12.),
        Some((outline, ring)),
        false,
        FORM,
    );
    assert_eq!(form.corner, Anchor::TopLeft);
    assert!(form.at.x >= ring.right() && form.at.x + form.room.width <= px(628.));
    assert_eq!(form.room.height, px(406.));
    let wide = around(691., 300., 180., 28.);
    let beside = spot(
        size(px(1440.), px(900.)),
        px(12.),
        Some((wide, around(691., 300., 28., 28.))),
        true,
        FORM,
    );
    assert!(beside.at.y >= wide.bottom() && beside.room.width == px(FORM));
    assert_eq!(beside.room.height, px(876.), "no field of a form is cut");
}

#[test]
fn a_result_knows_its_slot_among_the_family_names() {
    let results = library::listed(Filter::default().results(""), false, true, "", Locale::En);
    let first_file = results
        .iter()
        .position(|entry| entry.group == crate::catalog::Group::File)
        .unwrap();
    assert_eq!(result_slot(&results, 0), 1);
    assert_eq!(result_slot(&results, first_file - 1), first_file);
    assert_eq!(result_slot(&results, first_file), first_file + 2);
}

#[test]
fn words_in_a_name_come_before_words_in_a_family() {
    let ids = |query: &str, locale: Locale| -> Vec<_> {
        library::listed(
            Filter {
                locale,
                group: None,
            }
            .results(query),
            false,
            true,
            query,
            locale,
        )
        .iter()
        .map(|entry| entry.id)
        .collect()
    };
    // "Text & date/time" is the family of every text action.
    let dates = ids("date", Locale::En);
    assert!(dates[0].starts_with("date."), "{dates:?}");
    assert!(dates.contains(&"text.trim"));
    let text = ids("trim", Locale::En);
    assert_eq!(text[0], "text.trim");
}

#[gpui::test]
fn the_popup_says_where_and_keeps_the_place_in_view(app: &mut TestAppContext) {
    for viewport in [(1440., 900.), (1024., 768.)] {
        let (studio, cx) = mount(app, viewport);
        let before = written(&studio, cx);
        let target = add_after(&studio, cx, "intake");
        let popup = cx.debug_bounds("insert-picker").unwrap();
        let (ring, goes) = studio.read_with(cx, |s, _| {
            let controls = s.canvas_controls.borrow();
            (controls[&target.key()].bounds.get(), s.library_goes.clone())
        });
        assert!(!popup.intersects(&ring), "{popup:?} {ring:?}");
        assert_eq!(goes, Some(target.key()));
        cx.update(|w, _| {
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let names: Vec<_> = tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter_map(|node| node["aria"]["label"].as_str())
                .collect();
            // The popup has no tools of ours and no Cancel.
            for gone in ["EN → VI", "Switch action language", "Cancel"] {
                assert!(!names.contains(&gone), "{gone}");
            }
        });
        studio.read_with(cx, |s, _| {
            let place = |locale| s.picker_place(&target, locale);
            assert_eq!(place(Locale::En), "After step 1, Log intake");
            assert_eq!(place(Locale::Vi), "Sau bước 1, Ghi nhật ký tiếp nhận");
        });
        // A press outside closes it. The outline goes and nothing changed.
        cx.simulate_click(point(px(300.), px(viewport.1 - 60.)), Default::default());
        settle(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form() && s.library_goes.is_none());
        });
        assert_eq!(written(&studio, cx), before);
    }
}

#[gpui::test]
fn the_first_place_of_a_branch_is_named_too(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let first = draft.root().target(0);
        assert_eq!(
            s.picker_place(&first, Locale::En),
            "Before step 1, Log intake"
        );
        let (seq, _) = draft.root().locate(&Id::new("accepted").unwrap()).unwrap();
        let mut empty = seq.target(0);
        assert!(
            s.picker_place(&empty, Locale::En)
                .starts_with("Before step 3, ")
        );
        empty.slot.right = None;
        assert_eq!(s.picker_place(&empty, Locale::En), "First step, Yes branch");
    });
}

#[gpui::test]
fn arrows_walk_the_list_and_enter_takes_the_marked_action(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 430.));
    let before = written(&studio, cx);
    add_after(&studio, cx, "intake");
    let order = studio.read_with(cx, |s, c| {
        let results = s.picker.as_ref().unwrap().search_results(c);
        results.iter().map(|entry| entry.id).collect::<Vec<_>>()
    });
    for id in &order {
        press(cx, &["down"]);
        assert_eq!(focused(&studio, cx), Some(*id));
        // The row is in view, whatever the height of the popup.
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.picker.as_ref().unwrap();
            let results = p.search_results(c);
            let index = results.iter().position(|e| e.id == *id).unwrap();
            let mut row = p
                .results_scroll
                .bounds_for_item(result_slot(&results, index))
                .unwrap();
            row.origin += p.results_scroll.offset();
            let list = p.results_scroll.bounds();
            assert!(row.top() >= list.top() - px(0.5), "{id} {row:?} {list:?}");
            assert!(
                row.bottom() <= list.bottom() + px(0.5),
                "{id} {row:?} {list:?}"
            );
            assert!(list.bottom() <= w.viewport_size().height);
        });
    }
    // Search recovery is only offered when there are no results.
    for _ in 0..2 {
        press(cx, &["down"]);
        assert_eq!(focused(&studio, cx), order.last().copied());
        cx.update(|w, c| {
            let picker = studio.read(c).picker.as_ref().unwrap();
            assert!(!picker.show_every.is_rendered(w));
        });
    }
    for _ in 0..order.len() {
        press(cx, &["up"]);
    }
    cx.update(|w, c| {
        let picker = studio.read(c).picker.as_ref().unwrap();
        assert!(picker.phase.focus_handle(c).is_focused(w));
    });
    cx.simulate_input("date");
    settle(cx);
    let marked = studio.read_with(cx, |s, c| {
        s.picker.as_ref().unwrap().available(c).unwrap().id
    });
    press(cx, &["enter"]);
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("the form of the marked action");
        };
        assert_eq!(form.entry.id, marked);
    });
    press(cx, &["escape"]);
    assert_eq!(written(&studio, cx), before);
}

#[gpui::test]
fn what_the_popup_offers_instead_takes_the_keyboard(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 430.));
    let before = written(&studio, cx);
    add_after(&studio, cx, "intake");
    cx.simulate_input("browser.navigate");
    settle(cx);
    let offered = |cx: &mut VisualTestContext| {
        cx.update(|w, c| {
            let picker = studio.read(c).picker.as_ref().unwrap();
            assert!(picker.search_results(c).is_empty());
            picker.show_every.is_focused(w)
        })
    };
    assert!(!offered(cx));
    press(cx, &["down"]);
    assert!(offered(cx));
    press(cx, &["up"]);
    assert!(!offered(cx));
    // Enter in the field has nothing to take.
    press(cx, &["enter"]);
    assert!(!offered(cx));
    press(cx, &["down", "enter"]);
    cx.update(|w, c| {
        let picker = studio.read(c).picker.as_ref().unwrap();
        assert!(picker.show_all && picker.phase.focus_handle(c).is_focused(w));
        assert_eq!(picker.search_results(c)[0].id, "browser.navigate");
        assert_eq!(picker.value(c), "browser.navigate");
    });
    assert_eq!(written(&studio, cx), before);
}

#[gpui::test]
fn the_form_stands_beside_the_same_place(app: &mut TestAppContext) {
    for viewport in [(1440., 900.), (640., 430.)] {
        let (studio, cx) = mount(app, viewport);
        let target = add_after(&studio, cx, "intake");
        cx.simulate_input("trim");
        press(cx, &["enter"]);
        let form = cx.debug_bounds("insert-picker").unwrap();
        let ring = studio.read_with(cx, |s, _| {
            assert!(!s.picker.as_ref().unwrap().searching());
            s.canvas_controls.borrow()[&target.key()].bounds.get()
        });
        // In a small window the form has the room of all of it.
        assert!(
            viewport.0 < 1000. || !form.intersects(&ring),
            "{form:?} {ring:?}"
        );
        assert!(form.left() >= px(8.) && form.right() <= px(viewport.0 - 8.));
        assert!(form.top() >= px(0.) && form.bottom() <= px(viewport.1));
    }
}
