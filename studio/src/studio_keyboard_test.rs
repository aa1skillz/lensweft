use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    rc::Rc,
};

use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Bounds, Entity, EntityInputHandler, Focusable,
    Keystroke, Window, WindowBounds, WindowOptions, point, px, size,
};

use super::{Studio, bind_keys};
use crate::model::{Draft, View, node_detail};

/// Actions and Data are two tabs, and F6 goes round the parts of the window.
#[gpui::test]
fn the_parts_of_the_window_are_reached_by_key(cx: &mut gpui::TestAppContext) {
    use super::{Locale, Msg, Panel, data_page};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("alt-1");
    for (width, height, locale) in [
        (1440., 900., Locale::En),
        (1366., 768., Locale::Vi),
        (1280., 720., Locale::En),
        (1920., 1080., Locale::Vi),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            w.focus(&s.actions_tab, c);
            c.notify();
        });
        cx.run_until_parked();
        let at = |cx: &mut gpui::VisualTestContext, name| cx.debug_bounds(name).expect(name);
        let [tabs, actions, data] =
            ["left-panel-tabs", "actions-tab", "data-tab"].map(|n| at(cx, n));
        let canvas = at(cx, "designer-scroll");
        let head = at(cx, "properties-head");
        // Left, middle and right. Before a run nothing stands below them.
        assert!(cx.debug_bounds("results-dock").is_none());
        assert!(tabs.contains(&actions.center()) && tabs.contains(&data.center()));
        assert!(actions.right() <= data.left() && data.right() <= canvas.left());
        assert_eq!(
            (actions.top(), actions.size.height),
            (data.top(), data.size.height)
        );
        // The canvas goes on under the open panel, and what it shows of the
        // flow stands beside that panel.
        let free = studio.update_in(cx, |s, w, c| {
            s.measure_shell(w, c.text_scale_factor()).layout.canvas
        });
        assert_eq!((canvas.right(), canvas.bottom()), (px(width), px(height)));
        assert!(px((free.x + free.w) as f32) <= head.left());
        cx.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            for name in [Msg::Actions, data_page::TITLE] {
                let name = locale.label(name);
                assert!(tree.contains(name), "missing {name}");
            }
        });

        // The arrows go from one tab to the other, and Enter opens it.
        cx.simulate_keystrokes("right enter");
        cx.run_until_parked();
        assert!(studio.read_with(cx, |s, _| s.data_open()));
        assert!(cx.debug_bounds("data-page").is_some());
        assert_eq!(at(cx, "left-panel-tabs"), tabs);
        assert_eq!(at(cx, "designer-scroll"), canvas);
        // The open one says so.
        cx.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
            let open: Vec<_> = { tree["nodes"].as_object().unwrap().values() }
                .map(|node| &node["aria"])
                .filter(|aria| aria["role"] == "Tab" && aria["selected"] == true)
                .map(|aria| aria["label"].as_str().unwrap())
                .collect();
            assert!(open.contains(&locale.label(data_page::TITLE)));
            assert!(!open.contains(&locale.label(Msg::Actions)));
        });

        let place = |s: &Studio, w: &Window, c: &App| {
            let inside = |panel| s.panel_focus[panel as usize].contains_focused(w, c);
            if inside(Panel::Actions) {
                "left"
            } else if inside(Panel::Properties) || s.step_form_has_keys(w, c) {
                "right"
            } else if s.sheet.panel.contains_focused(w, c) {
                "bottom"
            } else {
                "canvas"
            }
        };
        let mut walk = Vec::new();
        for keys in ["f6", "f6", "f6", "shift-f6", "shift-f6", "shift-f6"] {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            walk.push(studio.update_in(cx, |s, w, c| place(s, w, c)));
        }
        // Before a run there is nothing to reach in Results.
        assert_eq!(walk, ["canvas", "right", "left", "right", "canvas", "left"]);

        // Escape gives the keyboard to the workflow and leaves the panel.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        studio.update_in(cx, |s, w, c| {
            assert!(s.data_open());
            assert!(s.focus.is_focused(w));
            s.close_data();
            c.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("data-page").is_none());
    }
}

#[test]
fn keyboard_insertion_and_property_edits_share_cross_view_undo() {
    let outcome = Rc::new(Cell::new(None));
    let test_outcome = Rc::clone(&outcome);
    gpui_platform::headless()
        .with_assets(crate::style::Assets)
        .run(move |cx| {
            bind_keys(cx);
            crate::input::bind_keys(cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(1320.), px(820.)),
                    })),
                    ..Default::default()
                },
                |window, cx| cx.new(|cx| Studio::new(window, cx)),
            );
            cx.spawn(async move |cx: &mut AsyncApp| {
                let opened = opened.await;
                // Stop the event loop before reporting an assertion failure to the test runner.
                test_outcome.set(Some(catch_unwind(AssertUnwindSafe(|| {
                    let handle: AnyWindowHandle = opened.expect("open headless Studio").into();
                    let catalog = handle
                        .update(cx, |root, window, cx| {
                            let studio = root.downcast::<Studio>().expect("Studio root");
                            exercise_settings(&studio, window, cx);
                            exercise_focus_geometry(&studio, window, cx);
                            exercise_action_search(&studio, window, cx);
                            exercise_keyboard_sequence(&studio, window, cx);
                            exercise_literal_round_trip(&studio, window, cx);
                            exercise_library(&studio, window, cx);
                            begin_catalog_node(&studio, window, cx)
                        })
                        .expect("run keyboard sequence through the catalog card release");
                    // Match the real per-event effect boundary: MouseUp queues
                    // press retirement, so do not inject Home in that same update.
                    handle
                        .update(cx, move |root, window, cx| {
                            let studio = root.downcast::<Studio>().expect("Studio root");
                            finish_catalog_node(&studio, window, cx, catalog);
                            exercise_file_reads(&studio, window, cx);
                            exercise_condition(&studio, window, cx);
                        })
                        .expect("continue keyboard sequence after pointer effects");
                }))));
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    if let Err(panic) = outcome.take().expect("headless test completed") {
        resume_unwind(panic);
    }
}

#[gpui::test]
fn opened_status_uses_the_language_at_each_keyboard_open(cx: &mut gpui::TestAppContext) {
    use super::Locale;

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) =
        cx.add_window_view(|window, app| Studio::with_preferences(window, app, Err(())));
    cx.simulate_accessibility_activation();
    cx.simulate_resize(size(px(1320.), px(820.)));
    let dir = tempfile::tempdir().unwrap();
    let editable = dir.path().join("kiểm-tra.lwflow");
    let read_only = dir.path().join("chỉ-đọc.lwflow");
    let bytes = include_str!("../../crates/lensweft-editor/tests/fixtures/studio-v1.lwflow");
    let unsupported = bytes.replace(r#""schema_version": 1"#, r#""schema_version": 2"#);
    assert_ne!(unsupported, bytes);
    std::fs::write(&editable, bytes).unwrap();
    std::fs::write(&read_only, &unsupported).unwrap();

    let open = |cx: &mut gpui::VisualTestContext, path: &std::path::Path| {
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path.to_path_buf()]));
        cx.run_until_parked();
        studio.read_with(cx, |state, _| {
            assert!(!state.error && !state.file_busy);
            assert_eq!(
                state.document.path(),
                Some(path.canonicalize().unwrap().as_path())
            );
        });
    };

    let status = |cx: &mut gpui::VisualTestContext, expected: &str| {
        cx.run_until_parked();
        cx.update(|window, app| {
            assert_eq!(studio.read(app).status_text().as_ref(), expected);
            let tree: serde_json::Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Status"
                    && node["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label == expected)
            }));
        });
    };

    assert_eq!(studio.read_with(cx, |state, _| state.locale), Locale::En);
    open(cx, &editable);
    studio.read_with(cx, |state, _| {
        assert!(state.document.editable().is_some());
    });
    status(cx, "Opened kiểm-tra.lwflow");

    // Appearance changes presentation, not an already recorded file result.
    cx.update(|window, app| apply_other_language(&studio, window, app));
    studio.read_with(cx, |state, _| {
        assert_eq!(state.locale, Locale::Vi);
    });
    status(cx, "Opened kiểm-tra.lwflow");

    open(cx, &read_only);
    studio.read_with(cx, |state, _| {
        assert!(matches!(&state.document, super::Document::ReadOnly { .. }));
    });
    status(cx, "Đã mở chỉ-đọc.lwflow ở chế độ chỉ đọc");
    open(cx, &editable);
    studio.read_with(cx, |state, _| {
        assert!(state.document.editable().is_some());
    });
    status(cx, "Đã mở kiểm-tra.lwflow");
    assert_eq!(std::fs::read(&editable).unwrap(), bytes.as_bytes());
    assert_eq!(std::fs::read(&read_only).unwrap(), unsupported.as_bytes());
}

fn draft<'a>(studio: &Entity<Studio>, cx: &'a App) -> &'a Draft {
    studio
        .read(cx)
        .document
        .editable()
        .expect("editable sample")
}

fn choose_view_theme(studio: &Entity<Studio>, window: &mut Window, cx: &mut App, dark: bool) {
    let initial = studio.read(cx).dark;
    press(window, cx, &["end", "up", "enter"]);
    let controls = studio.read(cx).settings.as_ref().unwrap().controls.clone();
    window.focus(&controls[2 + usize::from(dark)], cx);
    press(window, cx, &["space"]);
    assert_eq!(studio.read(cx).dark, initial);
    window.focus(&controls[7], cx);
    press(window, cx, &["enter"]);
}

/// A few presses of one key lead to the control.
fn reach(wanted: &gpui::FocusHandle, by: &'static str, window: &mut Window, cx: &mut App) {
    let mut presses = 0;
    while !wanted.is_focused(window) {
        presses += 1;
        assert!(presses <= 8, "{:?}", window.viewport_size());
        press(window, cx, &[by]);
    }
}

