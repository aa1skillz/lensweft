use super::*;
use gpui::TestAppContext;

/// The Steps list with a chosen row so low that its menu has to open upward.
fn low_row(cx: &mut TestAppContext) -> (Entity<Studio>, &mut gpui::VisualTestContext, Id) {
    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(700.)));
    cx.simulate_keystrokes("alt-3");
    for _ in 0..12 {
        cx.simulate_keystrokes("ctrl-d");
        cx.run_until_parked();
    }
    let id = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.editor().undo_depth(), 12);
        d.selected.clone().unwrap()
    });
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
    }
    (studio, cx, id)
}

fn row(studio: &Entity<Studio>, cx: &gpui::VisualTestContext, id: &Id) -> CanvasControl {
    studio.read_with(cx, |s, _| {
        s.canvas_controls.borrow()[&format!("node-{}", id.as_str())].clone()
    })
}

/// Nothing is copied yet, so Paste cannot be used.
fn press_the_disabled_entry(cx: &mut gpui::VisualTestContext) {
    let entry = cx.debug_bounds(Cmd::PasteSteps.id()).expect("Paste");
    cx.simulate_click(entry.center(), Default::default());
}

#[gpui::test]
fn keyboard_menu_flips_above_step_and_restores_focus(cx: &mut TestAppContext) {
    let (studio, cx, id) = low_row(cx);
    let document = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
    for (locale, comfortable) in [(Locale::En, false), (Locale::Vi, true)] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.comfortable = comfortable;
            c.notify();
        });
        cx.run_until_parked();
        let step = row(&studio, cx, &id);
        cx.update(|w, c| w.focus(&step.focus, c));
        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        let (row, menu) = (step.bounds.get(), cx.debug_bounds("node-menu").unwrap());
        assert!(menu.bottom() <= row.top() + px(1.), "{menu:?} {row:?}");
        press_the_disabled_entry(cx);
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
        cx.simulate_keystrokes("end up");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu_items[s.node_menu_entries().len() - 2].is_focused(w));
        });
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu.is_none() && step.focus.is_focused(w));
            let d = s.document.editable().unwrap();
            assert_eq!(d.document(), &document);
            assert_eq!(d.editor().undo_depth(), 12);
        });
    }
}

#[gpui::test]
fn pointer_menu_flips_away_from_click_at_window_edge(cx: &mut TestAppContext) {
    let (studio, cx, id) = low_row(cx);
    let step = row(&studio, cx, &id);
    let row = step.bounds.get();
    let pos = point(row.right() - px(12.), row.center().y);
    cx.simulate_mouse_down(pos, MouseButton::Right, Default::default());
    cx.simulate_mouse_up(pos, MouseButton::Right, Default::default());
    cx.run_until_parked();
    press_the_disabled_entry(cx);
    assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
    cx.simulate_click(pos, Default::default());
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.menu.is_none() && step.focus.is_focused(w));
        let d = s.document.editable().unwrap();
        assert_eq!(d.editor().undo_depth(), 12);
        assert_eq!(d.selected.as_ref(), Some(&id));
    });
}

#[gpui::test]
fn compact_menus_follow_focus_and_report_availability(cx: &mut TestAppContext) {
    use serde_json::Value;

    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_accessibility_activation();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../crates/lensweft-editor/tests/fixtures/future.lwflow");
    let raw = std::fs::read(&path).unwrap();
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();

    for (locale, dark) in [
        (Locale::En, false),
        (Locale::Vi, false),
        (Locale::En, true),
        (Locale::Vi, true),
    ] {
        studio.update(cx, |s, c| {
            assert!(s.document.editable().is_none());
            s.locale = locale;
            s.apply_theme(dark, c);
            c.notify();
        });
        cx.simulate_resize(size(px(911.), px(512.)));
        cx.update(|w, c| w.focus(&studio.read(c).file_trigger.clone(), c));
        cx.simulate_keystrokes("enter end");
        // Resize while the tail is focused. This viewport is deliberately below the native minimum.
        let compact = size(px(320.), px(176.));
        cx.simulate_resize(compact);
        cx.run_until_parked();
        let assert_row_visible = |s: &Studio, row: usize| {
            let bounds = s.menu_scroll.bounds();
            let mut item = s.menu_scroll.bounds_for_item(row).unwrap();
            item.origin += s.menu_scroll.offset();
            assert!(
                bounds.left() >= px(0.) && bounds.right() <= compact.width,
                "{bounds:?}"
            );
            assert!(
                bounds.top() >= px(0.) && bounds.bottom() <= compact.height,
                "{bounds:?}"
            );
            assert!(
                item.top() >= bounds.top() && item.bottom() <= bounds.bottom(),
                "{locale:?} dark={dark}: {item:?} outside {bounds:?}"
            );
        };
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu_items[11].is_focused(w));
            assert!(s.menu_scroll.max_offset().y > px(0.));
            assert_row_visible(s, 11);
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let menu = nodes
                .values()
                .find(|n| {
                    n["aria"]["role"] == "Menu"
                        && n["aria"]["label"] == locale.label(shell_bar::WORKFLOW_MENU)
                })
                .unwrap();
            let item = |command: Cmd| {
                menu["children"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|id| &nodes[id.as_str().unwrap()]["aria"])
                    .find(|node| {
                        let name = menu_label(Menu::File, command);
                        let name = name.map(|name| locale.label(name));
                        node["label"] == name.unwrap_or(command.label(locale))
                    })
                    .unwrap()
            };
            let offered = item(Cmd::Open);
            let blocked = item(Cmd::SaveAs);
            let clicks = |item: &Value| {
                item["on_action"]
                    .as_array()
                    .is_some_and(|actions| actions.iter().any(|action| action == "Click"))
            };
            assert_eq!(offered["keyboard_shortcut"], "Control+O");
            assert!(clicks(offered));
            assert_eq!(blocked["description"], locale.label(Msg::WorkflowReadOnly));
            assert!(blocked["keyboard_shortcut"].is_null() && !clicks(blocked));
        });
        // Save as, from the last row.
        cx.simulate_keystrokes("up up up up up up enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu_items[5].is_focused(w));
            assert_row_visible(s, 5);
        });
        assert!(!cx.did_prompt_for_new_path());
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::File)));
        cx.simulate_keystrokes("home");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu_items[0].is_focused(w));
            assert_row_visible(s, 0);
        });
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu.is_none() && s.file_trigger.is_focused(w));
            assert_eq!(s.document.path(), Some(path.as_path()));
        });
    }
    assert_eq!(std::fs::read(path).unwrap(), raw);
}

/// A menu that is longer than its stops for the keyboard ended Studio.
#[gpui::test]
fn every_entry_of_the_file_menu_takes_the_keyboard(cx: &mut TestAppContext) {
    cx.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    for viewport in [size(px(1440.), px(900.)), size(px(640.), px(430.))] {
        cx.simulate_resize(viewport);
        studio.update_in(cx, |s, w, c| s.open_menu(Menu::File, w, c));
        cx.run_until_parked();
        let entries = studio.read_with(cx, |s, _| s.menu_entries(Menu::File).len());
        assert!((12..=MENU_ROOM).contains(&entries));
        for entry in 0..entries {
            cx.update(|w, c| assert!(studio.read(c).menu_items[entry].is_focused(w)));
            cx.simulate_keystrokes("down");
        }
        cx.simulate_keystrokes("escape");
    }
}
