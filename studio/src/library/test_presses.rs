//! What a person does in the Actions panel, for the tests that need it.
use super::*;
use gpui::VisualTestContext;

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, c| {
        w.simulate_next_frame(c);
        w.refresh();
        w.draw(c).clear(c);
    });
    cx.run_until_parked();
}

/// Two presses in one place, as an action is added with the pointer.
pub(in crate::studio) fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
    }
}

/// Open the filter menu, go to its last row and press it.
pub(in crate::studio) fn toggle_every_action(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let on = studio.read_with(cx, |s, _| s.library_show_all);
    cx.update(|w, c| w.focus(&studio.read(c).library_families.filter.clone(), c));
    settle(cx);
    for key in ["enter", "end", "enter"] {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    }
    // Let the stock menu finish its exit before the next pointer press.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    settle(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert_eq!(s.library_show_all, !on);
        assert!(!s.library_families.menu_open);
        assert!(s.library_search.focus_handle(c).is_focused(w));
    });
}