fn exercise_focus_geometry(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    press(window, cx, &["alt-3"]);
    let trigger = studio.read(cx).file_trigger.clone();
    let initial = studio.read(cx).dark;
    window.focus(&trigger, cx);
    press(window, cx, &["enter", "down", "escape"]);
    assert!(trigger.is_focused(window));
    assert_eq!(studio.read(cx).dark, initial);
    assert!(studio.read(cx).menu.is_none());
    for dark in [true, false] {
        window.focus(&trigger, cx);
        press(window, cx, &["space"]);
        assert!(studio.read(cx).menu == Some(super::Menu::File));
        choose_view_theme(studio, window, cx, dark);
        assert_eq!(studio.read(cx).dark, dark);
        assert!(studio.read(cx).menu.is_none());
        assert!(trigger.is_focused(window));
        assert!(!draft(studio, cx).is_dirty());
        assert!(!draft(studio, cx).editor().can_undo());
        window.refresh();
        window.draw(cx).clear(cx);
        // The name, Save, the three views, then Search, in the order they read.
        let steps = studio.read(cx).steps_focus.clone();
        let original_size = window.viewport_size();
        for viewport in [
            size(px(911.), px(512.)),
            size(px(640.), px(430.)),
            original_size,
        ] {
            window.resize(viewport);
            window.bounds_changed(cx);
            assert_eq!(window.viewport_size(), viewport);
            // The buttons of the panels stand between them where there is room.
            let search = studio.read(cx).search_trigger.clone();
            reach(&steps, "tab", window, cx);
            reach(&search, "tab", window, cx);
            reach(&trigger, "shift-tab", window, cx);
            reach(&search, "tab", window, cx);
            press(
                window,
                cx,
                &["enter", "tab", "shift-tab", "x", "x", "enter"],
            );
            assert!(studio.read(cx).palette.is_some());
            assert!(studio.read(cx).no_open_form());
            press(window, cx, &["escape"]);
            assert!(studio.read(cx).search_trigger.is_focused(window));
            press(window, cx, &["space", "a", "d", "d", "enter"]);
            assert!(studio.read(cx).palette.is_none());
            assert!(studio.read(cx).picker.is_some());
            press(window, cx, &["escape"]);
            assert!(studio.read(cx).search_trigger.is_focused(window));
            reach(&trigger, "shift-tab", window, cx);
        }
        reach(&steps, "tab", window, cx);
        press(window, cx, &[if dark { "enter" } else { "space" }]);
        // The Steps view keeps the keyboard there.
        assert!(studio.read(cx).steps_focus.is_focused(window));
        let canvas = studio.read(cx).focus.clone();
        window.focus(&canvas, cx);
        let slot = studio.read(cx).canvas_controls.borrow()["insert/intake_valid/else/~"].clone();
        let before = slot.bounds.get();
        assert!(before.size.width > px(0.));
        window.focus(&slot.focus, cx);
        press(window, cx, &["shift-tab", "tab"]);
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(slot.focus.is_focused(window));
        assert_eq!(slot.bounds.get(), before);
        press(window, cx, &["ctrl-k"]);
        let command_focus = window.focused(cx).unwrap();
        studio.update(cx, |this, cx| this.open_settings(window, cx));
        assert!(studio.read(cx).settings.is_none() && command_focus.is_focused(window));
        assert!(!slot.focus.is_focused(window));
        for key in ["down", "up", "tab", "shift-tab"] {
            press(window, cx, &[key]);
            assert!(command_focus.is_focused(window));
        }
        press(window, cx, &["escape"]);
        assert!(slot.focus.is_focused(window));
        press(
            window,
            cx,
            &["ctrl-k", "i", "n", "s", "e", "r", "t", "enter"],
        );
        assert!(studio.read(cx).palette.is_none());
        let picker = studio.read(cx).picker.as_ref().unwrap();
        assert_eq!(picker.target.key(), "insert/intake_valid/else/~");
        assert_eq!(picker.value(cx), "");
        let search_focus = picker.phase.focus_handle(cx);
        assert!(search_focus.is_focused(window));
        studio.update(cx, |this, cx| this.open_settings(window, cx));
        assert!(studio.read(cx).settings.is_none() && search_focus.is_focused(window));
        press(window, cx, &["ctrl-k"]);
        assert!(studio.read(cx).palette.is_none());
        assert!(search_focus.is_focused(window));
        press(window, cx, &["escape"]);
        assert!(studio.read(cx).no_open_form());
        assert!(slot.focus.is_focused(window));
        assert_eq!(draft(studio, cx).document().revision(), 0);
    }
    window.focus(&studio.read(cx).focus.clone(), cx);
    press(window, cx, &["alt-1"]);
}

