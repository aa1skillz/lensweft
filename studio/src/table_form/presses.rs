//! What a person does in a table form, for the tests of other files.
use super::*;
use gpui::{Modifiers, VisualTestContext};
use std::time::Duration;

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
    }
}

fn form<R>(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&TableForm, &App) -> R,
) -> R {
    studio.read_with(cx, |s, c| {
        read(s.table_form().expect("the form is open"), c)
    })
}

/// Open the list of a field with the keyboard and take the row at this place.
pub(in crate::studio) fn choose(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    place: Open,
    row: usize,
) {
    let field = form(studio, cx, |form, _| form.field_focus(place).unwrap());
    cx.update(|w, c| w.focus(&field, c));
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(form(studio, cx, |form, _| form.open), Some(place));
    // The list opens on the row that is chosen now.
    cx.simulate_keystrokes("home");
    for _ in 0..row {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    cx.executor().advance_clock(Duration::from_millis(300));
    settle(cx);
    assert_eq!(form(studio, cx, |form, _| form.open), None);
}

/// Type a value in place of what a rule has there.
pub(in crate::studio) fn write(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    rule: usize,
    value: usize,
    text: &str,
) {
    let input = form(studio, cx, |form, c| {
        form.rules[rule].values[value].input.focus_handle(c)
    });
    cx.update(|w, c| w.focus(&input, c));
    settle(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    settle(cx);
}

/// The first rule of the form that is open: this column, a question by its
/// place in the list and a value.
pub(in crate::studio) fn first_rule(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    (column, question): (usize, usize),
    value: &str,
) {
    choose(studio, cx, Open::Rule(0, Part::Column), column);
    choose(studio, cx, Open::Rule(0, Part::Operator), question);
    write(studio, cx, 0, 0, value);
}

/// The name of the column in each rule, as the form shows it.
pub(in crate::studio) fn columns(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> Vec<String> {
    form(studio, cx, |form, _| {
        let named = |rule: &RuleRow| {
            let mut offered = form.columns.iter();
            let chosen = rule.column.as_ref()?;
            let live = offered.find(|column| column.reference.same_column(chosen));
            live.map(|column| column.caption.clone())
                .or(rule.missing.clone())
        };
        form.rules.iter().filter_map(named).collect()
    })
}

/// Turn the wheel until this control of the settings can be pressed.
fn bring(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Point<Pixels> {
    let at = cx.debug_bounds(selector).expect(selector);
    let Some(room) = cx.debug_bounds("table-form-settings") else {
        return at.center();
    };
    let inside = room.contains(&at.center());
    if inside || selector.starts_with("table-form-") {
        return at.center();
    }
    cx.simulate_event(gpui::ScrollEvent {
        position: room.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), room.center().y - at.center().y)),
        ..Default::default()
    });
    settle(cx);
    let at = cx.debug_bounds(selector).expect(selector).center();
    assert!(room.contains(&at), "{selector} comes into view");
    at
}

pub(in crate::studio) fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bring(cx, selector);
    cx.simulate_click(at, Modifiers::default());
    settle(cx);
}

/// What Apply answered, if it did not close the form.
pub(in crate::studio) fn apply(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> Option<&'static str> {
    press(cx, "table-form-apply");
    studio.read_with(cx, |s, _| {
        s.table_form()
            .and_then(|form| form.problem.as_ref())
            .map(|problem| problem.words)
    })
}
