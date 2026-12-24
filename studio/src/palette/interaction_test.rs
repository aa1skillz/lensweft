use super::*;
use crate::catalog::Locale;
use gpui::{Bounds, EntityInputHandler, Pixels, TestAppContext, VisualTestContext, point, size};

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        super::super::bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.run_until_parked();
    (studio, cx)
}

// ScrollHandle records unscrolled bounds in every profile. GPUI's debug
// selectors are unavailable in Windows CI's release-profile test run.
fn active_bounds(p: &Palette) -> Bounds<Pixels> {
    let mut row = p.scroll.bounds_for_item(p.selected).unwrap();
    row.origin += p.scroll.offset();
    row
}

fn assert_empty(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.read_with(cx, |s, c| {
        let p = s.palette.as_ref().unwrap();
        assert!(s.matching_commands(p, c).is_empty());
        assert_eq!(p.selected, 0);
    });
    #[cfg(debug_assertions)]
    {
        assert!(cx.debug_bounds("command-empty").is_some());
        assert!(cx.debug_bounds("command-active").is_none());
    }
}

#[gpui::test]
fn palette_fits_short_windows_and_tracks_selection(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for (locale, dark, comfortable) in [
        (Locale::En, false, false),
        (Locale::Vi, true, true),
        (Locale::En, true, true),
        (Locale::Vi, false, false),
    ] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.comfortable = comfortable;
            s.apply_theme(dark, c);
            c.notify();
        });
        cx.simulate_resize(size(px(911.), px(512.)));
        cx.update(|w, c| w.focus(&studio.read(c).search_trigger.clone(), c));
        cx.simulate_keystrokes("ctrl-k up");
        // Last two cases deliberately stress the overlay below the native minimum.
        for (width, height) in [
            (911., 512.),
            (800., 460.),
            (640., 430.),
            (352., 320.),
            (320., 240.),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let (list, row) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.palette.as_ref().unwrap();
                assert!(p.input.focus_handle(c).is_focused(w));
                assert_eq!(p.selected + 1, s.matching_commands(p, c).len());
                let row = active_bounds(p);
                assert_eq!(row.size.height, px(s.row_height()));
                (p.scroll.bounds(), row)
            });
            let margin = px(metrics::SPACE_12);
            assert!(list.left() >= margin && list.right() <= px(width) - margin);
            assert!(list.top() >= margin && list.bottom() <= px(height) - margin);
            assert!(row.top() >= list.top() && row.bottom() <= list.bottom());
            #[cfg(debug_assertions)]
            {
                let dialog = cx.debug_bounds("command-palette").unwrap();
                let input = cx.debug_bounds("command-search").unwrap();
                let hints = cx.debug_bounds("command-guidance").unwrap();
                assert_eq!(cx.debug_bounds("command-results"), Some(list));
                assert_eq!(cx.debug_bounds("command-active"), Some(row));
                eprintln!(
                    "{locale:?} dark={dark} {width}x{height}: dialog={dialog:?} list={list:?} row={row:?}"
                );
                assert!(dialog.left() >= margin && dialog.right() <= px(width) - margin);
                assert!(dialog.top() >= margin && dialog.bottom() <= px(height) - margin);
                assert!(input.top() >= dialog.top() && input.bottom() <= list.top());
                assert!(hints.top() >= list.bottom() && hints.bottom() <= dialog.bottom());
            }
        }
        cx.simulate_keystrokes("down escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.palette.is_none());
            // The bar has no room for Search here, so keys go to the workspace.
            assert!(!s.search_trigger.is_rendered(w) && s.focus.is_focused(w));
        });
    }
}

#[gpui::test]
fn selected_command_exposes_position_shortcut_and_localized_name(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        c.notify();
    });
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("file.");
    cx.simulate_keystrokes("down down");
    cx.run_until_parked();
    let tree: serde_json::Value = cx.update(|w, c| {
        let s = studio.read(c);
        assert!(
            s.palette
                .as_ref()
                .unwrap()
                .input
                .focus_handle(c)
                .is_focused(w)
        );
        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap()
    });
    let nodes = tree["nodes"].as_object().unwrap();
    let list = nodes
        .values()
        .find(|node| node["aria"]["role"] == "ListBox" && node["aria"]["label"] == "Lệnh")
        .unwrap();
    // New, Open, Save and Save as.
    assert_eq!(list["aria"]["size_of_set"], 4);
    let items = list["children"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    for (index, id) in items.iter().enumerate() {
        let option = &nodes[id.as_str().unwrap()]["aria"];
        assert_eq!(option["role"], "ListBoxOption");
        assert_eq!(option["position_in_set"], index);
        assert_eq!(option["selected"], index == 2);
        if index == 2 {
            assert_eq!(option["label"], "Lưu quy trình");
            assert_eq!(option["description"], "Ctrl+S");
        }
    }
}

#[gpui::test]
fn empty_search_composition_and_backdrop_cannot_dispatch(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let document = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("no-such-command");
    cx.simulate_keystrokes("down enter");
    assert_empty(&studio, cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.update(|w, c| {
        let input = studio.read(c).palette.as_ref().unwrap().input.clone();
        input.update(c, |edit, c| {
            edit.replace_and_mark_text_in_range(None, "giao diện", None, w, c)
        });
    });
    cx.run_until_parked();
    let active = studio.read_with(cx, |s, _| active_bounds(s.palette.as_ref().unwrap()));
    cx.simulate_keystrokes("down enter escape");
    cx.simulate_click(active.center(), Default::default());
    cx.simulate_click(point(px(8.), px(8.)), Default::default());
    cx.update(|w, c| {
        let s = studio.read(c);
        let p = s.palette.as_ref().unwrap();
        assert!(p.composing(c) && p.input.focus_handle(c).is_focused(w));
        assert_eq!(p.selected, 0);
        assert_eq!(p.input.read(c).value(), "giao diện");
        assert!(s.settings.is_none());
        let input = p.input.clone();
        input.update(c, |edit, c| edit.unmark_text(w, c));
    });
    cx.simulate_click(point(px(8.), px(8.)), Default::default());
    studio.read_with(cx, |s, _| {
        assert!(s.palette.is_none() && s.settings.is_none() && s.menu.is_none());
        assert_eq!(s.document.editable().unwrap().document(), &document);
    });
}

#[gpui::test]
fn pointer_chooses_the_filtered_command_after_an_empty_query(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("zzzzz");
    assert_empty(&studio, cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("giao dien");
    let active = studio.read_with(cx, |s, _| active_bounds(s.palette.as_ref().unwrap()));
    cx.simulate_click(active.center(), Default::default());
    studio.read_with(cx, |s, _| {
        assert!(s.palette.is_none() && s.settings.is_some());
        assert!(!s.document.editable().unwrap().editor().can_undo());
    });
}