fn exercise_action_search(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let original = draft(studio, cx).document().clone();
    let selected = draft(studio, cx).selected.clone();
    let scroll = studio.read(cx).scroll.offset();
    let trigger = studio.read(cx).focus.clone();
    window.focus(&trigger, cx);
    press(window, cx, &["a", "l", "o", "g", "ctrl-a"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    let focus = picker.phase.focus_handle(cx);
    assert!(focus.is_focused(window));
    // The switch for the language is gone: the popup has the one of Studio.
    // Out of the field and back keeps the words and what is marked in them.
    press(window, cx, &["tab", "shift-tab"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    let super::Phase::Search(search) = &picker.phase else {
        panic!("Tab must preserve the search field")
    };
    assert_eq!(picker.filter.locale, studio.read(cx).locale);
    assert_eq!(search.value(cx), "log");
    assert_eq!(search.selection(cx), Some((0, 3)));
    assert!(focus.is_focused(window));
    assert_eq!(studio.read(cx).scroll.offset(), scroll);
    assert_eq!(draft(studio, cx).selected, selected);
    press(window, cx, &["x"]);
    assert_eq!(studio.read(cx).picker.as_ref().unwrap().value(cx), "x");
    press(window, cx, &["ctrl-z"]);
    let super::Phase::Search(search) = &studio.read(cx).picker.as_ref().unwrap().phase else {
        panic!("Undo must preserve the search field");
    };
    assert_eq!(search.value(cx), "log");
    assert_eq!(search.selection(cx), Some((0, 3)));
    assert!(focus.is_focused(window));
    press(window, cx, &["escape"]);
    assert!(trigger.is_focused(window));
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());
}

fn exercise_keyboard_sequence(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let initial = draft(studio, cx);
    let original = initial.document().clone();
    assert!(initial.view == View::Flowchart);

    press(
        window,
        cx,
        &[
            "a", "b", "r", "o", "w", "s", "e", "r", "/", "n", "a", "v", "i", "g", "a", "t", "i",
            "o", "n", "enter",
        ],
    );
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.value(cx), "browser/navigation");
    assert_eq!(picker.filter.results(&picker.value(cx)).len(), 4);
    assert!(picker.available(cx).is_none());
    press(window, cx, &["x", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(picker.filter.results(&picker.value(cx)).is_empty());
    press(window, cx, &["escape"]);
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());

    // Generic Wait now also offers the distinct typed System authoring action.
    // The shared element query finds an offline Browser form and a passive Desktop row.
    press(window, cx, &["a", "w", "a", "i", "t"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    let search = picker.phase.focus_handle(cx);
    assert!(picker.searching() && search.is_focused(window));
    let system = picker.available(cx).expect("authorable System Wait");
    assert_eq!((system.id, system.version), ("system.wait", 2));
    assert!(system.wait_v2_insert());
    press(
        window,
        cx,
        &[
            "ctrl-a", "w", "a", "i", "t", "space", "f", "o", "r", "space", "e", "l", "e", "m", "e",
            "n", "t", "enter",
        ],
    );
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(picker.searching() && search.is_focused(window));
    assert_eq!(picker.value(cx), "wait for element");
    assert!(picker.available(cx).is_none());
    // Neither can run yet, so the popup only offers to show them.
    assert!(picker.search_results(cx).is_empty());
    // The offer itself has its own test in a window that is active.
    studio.update(cx, |studio, cx| {
        studio.picker.as_mut().unwrap().show_all = true;
        cx.notify();
    });
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(search.is_focused(window));
    assert_eq!(
        picker
            .search_results(cx)
            .iter()
            .map(|entry| (entry.id, entry.version, entry.can_insert()))
            .collect::<Vec<_>>(),
        // What cannot be added is in no list.
        [("browser.wait", 1, true)]
    );
    let browser = picker.available(cx).expect("authorable Browser Wait");
    assert_eq!(browser.id, "browser.wait");
    assert_eq!(
        super::library::RunSupport::of(browser),
        super::library::RunSupport::EditOnly
    );
    press(
        window,
        cx,
        &[
            "ctrl-a", "d", "e", "s", "k", "t", "o", "p", ".", "w", "a", "i", "t", "enter",
        ],
    );
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(picker.searching() && search.is_focused(window));
    assert_eq!(picker.value(cx), "desktop.wait");
    assert!(picker.available(cx).is_none());
    press(window, cx, &["escape"]);
    assert!(studio.read(cx).no_open_form());
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());

    // The next popup follows the language of Studio.
    studio.update(cx, |studio, cx| {
        studio.locale = super::Locale::Vi;
        cx.notify();
    });
    let expected = draft(studio, cx).target_after_selection();
    press(
        window,
        cx,
        &[
            "ctrl-k", "c", "h", "e", "n", "space", "s", "a", "u", "enter",
        ],
    );
    assert_eq!(
        studio.read(cx).picker.as_ref().unwrap().target.slot,
        expected.slot
    );
    assert_eq!(
        studio.read(cx).picker.as_ref().unwrap().filter.locale,
        super::Locale::Vi
    );
    press(window, cx, &["g", "h", "i"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.value(cx), "ghi");
    assert_eq!(picker.search_results(cx)[0].id, "system.log");
    press(window, cx, &["enter"]);
    let super::Phase::Configure(entry, _) = studio.read(cx).picker.as_ref().unwrap().phase else {
        panic!("expected message form")
    };
    assert_eq!((entry.id, entry.version), ("system.log", 1));
    assert!(
        entry
            .fields()
            .map(|f| (&f.role, f.key))
            .eq([(&lensweft_catalog::Role::Input, "message")])
    );
    press(window, cx, &["x", "enter"]);
    let after_insert = draft(studio, cx);
    let committed = after_insert.document().clone();
    let inserted = after_insert
        .selected
        .clone()
        .expect("inserted node selected");
    assert_eq!(committed.revision(), original.revision() + 1);
    assert_eq!(node_detail(after_insert.selected_node().unwrap()), "x");
    assert!(after_insert.editor().can_undo());

    press(window, cx, &["alt-3", "a"]);
    let history = draft(studio, cx).editor().history_state();
    let search_owns_undo = Rc::new(Cell::new(false));
    {
        let handled = Rc::clone(&search_owns_undo);
        let _observe = cx.observe_keystrokes(move |event, _, _| {
            let kit_undo = event
                .action
                .as_deref()
                .is_some_and(|action| action.as_any().is::<gpui_component::input::Undo>());
            handled.set(kit_undo);
        });
        press(window, cx, &["ctrl-z"]);
    }
    assert!(search_owns_undo.get());
    let picker = studio.read(cx).picker.as_ref().expect("active search");
    assert!(picker.searching() && picker.phase.focus_handle(cx).is_focused(window));
    assert_eq!(picker.value(cx), "");
    assert_eq!(draft(studio, cx).document(), &committed);
    assert_eq!(draft(studio, cx).editor().history_state(), history);

    press(window, cx, &["l", "o", "g", "enter", "y"]);
    assert!(draft(studio, cx).view == View::Steps);
    let picker = studio.read(cx).picker.as_ref().expect("pending insertion");
    assert_eq!(picker.value(cx), "y");
    // The picker owns text input. Canvas-only keys may be unhandled here.
    window.refresh();
    window.draw(cx).clear(cx);
    for key in ["alt-up", "alt-down", "shift-f10", "delete"] {
        window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        assert_eq!(studio.read(cx).picker.as_ref().unwrap().value(cx), "y");
        assert_eq!(draft(studio, cx).document(), &committed);
    }
    press(window, cx, &["ctrl-z"]);
    assert!(studio.read(cx).menu.is_none());
    assert!(studio.read(cx).picker.is_some());
    assert_eq!(draft(studio, cx).document(), &committed);

    press(window, cx, &["escape"]);
    assert!(studio.read(cx).no_open_form());
    let after_cancel = draft(studio, cx);
    assert!(after_cancel.view == View::Steps);
    assert_eq!(after_cancel.document(), &committed);
    assert_eq!(after_cancel.selected.as_ref(), Some(&inserted));
    assert!(after_cancel.editor().can_undo());
    assert!(after_cancel.is_dirty());

    press(
        window,
        cx,
        &[
            "ctrl-k", "h", "o", "a", "n", "space", "t", "a", "c", "enter",
        ],
    );
    assert!(studio.read(cx).palette.is_none());
    let after_undo = draft(studio, cx);
    assert_eq!(after_undo.document().body(), original.body());
    assert_eq!(after_undo.document().revision(), committed.revision() + 1);
    assert!(after_undo.selected.is_none());
    assert!(!after_undo.editor().can_undo());
    assert!(!after_undo.is_dirty());
    assert!(studio.update(cx, |this, cx| this.should_close(window, cx)));
    press(window, cx, &["alt-1"]);
    let flowchart = draft(studio, cx);
    assert!(flowchart.view == View::Flowchart);
    assert_eq!(flowchart.document().body(), original.body());
    assert_eq!(flowchart.document().revision(), committed.revision() + 1);

    press(
        window,
        cx,
        &[
            "alt-3", "a", "l", "o", "g", "enter", "z", "tab", "tab", "enter",
        ],
    );
    assert_eq!(node_detail(draft(studio, cx).selected_node().unwrap()), "z");
    press(window, cx, &["alt-1", "ctrl-z"]);
    let restored = draft(studio, cx);
    assert!(restored.view == View::Flowchart);
    assert_eq!(restored.document().body(), original.body());
    assert_eq!(restored.document().revision(), original.revision() + 4);
    assert!(!restored.editor().can_undo());

    let restored_document = restored.document().clone();
    // Up wraps to Horizontal, Down returns to Insert, then Up twice selects Vertical.
    press(window, cx, &["ctrl-k", "up", "down", "up", "up", "enter"]);
    assert!(studio.read(cx).palette.is_none());
    assert!(studio.read(cx).no_open_form());
    assert_eq!(draft(studio, cx).document(), &restored_document);

    // Even when the original structure returns, the captured revision is stale.
    press(window, cx, &["ctrl-k"]);
    studio.update(cx, |this, _| {
        let draft = this.document.editable_mut().unwrap();
        draft
            .insert(&draft.target_after_selection(), &super::LOG, "temporary")
            .unwrap();
        draft.undo().unwrap();
    });
    let before = draft(studio, cx).document().clone();
    press(window, cx, &["enter"]);
    assert!(studio.read(cx).palette.is_none());
    assert!(studio.read(cx).no_open_form());
    assert!(studio.read(cx).error);
    assert_eq!(draft(studio, cx).document(), &before);
    assert!(!draft(studio, cx).editor().can_undo());
}

fn exercise_literal_round_trip(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested.lwflow");
    let bytes = include_bytes!("../../crates/lensweft-editor/tests/fixtures/studio-v1.lwflow");
    std::fs::write(&path, bytes).unwrap();
    let selected = lensweft_editor::Id::new("left").unwrap();
    studio.update(cx, |this, cx| {
        this.load_fixture(path.clone(), window, cx);
        this.document.editable_mut().unwrap().selected = Some(selected.clone());
    });
    let original = draft(studio, cx).document().clone();
    let literal = "  false\nCà phê ☕  ";
    assert_eq!(
        node_detail(draft(studio, cx).selected_node().unwrap()),
        literal
    );

    // The guide that repairs a step opens one field at a time.
    super::step_shown::one_field_at_a_time::turn_on();
    press(window, cx, &["alt-3"]);
    window.focus(&studio.read(cx).message_focus.clone(), cx);
    press(window, cx, &["enter"]);
    let edit = studio.read(cx).property.as_ref().unwrap();
    assert_eq!(edit.input.read(cx).value(), literal);
    press(window, cx, &["ctrl-a", "x", "ctrl-z", "ctrl-s", "escape"]);
    assert!(studio.read(cx).property.is_none());
    assert!(studio.read(cx).message_focus.is_focused(window));
    let after_cancel = draft(studio, cx);
    assert_eq!(after_cancel.selected.as_ref(), Some(&selected));
    assert_eq!(after_cancel.document(), &original);
    assert!(!after_cancel.is_dirty());
    assert!(!after_cancel.editor().can_undo());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    // An unchanged Apply and a rejected blank draft consume no revisions.
    press(window, cx, &["enter", "enter"]);
    assert!(studio.read(cx).property.is_none());
    press(window, cx, &["enter", "ctrl-a", "backspace", "enter"]);
    let edit = studio.read(cx).property.as_ref().unwrap();
    assert!(edit.error.is_some());
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).is_dirty());

    // Feed the same UTF-16 input handler as a paste/IME commit, then type a line break.
    let input = edit.input.clone();
    input.update(cx, |input, cx| {
        input.replace_and_mark_text_in_range(None, "Đã", None, window, cx)
    });
    studio.update(cx, |this, cx| {
        this.execute(super::palette::Command::Delete, window, cx);
        this.execute(super::palette::Command::Later, window, cx);
        this.open_node_menu(None, window, cx);
        assert!(this.menu.is_none());
        this.open_settings(window, cx);
        this.add_library_result(original.revision(), window, cx);
    });
    assert!(studio.read(cx).settings.is_none() && studio.read(cx).no_open_form());
    assert!(input.focus_handle(cx).is_focused(window));
    press(window, cx, &["ctrl-k", "enter", "escape"]);
    assert!(studio.read(cx).palette.is_none());
    assert_eq!(studio.read(cx).property.as_ref().unwrap().input, input);
    assert!(input.focus_handle(cx).is_focused(window));
    assert!(input.read(cx).is_composing());
    assert_eq!(input.read(cx).value(), "Đã");
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());
    let prefix = "  Đã nhận ☕\r\n\tCà phê  ";
    input.update(cx, |input, cx| {
        input.replace_text_in_range(None, prefix, window, cx)
    });
    let original_size = window.viewport_size();
    window.resize(size(px(911.), px(512.)));
    window.bounds_changed(cx);
    press(window, cx, &["ctrl-k"]);
    assert!(studio.read(cx).palette.is_none());
    assert!(input.focus_handle(cx).is_focused(window));
    assert_eq!(input.read(cx).value(), prefix);
    window.focus(&studio.read(cx).focus.clone(), cx);
    studio.update(cx, |s, cx| s.focus_workflow(window, cx));
    window.resize(original_size);
    window.bounds_changed(cx);
    assert!(input.focus_handle(cx).is_focused(window));
    assert_eq!(studio.read(cx).property.as_ref().unwrap().input, input);
    assert_eq!(input.read(cx).value(), prefix);
    assert_eq!(draft(studio, cx).selected.as_ref(), Some(&selected));
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());
    press(
        window,
        cx,
        &[
            "shift-enter",
            "a",
            "up",
            "down",
            "space",
            "space",
            "tab",
            "tab",
            "enter",
        ],
    );
    let expected = format!("{prefix}\na  ");
    assert!(studio.read(cx).property.is_none());
    let edited = draft(studio, cx);
    assert!(edited.is_dirty());
    assert_eq!(studio.read(cx).locale, super::Locale::Vi);
    assert_eq!(
        studio.read(cx).document_label(),
        "nested.lwflow, có thay đổi chưa lưu"
    );
    assert_eq!(edited.selected.as_ref(), Some(&selected));
    assert_eq!(node_detail(edited.selected_node().unwrap()), expected);
    let committed = edited.document().clone();
    assert_eq!(committed.revision(), original.revision() + 1);

    // Another tentative edit cannot consume the committed edit's Undo.
    press(window, cx, &["enter", "ctrl-a", "x", "ctrl-z", "escape"]);
    assert_eq!(draft(studio, cx).document(), &committed);
    assert!(draft(studio, cx).editor().can_undo());
    let dirty_bytes = draft(studio, cx).workflow_bytes();
    apply_other_language(studio, window, cx);
    assert_eq!(studio.read(cx).locale, super::Locale::En);
    assert_eq!(
        studio.read(cx).document_label(),
        "nested.lwflow, unsaved changes"
    );
    assert_eq!(draft(studio, cx).workflow_bytes(), dirty_bytes);
    assert!(draft(studio, cx).is_dirty() && draft(studio, cx).editor().can_undo());
    window.focus(&studio.read(cx).file_trigger.clone(), cx);
    press(window, cx, &["enter"]);
    choose_view_theme(studio, window, cx, true);
    assert!(studio.read(cx).dark);
    assert_eq!(draft(studio, cx).document(), &committed);
    assert_eq!(draft(studio, cx).selected.as_ref(), Some(&selected));
    assert!(draft(studio, cx).editor().can_undo());
    press(window, cx, &["ctrl-s"]);
    assert_eq!(studio.read(cx).document_label(), "nested.lwflow");
    assert!(!draft(studio, cx).is_dirty());
    press(window, cx, &["alt-2", "ctrl-z"]);
    let undone = draft(studio, cx);
    assert!(undone.view == View::Flowchart);
    assert_eq!(undone.selected.as_ref(), Some(&selected));
    assert_eq!(undone.document().body(), original.body());
    assert_eq!(undone.document().revision(), original.revision() + 2);
    assert!(!undone.editor().can_undo());
    assert!(undone.is_dirty());
    assert_eq!(
        studio.read(cx).document_label(),
        "nested.lwflow, unsaved changes"
    );

    // Reopen the saved revision, independent of the subsequent in-memory Undo.
    studio.update(cx, |this, cx| {
        this.load_fixture(path.clone(), window, cx);
        this.document.editable_mut().unwrap().selected = Some(selected.clone());
    });
    let reopened = draft(studio, cx);
    assert_eq!(reopened.document(), &committed);
    assert_eq!(node_detail(reopened.selected_node().unwrap()), expected);
    assert_eq!(
        reopened.node_title(reopened.selected_node().unwrap()),
        "Branch start"
    );
    assert!(!reopened.editor().can_undo());
    assert!(!reopened.is_dirty());
}

struct CatalogNodeGesture {
    dir: tempfile::TempDir,
    path: std::path::PathBuf,
    fixture: &'static str,
    pin: super::DraftPin,
    wire_before: Vec<u8>,
    history_before: lensweft_editor::HistoryStateId,
    card_focus: gpui::FocusHandle,
    pointer_active: bool,
}

fn begin_catalog_node(
    studio: &Entity<Studio>,
    window: &mut Window,
    cx: &mut App,
) -> CatalogNodeGesture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trim.lwflow");
    let fixture = r#"{
        "schema_version":1,"workflow_id":"intake_review","name":"Trim","revision":7,
        "variables":[{"id":"dest","name":"Result","type":"Text","scope":"local"},
                     {"id":"path_in","name":"Document","type":"FilePath","scope":"input"},
                     {"id":"encoding_in","name":"Charset","type":"Text","scope":"input"},
                     {"id":"out","name":"Result","type":"Text","scope":"output"},
                     {"id":"source_rows","name":"Data","type":"DataTable","scope":"input"},
                     {"id":"local_rows","name":"Data","type":"DataTable","scope":"local"},
                     {"id":"output_rows","name":"Data","type":"DataTable","scope":"output"}],
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[{"kind":"action","id":"intake","action":"text.trim","version":1,
          "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" sample "}}},
          "outputs":{"text":"dest"}}]
    }"#;
    std::fs::write(&path, fixture).unwrap();
    studio.update(cx, |this, cx| this.load_fixture(path.clone(), window, cx));
    window.refresh();
    window.draw(cx).clear(cx);
    let opened = draft(studio, cx);
    assert!(opened.view == View::Flowchart && opened.selected.is_none());
    assert_eq!(opened.document().revision(), 7);
    let wire_before = opened.workflow_bytes();
    let history_before = opened.editor().history_state();
    let state = studio.read(cx);
    let pin = super::DraftPin::current(state).unwrap();
    let control = state.canvas_controls.borrow()["node-intake"].clone();
    assert!(control.drawn && control.focus.is_rendered(window));
    assert!(control.bounds.get().size.width > px(0.));
    let position = control.bounds.get().center();
    assert!(state.scroll.bounds().contains(&position));
    let pointer_active = window.is_window_active();
    assert!(state.reorder.is_none());
    let button = gpui::MouseButton::Left;
    window.dispatch_event(
        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(
        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    if !pointer_active {
        assert!(draft(studio, cx).selected.is_none());
        assert!(
            studio.read(cx).reorder.is_some(),
            "visited the card's real press; MouseUp retirement is pending"
        );
    }
    CatalogNodeGesture {
        dir,
        path,
        fixture,
        pin,
        wire_before,
        history_before,
        card_focus: control.focus,
        pointer_active,
    }
}

fn finish_catalog_node(
    studio: &Entity<Studio>,
    window: &mut Window,
    cx: &mut App,
    gesture: CatalogNodeGesture,
) {
    let CatalogNodeGesture {
        dir: _fixture_owner,
        path,
        fixture,
        pin,
        wire_before,
        history_before,
        card_focus,
        pointer_active,
    } = gesture;
    let state = studio.read(cx);
    assert!(pin.matches(state) && state.document.editable().unwrap().view == View::Flowchart);
    assert!(
        state.reorder.is_none() && !cx.has_active_drag(),
        "the app must retire the exact prior pointer press before a keyboard event"
    );
    if !pointer_active {
        // Linux headless has no active foreground. Keep the real rejection,
        // then use the same Designer key, after the released press retires.
        assert!(draft(studio, cx).selected.is_none());
        assert!(!state.blocked(cx) && state.binding_lens.is_none());
        assert!(state.workbench.drawer.is_none());
        let root_focus = state.focus.clone();
        window.focus(&root_focus, cx);
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(root_focus.is_rendered(window) && root_focus.is_focused(window));
        assert!(card_focus.is_rendered(window));
        press(window, cx, &["home"]);
        assert!(card_focus.is_focused(window));
    }
    let flow = draft(studio, cx);
    let selected = flow
        .selected
        .clone()
        .expect("Flowchart must select the live Trim card before changing views");
    assert_eq!(selected.as_str(), "intake");
    assert_eq!(flow.workflow_bytes(), wire_before);
    assert_eq!(flow.editor().history_state(), history_before);

    press(window, cx, &["alt-3"]);
    let current = draft(studio, cx);
    assert!(current.view == View::Steps);
    let node = current
        .selected_node()
        .expect("selection survives switching to Steps");
    assert_eq!(current.selected.as_ref(), Some(&selected));
    assert_eq!(current.workflow_bytes(), wire_before);
    assert_eq!(current.editor().history_state(), history_before);
    assert_eq!(node.id().as_str(), "intake");
    assert_eq!(current.node_title(node), "Trim text");
    assert_eq!(node_detail(node), "text.trim");
    let lensweft_editor::Node::Action { action, .. } = node else {
        panic!("expected action")
    };
    assert_eq!(
        super::execution_status(action, super::Locale::En),
        "Unsupported"
    );
    assert!(current.message_target().is_none());
    assert!(matches!(super::node_icon(node), crate::style::Icon::Trim));
    assert!(!current.is_dirty());
    let original = current.document().clone();
    studio.update(cx, |this, cx| this.edit_message(window, cx));
    assert!(studio.read(cx).property.is_none());

    // Insert the existing log action after the selected catalog node.
    press(window, cx, &["a", "enter", "x", "enter", "ctrl-s"]);
    let saved = draft(studio, cx).document().clone();
    assert_eq!(saved.revision(), 8);
    assert_eq!(saved.body().first(), original.body().first());
    assert_eq!(saved.body().len(), 2);
    assert!(!draft(studio, cx).is_dirty());
    press(window, cx, &["alt-1", "ctrl-z"]);
    let undone = draft(studio, cx);
    assert!(undone.view == View::Flowchart);
    assert_eq!(undone.document().body(), original.body());
    assert_eq!(undone.document().revision(), 9);
    assert!(!undone.editor().can_undo());
    studio.update(cx, |this, cx| this.load_fixture(path.clone(), window, cx));
    assert_eq!(draft(studio, cx).document(), &saved);

    exercise_file_variables(studio, window, cx);
    exercise_csv_variables(studio, window, cx);
    let future = fixture.replace(r#""version":1"#, r#""version":2"#);
    std::fs::write(&path, &future).unwrap();
    studio.update(cx, |this, cx| this.load_fixture(path.clone(), window, cx));
    apply_other_language(studio, window, cx);
    studio.update(cx, |this, cx| this.add_library_result(7, window, cx));
    press(window, cx, &["ctrl-s", "ctrl-z", "a"]);
    let state = studio.read(cx);
    assert!(state.no_open_form() && state.property.is_none());
    let super::Document::ReadOnly { workflow, .. } = &state.document else {
        panic!("unknown version must be read-only")
    };
    assert_eq!(workflow.original_bytes(), future.as_bytes());
    assert_eq!(std::fs::read_to_string(path).unwrap(), future);
}

fn press(window: &mut Window, cx: &mut App, keys: &[&'static str]) {
    for key in keys {
        // Update the dispatch tree and text input after a view or picker changes.
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
            "{key} in {keys:?}"
        );
    }
}

fn apply_other_language(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let prior = studio.read(cx).locale;
    let gear = studio.read(cx).file_trigger.clone();
    window.focus(&gear, cx);
    studio.update(cx, |s, cx| s.open_settings(window, cx));
    window.refresh();
    window.draw(cx).clear(cx);
    let controls = studio.read(cx).settings.as_ref().unwrap().controls.clone();
    window.focus(&controls[usize::from(prior == super::Locale::En)], cx);
    press(window, cx, &["space"]);
    window.refresh();
    window.draw(cx).clear(cx);
    window.dispatch_keystroke(Keystroke::parse("ctrl-z").unwrap(), cx);
    window.focus(&controls[7], cx);
    press(window, cx, &["enter"]);
    assert!(gear.is_focused(window));
    assert_ne!(studio.read(cx).locale, prior);
}

fn exercise_settings(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use super::Locale;
    let original = window.viewport_size();
    press(window, cx, &["alt-3"]);
    let gear = studio.read(cx).file_trigger.clone();
    let snapshot = |cx: &App| {
        let d = draft(studio, cx);
        (
            d.workflow_bytes(),
            d.document().revision(),
            d.selected.clone(),
            d.is_dirty(),
            d.editor().can_undo(),
            studio.read(cx).scroll.offset(),
        )
    };
    for viewport in [size(px(1366.), px(768.)), size(px(640.), px(430.))] {
        window.resize(viewport);
        window.bounds_changed(cx);
        window.refresh();
        window.draw(cx).clear(cx);
        studio.read(cx).scroll.set_offset(point(px(0.), px(-20.)));
        window.refresh();
        window.draw(cx).clear(cx);
        if Studio::compact(window) {
            window.focus(&studio.read(cx).library_trigger.clone(), cx);
            press(window, cx, &["space"]);
            assert!(
                studio
                    .read(cx)
                    .library_search
                    .focus_handle(cx)
                    .is_focused(window)
            );
            press(window, cx, &["escape"]);
            assert!(studio.read(cx).library_trigger.is_focused(window));
            assert!(!studio.read(cx).show_panel(super::Panel::Actions, window));
            // Measure live rows after Escape has dismissed the compact drawer.
            press(window, cx, &["enter"]);
            assert!(studio.read(cx).show_panel(super::Panel::Actions, window));
        }
        window.refresh();
        window.draw(cx).clear(cx);
        studio
            .read(cx)
            .library_scroll
            .set_offset(point(px(0.), px(-16.)));
        window.refresh();
        window.draw(cx).clear(cx);
        let scroll = studio.read(cx).library_scroll.offset();
        for locale in [Locale::Vi, Locale::En] {
            for dark in [true, false] {
                for comfortable in [true, false] {
                    let before = snapshot(cx);
                    // Appearance is an entry of the menu at this control.
                    window.focus(&gear, cx);
                    studio.update(cx, |s, cx| s.open_settings(window, cx));
                    window.refresh();
                    window.draw(cx).clear(cx);
                    let controls = studio.read(cx).settings.as_ref().unwrap().controls.clone();
                    if controls[1].is_focused(window) {
                        press(window, cx, &["shift-tab"]);
                    }
                    assert!(controls[0].is_focused(window));
                    press(window, cx, &["shift-tab"]);
                    assert!(controls[7].is_focused(window));
                    press(window, cx, &["tab"]);
                    for key in ["a", "alt-1", "ctrl-k", "ctrl-z", "ctrl-s", "ctrl-o"] {
                        window.refresh();
                        window.draw(cx).clear(cx);
                        window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                        let state = studio.read(cx);
                        assert!(
                            !state.file_busy && state.no_open_form() && state.palette.is_none()
                        );
                        assert!(draft(studio, cx).view == View::Steps);
                        assert!(controls[0].is_focused(window));
                    }
                    for (index, control) in controls.iter().enumerate() {
                        assert!(control.is_focused(window));
                        if [
                            usize::from(locale == Locale::Vi),
                            2 + usize::from(dark),
                            4 + usize::from(comfortable),
                        ]
                        .contains(&index)
                        {
                            press(window, cx, &["space"]);
                            assert!(control.is_focused(window));
                        }
                        if index < 7 {
                            press(window, cx, &["tab"]);
                        }
                    }
                    press(window, cx, &["enter"]);
                    window.refresh();
                    window.draw(cx).clear(cx);
                    let state = studio.read(cx);
                    assert_eq!(
                        (state.locale, state.dark, state.comfortable),
                        (locale, dark, comfortable)
                    );
                    assert!(gear.is_focused(window) && state.settings.is_none());
                    assert_eq!(before, snapshot(cx));
                    assert_eq!(state.library_scroll.offset(), scroll);
                    let list = &state.library_scroll;
                    let entries = state.library_results(cx);
                    let mut heights = Vec::new();
                    for group in entries.chunk_by(|a, b| a.group == b.group) {
                        heights.push(32.); // heading
                        // A second line explains unavailable actions and loop-only controls.
                        let in_loop = state
                            .document
                            .editable()
                            .unwrap()
                            .target_after_selection()
                            .in_loop();
                        heights.extend(group.iter().map(|entry| {
                            let detail = !entry.can_insert()
                                || !super::library::RunSupport::of(entry).runs()
                                || (entry.needs_loop() && !in_loop);
                            if comfortable || detail { 44. } else { 36. }
                        }));
                    }
                    let rows: Vec<_> = (0..heights.len())
                        .map(|i| list.bounds_for_item(i).unwrap())
                        .collect();
                    assert!(list.bounds_for_item(rows.len()).is_none());
                    assert!(
                        rows.windows(2)
                            .all(|pair| pair[0].bottom() <= pair[1].top())
                    );
                    assert!(list.bounds().size.height >= px(64.));
                    for (row, expected) in rows.iter().zip(heights) {
                        assert_eq!(row.size.height, px(expected));
                        assert!(
                            row.left() >= list.bounds().left()
                                && row.right() <= list.bounds().right()
                        );
                    }
                    eprintln!(
                        "Library {viewport:?} {locale:?} dark={dark} comfortable={comfortable} {:?} scroll={scroll:?} last={:?}",
                        list.bounds(),
                        rows.last().unwrap()
                    );
                    let bounds = state.canvas_controls.borrow()["node-intake"].bounds.get();
                    // The existing inset canvas probe excludes the 1 DIP border.
                    assert_eq!(
                        bounds.size.height + px(2.),
                        px(if comfortable { 48. } else { 40. })
                    );
                    eprintln!(
                        "Appearance {viewport:?} {locale:?} dark={dark} comfortable={comfortable} {bounds:?} scroll={:?}",
                        state.scroll.offset()
                    );
                    studio.update(cx, |s, cx| s.open_settings(window, cx));
                    press(window, cx, &["tab", "space", "escape"]);
                    assert!(gear.is_focused(window));
                    assert_eq!(studio.read(cx).locale, locale);
                    assert_eq!(before, snapshot(cx));
                }
            }
        }
    }
    window.focus(&studio.read(cx).library_trigger.clone(), cx);
    press(window, cx, &["enter"]);
    assert!(!studio.read(cx).show_panel(super::Panel::Actions, window));
    window.focus(&gear, cx);
    // The final configuration is English, light and compact.
    studio.update(cx, |s, cx| s.open_settings(window, cx));
    press(
        window,
        cx,
        &[
            "tab",
            "space",
            "shift-tab",
            "shift-tab",
            "shift-tab",
            "enter",
        ],
    );
    assert!(gear.is_focused(window) && studio.read(cx).settings.is_none());
    assert_eq!(studio.read(cx).locale, Locale::En);
    window.resize(original);
    window.bounds_changed(cx);
    window.focus(&studio.read(cx).focus.clone(), cx);
}

fn exercise_library(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let focus = studio.read(cx).library_search.focus_handle(cx);
    let before = draft(studio, cx).workflow_bytes();
    // The drag exercise includes both Log and a passive Desktop row.
    studio.update(cx, |s, c| {
        s.library_show_all = true;
        c.notify();
    });
    exercise_library_drag(studio, window, cx);
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    let selected = draft(studio, cx).selected.clone();
    let revision = draft(studio, cx).document().revision();
    let target = draft(studio, cx).target_after_selection();
    let history = draft(studio, cx).editor().history_state();
    let path = studio.read(cx).document.path().map(ToOwned::to_owned);
    window.focus(&focus, cx);
    // Generic Wait also offers the typed System action. Keep the passive
    // Library Enter control on the exact Desktop identity after checking both matches.
    press(window, cx, &["w", "a", "i", "t"]);
    let system = studio
        .read(cx)
        .library_results(cx)
        .into_iter()
        .find(|entry| entry.can_insert())
        .expect("generic Library Wait offers the authorable System action");
    assert_eq!((system.id, system.version), ("system.wait", 2));
    assert!(system.wait_v2_insert());
    press(
        window,
        cx,
        &[
            "ctrl-a", "w", "a", "i", "t", "space", "f", "o", "r", "space", "e", "l", "e", "m", "e",
            "n", "t",
        ],
    );
    let s = studio.read(cx);
    assert!(s.no_open_form() && !s.file_busy && focus.is_focused(window));
    assert_eq!(s.library_search.focus_handle(cx), focus);
    assert_eq!(s.library_search.value(cx), "wait for element");
    assert_eq!(
        s.library_results(cx)
            .iter()
            .map(|entry| (entry.id, entry.version, entry.can_insert()))
            .collect::<Vec<_>>(),
        // What cannot be added is in no list.
        [("browser.wait", 1, true)]
    );
    let browser = s
        .library_results(cx)
        .into_iter()
        .find(|entry| entry.id == "browser.wait")
        .unwrap();
    assert_eq!(
        super::library::RunSupport::of(browser),
        super::library::RunSupport::EditOnly
    );
    press(
        window,
        cx,
        &[
            "ctrl-a", "d", "e", "s", "k", "t", "o", "p", ".", "w", "a", "i", "t", "enter",
        ],
    );
    let s = studio.read(cx);
    assert!(s.no_open_form() && !s.file_busy && focus.is_focused(window));
    assert_eq!(s.library_search.value(cx), "desktop.wait");
    // What cannot be added is not offered.
    assert!(s.library_results(cx).is_empty());
    assert_eq!(s.document.path(), path.as_deref());
    assert_eq!(draft(studio, cx).selected, selected);
    assert_eq!(draft(studio, cx).document().revision(), revision);
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    assert_eq!(draft(studio, cx).editor().history_state(), history);
    press(
        window,
        cx,
        &[
            "ctrl-a", "g", "h", "i", "space", "n", "h", "a", "t", "ctrl-a",
        ],
    );
    assert_eq!(studio.read(cx).library_results(cx)[0].id, super::LOG.id);
    let selection = studio.read(cx).library_search.selection(cx);
    assert_eq!(selection, Some((0, 8)));
    apply_other_language(studio, window, cx);
    assert_eq!(studio.read(cx).library_search.value(cx), "ghi nhat");
    assert_eq!(studio.read(cx).library_search.selection(cx), selection);
    assert_eq!(draft(studio, cx).selected, selected);
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    window.focus(&focus, cx);
    press(window, cx, &["enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(!picker.searching());
    assert_eq!(picker.target.key(), target.key());
    press(window, cx, &["escape"]);
    assert!(focus.is_focused(window));
    // The filter button stands between the field and the list.
    press(window, cx, &["tab", "tab", "space"]);
    assert_eq!(
        studio.read(cx).picker.as_ref().unwrap().target.key(),
        target.key()
    );
    press(window, cx, &["escape", "shift-tab", "shift-tab"]);
    assert!(focus.is_focused(window));
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    press(
        window,
        cx,
        &["ctrl-a", "l", "o", "g", "enter", "z", "enter"],
    );
    assert_eq!(draft(studio, cx).document().revision(), revision + 1);
    assert_eq!(node_detail(draft(studio, cx).selected_node().unwrap()), "z");
    window.focus(&studio.read(cx).focus.clone(), cx);
    press(window, cx, &["ctrl-z"]);
    assert_eq!(draft(studio, cx).document().revision(), revision + 2);
    assert!(!draft(studio, cx).editor().can_undo());
    studio.update(cx, |this, cx| this.add_library_result(revision, window, cx));
    assert!(studio.read(cx).error && studio.read(cx).no_open_form());
}

fn exercise_library_drag(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    press(window, cx, &["alt-3"]);
    window.refresh();
    window.draw(cx).clear(cx);
    let state = studio.read(cx);
    let slot = draft(studio, cx).target_after_selection();
    let target = state.canvas_controls.borrow()[&slot.key()]
        .bounds
        .get()
        .center();
    assert!(state.scroll.bounds().contains(&target));
    let button = MouseButton::Left;
    // GPUI records child bounds before applying the Library scroll offset.
    // Use the visible row centers for both the action and the inert control.
    let list = &state.library_scroll;
    let row_center = |index| list.bounds_for_item(index).unwrap().center() + list.offset();
    let entries = state.library_results(cx);
    let painted_row = |id, version, insertable| {
        let mut index = 0;
        for group in entries.chunk_by(|left, right| left.group == right.group) {
            index += 1; // The actual Library paints a heading before each group.
            for entry in group {
                if (entry.id, entry.version) == (id, version) {
                    assert_eq!(entry.can_insert(), insertable);
                    return row_center(index);
                }
                index += 1;
            }
        }
        panic!("missing Library row for {id}@{version}");
    };
    let start = painted_row(super::LOG.id, super::LOG.version, true);
    // What cannot be added has no row at all, so the head of a group is what a
    // press can meet that is no action.
    assert!(entries.iter().all(|entry| entry.id != "desktop.wait"));
    let metadata = row_center(0);
    assert!(list.bounds().contains(&start) && list.bounds().contains(&metadata));
    let redraw = |window: &mut Window, cx: &mut App| {
        window.refresh();
        window.draw(cx).clear(cx);
    };
    // It is no drag source.
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: metadata,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    redraw(window, cx);
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: metadata + point(px(12.), px(0.)),
            pressed_button: Some(button),
            ..Default::default()
        }),
        cx,
    );
    assert!(!cx.has_active_drag());
    // Let go beside the list, so that the group stays open.
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: target,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    assert!(studio.read(cx).no_open_form());
    for cancel in [true, false] {
        redraw(window, cx);
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position: start,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        for position in [start + point(px(12.), px(0.)), target] {
            redraw(window, cx);
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: Some(button),
                    ..Default::default()
                }),
                cx,
            );
        }
        assert!(cx.has_active_drag());
        assert!(studio.read(cx).no_open_form());
        if cancel {
            press(window, cx, &["escape"]);
            assert!(!cx.has_active_drag());
        }
        redraw(window, cx);
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position: target,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        assert!(!cx.has_active_drag());
        // Linux GPUI headless windows are always inactive. An unattended
        // mouse release must never open the picker, even over a valid slot.
        assert!(!window.is_window_active());
        assert!(studio.read(cx).no_open_form());
    }

    // Separately exercise the same slot validation used after an active drop.
    let key = slot.key();
    let revision = draft(studio, cx).document().revision();
    studio.update(cx, |this, cx| {
        this.configure_library_entry(&super::LOG, revision, Some(slot), window, cx)
    });
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(!picker.searching());
    assert_eq!(picker.target.key(), key);
    press(window, cx, &["escape"]);
}

