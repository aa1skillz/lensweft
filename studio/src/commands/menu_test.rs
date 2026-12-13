use super::*;
use gpui::TestAppContext;

// The review step is the only action in its branch. A click in the first
// (disabled) row stays in the menu, whereas a backdrop click dismisses it.
fn first_row_above(bottom: Pixels) -> Pixels {
    let rows = Menu::Node.entries(true).len() as f32;
    bottom - px((rows - 0.5) * metrics::BUTTON)
}

#[gpui::test]
fn keyboard_menu_flips_above_step_and_restores_focus(cx: &mut TestAppContext) {
    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(512.)));
    cx.simulate_keystrokes("alt-3 alt-down alt-up");
    let (document, history) = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.editor().undo_depth(), 2);
        (d.document().clone(), d.editor().history_state())
    });
    for (locale, comfortable) in [(Locale::En, false), (Locale::Vi, true)] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.comfortable = comfortable;
            c.notify();
        });
        cx.run_until_parked();
        let step = studio.read_with(cx, |s, _| s.canvas_controls.borrow()["node-review"].clone());
        cx.update(|w, c| w.focus(&step.focus, c));
        cx.simulate_keystrokes("shift-f10");
        let row = step.bounds.get();
        assert!(row.bottom() <= px(512.), "{row:?}");
        let pos = point(row.left() + px(24.), first_row_above(row.top()));
        cx.simulate_click(pos, Default::default());
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
        cx.simulate_keystrokes("end up");
        cx.update(|w, c| assert!(studio.read(c).menu_items[2].is_focused(w)));
        cx.simulate_keystrokes("escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu.is_none() && step.focus.is_focused(w));
            let d = s.document.editable().unwrap();
            assert_eq!(d.document(), &document);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 2);
        });
    }
}

#[gpui::test]
fn pointer_menu_flips_away_from_click_at_window_edge(cx: &mut TestAppContext) {
    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(512.)));
    cx.simulate_keystrokes("alt-3");
    let pos = studio.read_with(cx, |s, _| {
        let row = s.canvas_controls.borrow()["node-review"].bounds.get();
        point(row.right() - px(12.), row.center().y)
    });
    cx.simulate_mouse_down(pos, MouseButton::Right, Default::default());
    cx.simulate_mouse_up(pos, MouseButton::Right, Default::default());
    let inside = point(pos.x - px(24.), first_row_above(pos.y));
    cx.simulate_click(inside, Default::default());
    assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
    cx.simulate_click(pos, Default::default());
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(
            s.menu.is_none()
                && s.canvas_controls.borrow()["node-review"]
                    .focus
                    .is_focused(w)
        );
        let d = s.document.editable().unwrap();
        assert_eq!(d.document(), Draft::sample().document());
        assert!(!d.is_dirty() && !d.editor().can_undo());
    });
}