fn exercise_file_reads(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use lensweft_catalog::FieldType;
    use lensweft_editor::{Action, Input, Node};
    studio.update(cx, |this, cx| {
        this.document = super::Document::Editable(Box::new(Draft::sample()));
        this.locale = super::Locale::Vi;
        window.focus(&this.focus, cx);
        cx.notify();
    });
    let before = draft(studio, cx).workflow_bytes();
    press(
        window,
        cx,
        &[
            "a", "c", "h", "e", "c", "k", "s", "u", "m", "enter", "enter",
        ],
    );
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.error, Some("Nhập đường dẫn tệp."));
    press(window, cx, &["x", "enter"]);
    assert_eq!(
        studio.read(cx).picker.as_ref().unwrap().error,
        Some("Chọn mục dữ liệu đích kiểu Text.")
    );
    press(window, cx, &["escape"]);
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    let draw = |window: &mut Window, cx: &mut App| {
        window.refresh();
        window.draw(cx).clear(cx);
    };
    let tab_to = |window: &mut Window, cx: &mut App, focus: &gpui::FocusHandle, name: &str| {
        press(window, cx, &["tab"]);
        draw(window, cx);
        assert!(
            focus.is_rendered(window) && focus.is_focused(window),
            "keyboard must reach the live {name}"
        );
    };
    // Read CSV has a form of its own, with tests of its own.
    for (query, action, key, ty, dest, optional) in [
        (
            &[
                "f", "i", "l", "e", ".", "c", "h", "e", "c", "k", "s", "u", "m", "@", "1",
            ][..],
            "file.checksum",
            "sha256",
            FieldType::Text,
            "file_result",
            &[][..],
        ),
        (
            &[
                "f", "i", "l", "e", ".", "e", "x", "i", "s", "t", "s", "@", "1",
            ][..],
            "file.exists",
            "exists",
            FieldType::Boolean,
            "file_exists",
            &[][..],
        ),
        (
            &[
                "f", "i", "l", "e", ".", "r", "e", "a", "d", "_", "t", "e", "x", "t", "@", "1",
            ][..],
            "file.read_text",
            "text",
            FieldType::Text,
            "file_result",
            &["encoding"][..],
        ),
    ] {
        let wire_before_insert = draft(studio, cx).workflow_bytes();
        let history_before_insert = draft(studio, cx).editor().history_state();
        {
            press(window, cx, &["a"]);
            press(window, cx, query);
            draw(window, cx);
            let s = studio.read(cx);
            assert_eq!(s.locale, super::Locale::Vi);
            let picker = s.picker.as_ref().expect("live file action Search");
            let super::Phase::Search(search) = &picker.phase else {
                panic!("{action}: expected Search");
            };
            assert!(
                search.focus_handle(cx).is_rendered(window)
                    && search.focus_handle(cx).is_focused(window)
            );
            assert_eq!(picker.value(cx), format!("{action}@1"));
            let results = picker.search_results(cx);
            let [exact] = results.as_slice() else {
                panic!("{action}: exact versioned search has one row")
            };
            assert_eq!((exact.id, exact.version), (action, 1));
            assert!(exact.can_insert());

            press(window, cx, &["enter"]);
            draw(window, cx);
            let observe = |cx: &App, value, staged| {
                let s = studio.read(cx);
                let p = s.picker.as_ref().expect("live File Read form");
                let super::Phase::Bindings(form) = &p.phase else {
                    panic!("{action}: expected typed native form")
                };
                let path = form.assert_inert_file_read_path(cx, action, false, value);
                let destination = form
                    .assert_inert_file_read_insert_destination(optional, key, &ty, dest, staged);
                assert_eq!(draft(studio, cx).workflow_bytes(), wire_before_insert);
                assert_eq!(
                    draft(studio, cx).editor().history_state(),
                    history_before_insert
                );
                (
                    path,
                    destination,
                    form.controls(cx),
                    p.cancel.clone(),
                    p.submit.clone(),
                )
            };
            let (path, _, _, _, _) = observe(cx, "", false);
            assert!(path.is_rendered(window) && path.is_focused(window));
            press(window, cx, &["x"]);
            let (path, out, fields, cancel, add) = observe(cx, "x", false);
            // Path, its file dialog, the optional fields and the destination.
            assert_eq!(fields.len(), optional.len() + 3);
            assert_eq!(fields.first(), Some(&path));
            assert_eq!(fields.last(), Some(&out));
            for focus in &fields[1..] {
                tab_to(window, cx, focus, "optional File Read field or destination");
            }
            assert!(out.is_rendered(window) && out.is_focused(window));
            press(window, cx, &["space"]);
            let (_, staged, _, _, _) = observe(cx, "x", true);
            assert_eq!(staged, out);
            assert!(staged.is_focused(window));

            draw(window, cx);
            let back = studio
                .read(cx)
                .configuration_back_focus(window, cx)
                .expect("the painted Search owns a real Back to results control");
            // The way back stands in the head, before the first field.
            for (focus, name) in [
                (&cancel, "Cancel"),
                (&add, "Add"),
                (&back, "Back to results"),
            ] {
                tab_to(window, cx, focus, name);
            }
            press(window, cx, &["shift-tab"]);
            let (_, _, _, _, current_add) = observe(cx, "x", true);
            assert_eq!(add, current_add);
            assert!(add.is_focused(window));
            press(window, cx, &["enter"]);
            assert!(studio.read(cx).no_open_form());
        }
        press(window, cx, &["alt-3"]);
        let d = draft(studio, cx);
        assert_eq!(d.editor().undo_depth(), 1);
        let Node::Action {
            action: step @ Action::Catalog(node),
            ..
        } = d.selected_node().unwrap()
        else {
            panic!()
        };
        assert_eq!(step.id(), action);
        assert_eq!(node.bindings().inputs["path"], Input::FilePath("x".into()));
        assert_eq!(node.bindings().inputs.len(), 1);
        assert_eq!(node.bindings().outputs[key].as_str(), dest);
        assert_eq!(
            super::execution_status(step, super::Locale::En),
            "Unsupported"
        );
        let selected = d.selected.clone();
        let original_bindings = node.bindings().clone();
        let wire_before_edit = d.workflow_bytes();
        let history_before_edit = d.editor().history_state();
        draw(window, cx);
        let focus = studio.read(cx).file_focus[0].clone();
        assert!(focus.is_rendered(window));
        window.focus(&focus, cx);
        press(window, cx, &["enter"]);
        draw(window, cx);
        let saved = |cx: &App, value| {
            let p = studio.read(cx).picker.as_ref().expect("saved Path form");
            let super::Phase::Bindings(form) = &p.phase else {
                panic!("{action}: expected saved Path Single");
            };
            let d = draft(studio, cx);
            assert_eq!(d.selected, selected);
            assert_eq!(d.workflow_bytes(), wire_before_edit);
            assert_eq!(d.editor().history_state(), history_before_edit);
            let path = form.assert_inert_file_read_path(cx, action, true, value);
            let [editor, browse] = form.controls(cx).try_into().unwrap();
            assert_eq!(editor, path);
            (path, browse, p.cancel.clone(), p.submit.clone())
        };
        let (path, browse, cancel, apply) = saved(cx, "x");
        assert!(path.is_rendered(window) && path.is_focused(window));
        press(window, cx, &["ctrl-a", "z"]);
        assert_eq!(
            saved(cx, "z"),
            (path, browse.clone(), cancel.clone(), apply.clone())
        );
        assert!(
            studio
                .read(cx)
                .configuration_back_focus(window, cx)
                .is_none()
        );
        tab_to(window, cx, &browse, "saved Path file dialog");
        tab_to(window, cx, &cancel, "saved Path Cancel");
        tab_to(window, cx, &apply, "saved Path Apply");
        assert_eq!(saved(cx, "z").3, apply);
        press(window, cx, &["enter"]);
        assert!(studio.read(cx).no_open_form());
        let edited = draft(studio, cx);
        assert_eq!(edited.selected, selected);
        assert_eq!(edited.editor().undo_depth(), 2);
        let Node::Action {
            action: Action::Catalog(node),
            ..
        } = edited.selected_node().unwrap()
        else {
            panic!("{action}: saved Path edit retains the exact selected action");
        };
        let mut expected = original_bindings;
        expected
            .inputs
            .insert("path".into(), Input::FilePath("z".into()));
        assert_eq!(node.bindings(), &expected);
        press(window, cx, &["alt-1", "ctrl-z"]);
        let Node::Action {
            action: Action::Catalog(node),
            ..
        } = draft(studio, cx).selected_node().unwrap()
        else {
            panic!()
        };
        assert_eq!(node.bindings().inputs["path"], Input::FilePath("x".into()));
        press(window, cx, &["ctrl-z"]);
        assert!(!draft(studio, cx).is_dirty());
    }
}

fn exercise_file_variables(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use lensweft_editor::{Action, Id, Input, Node};
    let original = draft(studio, cx).document().clone();
    let history_before = draft(studio, cx).editor().history_state();
    let focus = studio.read(cx).library_search.focus_handle(cx);
    window.focus(&focus, cx);
    press(
        window,
        cx,
        &[
            "ctrl-a", "r", "e", "a", "d", "space", "t", "e", "x", "t", "space", "f", "i", "l", "e",
        ],
    );
    // The broader "read" also matches the new Environment offer. Bind this
    // keyboard journey to the exact File Read row before opening its form.
    assert_eq!(
        studio
            .read(cx)
            .library_results(cx)
            .into_iter()
            .find(|entry| entry.can_insert())
            .map(|entry| (entry.id, entry.version)),
        Some(("file.read_text", 1))
    );
    press(window, cx, &["enter"]);
    let assert_choice = |cx: &App, key, expected| {
        let picker = studio.read(cx).picker.as_ref().expect("Read Text Insert");
        let super::Phase::Bindings(form) = &picker.phase else {
            panic!("expected Read Text bindings");
        };
        assert_eq!(form.test_choice_id(key), expected, "{key}");
    };
    assert_choice(cx, "path", None);
    // Tab past Browse to the path choice. The earlier Trim writes `dest`,
    // which precedes the workflow FilePath input in declaration order.
    press(window, cx, &["tab", "tab", "space"]);
    assert_choice(cx, "path", Some("dest"));
    press(window, cx, &["space"]);
    assert_choice(cx, "path", Some("path_in"));
    press(window, cx, &["tab", "tab", "space"]);
    assert_choice(cx, "encoding", Some("encoding_in"));
    press(window, cx, &["tab", "space"]);
    assert_choice(cx, "text", Some("dest"));
    press(window, cx, &["space"]);
    assert_choice(cx, "text", Some("out"));
    assert_eq!(draft(studio, cx).document(), &original);
    assert_eq!(draft(studio, cx).editor().history_state(), history_before);
    press(window, cx, &["tab", "tab", "enter"]);
    let current = draft(studio, cx);
    assert_eq!(current.editor().undo_depth(), 1);
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = current.selected_node().unwrap()
    else {
        panic!()
    };
    assert_eq!(
        node.bindings().inputs["path"],
        Input::Variable(Id::new("path_in").unwrap())
    );
    assert_eq!(
        node.bindings().inputs["encoding"],
        Input::Variable(Id::new("encoding_in").unwrap())
    );
    assert_eq!(node.bindings().outputs["text"].as_str(), "out");
    let saved = current.workflow_bytes();
    let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) =
        lensweft_editor::workflow::decode(&saved).unwrap()
    else {
        panic!()
    };
    assert_eq!(reopened.editor().document(), current.document());
    // The local and output share a display name. Rebind by stable ID and undo once.
    let output_focus = studio.read(cx).file_focus[2].clone();
    window.focus(&output_focus, cx);
    press(
        window,
        cx,
        // The button that makes a new value stands between the choice and Cancel.
        &["enter", "space", "space", "tab", "tab", "tab", "enter"],
    );
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft(studio, cx).selected_node().unwrap()
    else {
        panic!()
    };
    assert_eq!(node.bindings().outputs["text"].as_str(), "dest");
    press(window, cx, &["ctrl-z"]);
    assert_eq!(
        draft(studio, cx).document().body(),
        reopened.editor().document().body()
    );
    let focus = studio.read(cx).file_focus[1].clone();
    window.focus(&focus, cx);
    press(
        window,
        cx,
        &["enter", "space", "shift-tab", "u", "t", "f", "enter"],
    );
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft(studio, cx).selected_node().unwrap()
    else {
        panic!()
    };
    assert_eq!(
        node.bindings().inputs["encoding"],
        Input::Text("utf".into())
    );
    press(window, cx, &["ctrl-z", "ctrl-z"]);
    assert_eq!(draft(studio, cx).document().body(), original.body());
    assert!(!draft(studio, cx).is_dirty());
}

/// The step that the form of Read CSV would make.
fn insert_read_csv(
    studio: &Entity<Studio>,
    inputs: impl IntoIterator<Item = (&'static str, lensweft_editor::Input)>,
    table: &str,
    cx: &mut App,
) {
    use lensweft_editor::{Action, Bindings, Id};

    let inputs = inputs.into_iter();
    let bindings = Bindings {
        inputs: inputs.map(|(key, value)| (key.into(), value)).collect(),
        outputs: [("table".into(), Id::new(table).unwrap())].into(),
    };
    let action = Action::catalog("csv.read", 1, bindings).unwrap();
    studio.update(cx, |s, cx| {
        let draft = s.document.editable_mut().unwrap();
        let target = draft.target_after_selection();
        draft.insert_action(&target, action).unwrap();
        cx.notify();
    });
}

fn exercise_csv_variables(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use lensweft_editor::{Action, Id, Input, Node, Orientation};

    let before = draft(studio, cx).document().clone();
    window.focus(&studio.read(cx).library_search.focus_handle(cx), cx);
    let id = |id| Input::Variable(Id::new(id).unwrap());
    let inputs = [
        ("path", id("path_in")),
        ("delimiter", Input::Text(";".into())),
        // The form of Read CSV holds no empty one, so the list of fields
        // stays.
        ("encoding", Input::Text(String::new())),
    ];
    insert_read_csv(studio, inputs, "output_rows", cx);
    press(window, cx, &["tab", "alt-3"]);
    let d = draft(studio, cx);
    assert!(d.view == View::Steps);
    assert_eq!(d.editor().undo_depth(), 1);
    let selected = d.selected.clone();
    let Node::Action {
        action: step @ Action::Catalog(node),
        ..
    } = d.selected_node().unwrap()
    else {
        panic!("expected CSV action");
    };
    assert_eq!((step.id(), step.version()), ("csv.read", 1));
    assert_eq!(
        super::execution_status(step, super::Locale::En),
        "Unsupported"
    );
    let bindings = node.bindings();
    assert_eq!(
        bindings.inputs["path"],
        Input::Variable(Id::new("path_in").unwrap())
    );
    assert_eq!(bindings.inputs["delimiter"], Input::Text(";".into()));
    assert_eq!(bindings.inputs["encoding"], Input::Text(String::new()));
    assert_eq!(bindings.outputs["table"].as_str(), "output_rows");
    let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) =
        lensweft_editor::workflow::decode(&d.workflow_bytes()).unwrap()
    else {
        panic!("expected editable CSV workflow")
    };
    assert_eq!(reopened.editor().document(), d.document());

    press(window, cx, &["alt-2"]);
    assert_eq!(
        draft(studio, cx).editor().orientation(),
        Orientation::Horizontal
    );
    assert_eq!(draft(studio, cx).selected, selected);
    let before_rebind = draft(studio, cx);
    let wire_before_rebind = before_rebind.workflow_bytes();
    let history_before_rebind = before_rebind.editor().history_state();
    let depth_before_rebind = before_rebind.editor().undo_depth();
    let Node::Action {
        action: Action::Catalog(incumbent),
        ..
    } = before_rebind.selected_node().unwrap()
    else {
        panic!("CSV Read remains selected in horizontal Flowchart")
    };
    let inputs_before_rebind = incumbent.bindings().inputs.clone();
    assert_eq!(
        incumbent.bindings().outputs["table"].as_str(),
        "output_rows"
    );

    let output = studio.read(cx).file_focus[3].clone();
    assert!(output.is_rendered(window));
    window.focus(&output, cx);
    press(window, cx, &["enter"]);
    let stage = |cx: &App, expected| {
        let p = studio
            .read(cx)
            .picker
            .as_ref()
            .expect("saved CSV Read Picker");
        let super::Phase::Bindings(form) = &p.phase else {
            panic!("saved CSV Read Table Single")
        };
        let [choice, search] =
            form.assert_saved_csv_table_choice(cx, ["local_rows", "output_rows"], expected);
        let d = draft(studio, cx);
        assert_eq!(d.selected, selected);
        assert_eq!(d.workflow_bytes(), wire_before_rebind);
        assert_eq!(d.editor().history_state(), history_before_rebind);
        [choice, search, p.cancel.clone(), p.submit.clone()]
    };
    window.refresh();
    window.draw(cx).clear(cx);
    let controls = stage(cx, "output_rows");
    assert!(controls[0].is_rendered(window) && controls[0].is_focused(window));
    // A saved required output wraps directly to the other existing writable
    // ID, with no unset stop. A second Space would select the incumbent again.
    press(window, cx, &["space"]);
    assert_eq!(stage(cx, "local_rows"), controls);
    // This form now includes Search. Verify each owner rather than sending
    // Enter to the previous ordinal (which would reach Cancel).
    let mut others = 0;
    for focus in &controls[1..] {
        press(window, cx, &["tab"]);
        window.refresh();
        window.draw(cx).clear(cx);
        if !focus.is_focused(window) {
            // The button that makes a new value for the table.
            others += 1;
            press(window, cx, &["tab"]);
        }
        assert!(focus.is_rendered(window) && focus.is_focused(window));
    }
    assert_eq!(others, 1);
    assert_eq!(stage(cx, "local_rows"), controls);
    press(window, cx, &["enter"]);
    assert!(studio.read(cx).no_open_form());

    let after_rebind = draft(studio, cx);
    assert_eq!(after_rebind.selected, selected);
    assert_eq!(after_rebind.editor().undo_depth(), depth_before_rebind + 1);
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = after_rebind.selected_node().unwrap()
    else {
        panic!()
    };
    assert_eq!(node.bindings().inputs, inputs_before_rebind);
    assert_eq!(node.bindings().outputs["table"].as_str(), "local_rows");
    press(window, cx, &["alt-1", "ctrl-z"]);
    let d = draft(studio, cx);
    assert_eq!(d.editor().orientation(), Orientation::Vertical);
    assert_eq!(d.document().body(), reopened.editor().document().body());
    press(window, cx, &["ctrl-z"]);
    assert_eq!(draft(studio, cx).document().body(), before.body());
    assert!(!draft(studio, cx).is_dirty());
}

fn exercise_condition(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use lensweft_editor::{Id, Node};
    studio.update(cx, |s, cx| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("intake_valid").unwrap());
        window.focus(&s.condition_focus, cx);
        cx.notify();
    });
    window.refresh();
    window.draw(cx).clear(cx);
    press(window, cx, &["space"]);
    assert!(matches!(
        draft(studio, cx).selected_node(),
        Some(Node::If {
            condition: false,
            ..
        })
    ));
    assert_eq!(draft(studio, cx).editor().undo_depth(), 1);
    press(window, cx, &["alt-3", "ctrl-z"]);
    assert!(matches!(
        draft(studio, cx).document().body().get(1),
        Some(Node::If {
            condition: true,
            ..
        })
    ));
    assert!(!draft(studio, cx).is_dirty());
}

#[gpui::test]
fn campaign_designer_undo_duplicate_keeps_current_branch_for_next_insert(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("alt-3 home down right");
    cx.run_until_parked();
    let original = cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "accepted");
        assert!(
            s.canvas_controls.borrow()["node-accepted"]
                .focus
                .is_focused(w)
        );
        assert_eq!(draft.editor().undo_depth(), 0);
        draft.document().clone()
    });

    cx.simulate_resize(size(px(352.), px(320.)));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-d");
    cx.run_until_parked();
    let copied = cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let copied = draft.selected.as_ref().unwrap();
        assert_ne!(copied.as_str(), "accepted");
        assert!(
            s.canvas_controls.borrow()[&format!("node-{}", copied.as_str())]
                .focus
                .is_focused(w)
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        copied.clone()
    });

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (selected, source_focused) = cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().body(), original.body());
        assert_eq!(d.document().variables(), original.variables());
        assert_eq!(d.document().id(), original.id());
        assert_eq!(d.editor().undo_depth(), 0);
        assert!(!d.is_dirty());
        assert!(
            !s.canvas_controls
                .borrow()
                .contains_key(&format!("node-{}", copied.as_str()))
        );
        let source_focused = s.canvas_controls.borrow()["node-accepted"]
            .focus
            .is_focused(w);
        eprintln!(
            "undo duplicate selected={:?} source_focused={source_focused} root_focused={}",
            d.selected,
            s.focus.is_focused(w)
        );
        (d.selected.clone(), source_focused)
    });

    // No edit until explicit confirmation. Inspect the actual next insertion
    // slot so wrong branch is caught independently of the focus ring.
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    let target = studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().target.key());
    eprintln!("post-undo Add Action actual target={target}");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(s.no_open_form() && !d.is_dirty());
        assert_eq!(d.editor().undo_depth(), 0);
        assert_eq!(d.document().body(), original.body());
    });

    assert_eq!(selected.as_ref().map(|id| id.as_str()), Some("accepted"));
    assert!(
        source_focused,
        "Ctrl+Z must return focus to the surviving source"
    );
    assert_eq!(target, "insert/intake_valid/then/accepted");
}

#[gpui::test]
fn branch_duplicate_undo_does_not_choose_between_surviving_siblings(cx: &mut gpui::TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("alt-3 home down right ctrl-d");
    cx.run_until_parked();
    let first_document = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_ne!(draft.selected.as_ref().unwrap().as_str(), "accepted");
        draft.document().clone()
    });
    cx.simulate_keystrokes("ctrl-d");
    cx.run_until_parked();
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .undo_depth()),
        2
    );
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().body(), first_document.body());
        assert_eq!(draft.document().variables(), first_document.variables());
        assert_eq!(draft.editor().undo_depth(), 1);
        assert!(draft.selected.is_none());
        assert!(s.focus.is_focused(w));
    });
}

#[gpui::test]
fn branch_duplicate_undo_preserves_a_different_live_selection(cx: &mut gpui::TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("alt-3 home down right ctrl-d");
    cx.run_until_parked();
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .undo_depth()),
        1
    );
    cx.simulate_keystrokes("home ctrl-z");
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(!draft.is_dirty());
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "intake");
        assert!(
            s.canvas_controls.borrow()["node-intake"]
                .focus
                .is_focused(w)
        );
    });
}

#[gpui::test]
fn tracks_whether_keyboard_or_pointer_moved_focus(cx: &mut gpui::TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    let focus_source = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.draw(c).clear(c);
            let (focus, pointer) = studio.read(c).focus_seen.clone();
            assert_eq!(focus, w.focused(c));
            (focus.expect("a mounted control has focus"), pointer)
        })
    };
    let click_toggle = |cx: &mut gpui::VisualTestContext| {
        let place = cx.debug_bounds("toggle-properties").unwrap();
        cx.simulate_click(place.center(), Default::default());
    };
    click_toggle(cx);
    let (clicked, from_pointer) = focus_source(cx);
    assert!(from_pointer);
    cx.simulate_keystrokes("tab");
    let (tabbed, from_pointer) = focus_source(cx);
    assert!(!from_pointer && tabbed != clicked);
    click_toggle(cx);
    let (clicked_again, from_pointer) = focus_source(cx);
    assert!(from_pointer && clicked_again != tabbed);
}
