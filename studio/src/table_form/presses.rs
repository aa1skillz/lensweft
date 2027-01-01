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

/// Choose what the first rule asks about.
pub(in crate::studio) fn choose_subject(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    row: usize,
) {
    choose(studio, cx, Open::Rule(0, Part::Column), row);
}

pub(in crate::studio) fn sort_direction(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    row: usize,
) {
    choose(studio, cx, Open::Option(0), row);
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
        let rules = match &form.kind {
            Kind::If(condition) => condition.rule_values(rule),
            _ => &form.filter().unwrap().rules[rule].values,
        };
        rules[value].input.focus_handle(c)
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

/// The name of the column in each rule, or of the two columns in each pair, as
/// the form shows them.
pub(in crate::studio) fn columns(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> Vec<String> {
    let named = |offered: &[Column], chosen: Option<&ColumnRef>, missing: &Option<String>| {
        let live = Column::find(offered, chosen).map(|at| offered[at].caption.clone());
        live.or(missing.clone()).unwrap_or_default()
    };
    form(studio, cx, |form, _| match &form.kind {
        Kind::Read(_)
        | Kind::Compose(_)
        | Kind::Formula(_)
        | Kind::Script(_)
        | Kind::If(_)
        | Kind::Rows(_) => Vec::new(),
        Kind::Filter(filter) => {
            let rules = filter.rules.iter();
            let names = rules.map(|rule| {
                named(
                    &filter.table.columns,
                    rule.chosen.column.as_ref(),
                    &rule.chosen.missing,
                )
            });
            names.collect()
        }
        Kind::Sort(sort) => {
            let keys = sort.keys.iter().map(|row| &row.chosen);
            let names =
                keys.map(|one| named(&sort.table.columns, one.column.as_ref(), &one.missing));
            names.collect()
        }
        Kind::Group(group) => {
            let keys = group.keys.iter().map(|row| &row.chosen);
            let names =
                keys.map(|one| named(&group.table.columns, one.column.as_ref(), &one.missing));
            names.collect()
        }
        Kind::Shape(shape) => {
            let pieces = shape.items.iter().flat_map(|row| row.what.pieces());
            let names = pieces.map(|piece| {
                let chosen = &piece.chosen;
                named(
                    &shape.table.columns,
                    chosen.column.as_ref(),
                    &chosen.missing,
                )
            });
            names.collect()
        }
        Kind::Join(join) => {
            let pair = |pair: &join::PairRow| {
                let names = [0, 1].map(|side| {
                    let chosen = pair.columns[side].as_ref();
                    named(&join.sides[side].columns, chosen, &pair.missing[side])
                });
                names.join(" = ")
            };
            join.pairs.iter().map(pair).collect()
        }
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
        // Beside the fields, which could take the wheel for themselves.
        position: gpui::point(room.left() + px(4.), room.center().y),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), room.center().y - at.center().y)),
        ..Default::default()
    });
    settle(cx);
    let at = cx.debug_bounds(selector).expect(selector).center();
    assert!(room.contains(&at), "{selector} comes into view");
    at
}

/// No form is open, or only the one that shows what the chosen step says.
pub(in crate::studio) fn closed(cx: &mut VisualTestContext) -> bool {
    let studio = cx.update(|w, _| w.root::<Studio>().flatten());
    studio
        .expect("Studio window")
        .read_with(cx, |s, c| s.no_open_form() && !s.form_waits(c))
}

pub(in crate::studio) fn press(cx: &mut VisualTestContext, selector: &'static str) {
    // There is nothing to apply while the form says what the step says.
    if selector == "table-form-apply" && cx.debug_bounds(selector).is_none() {
        assert!(closed(cx));
        return;
    }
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
    studio.read_with(cx, |s, _| refused(s))
}

/// The words that say why the last Apply did nothing.
pub(in crate::studio) fn refused(studio: &Studio) -> Option<&'static str> {
    let form = studio.table_form()?;
    Some(form.problem.as_ref()?.words)
}

/// The place of a column in the list of the first or the second table.
pub(in crate::studio) fn offered(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    side: usize,
    name: &str,
) -> usize {
    form(studio, cx, |form, _| {
        let mut columns = form.join().unwrap().sides[side].columns.iter();
        columns.position(|column| column.caption == name).unwrap()
    })
}

/// The columns that a list of the form offers, for a step with one table.
pub(in crate::studio) fn all_columns(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> Vec<String> {
    form(studio, cx, |form, _| {
        let table = form.kind.one_table().expect("one table comes in");
        table
            .columns
            .iter()
            .map(|column| column.caption.clone())
            .collect()
    })
}

/// The first column of a new Sort or Group, and its result in a table that is there.
pub(in crate::studio) fn first_key(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    column: usize,
    result: usize,
) {
    choose(studio, cx, Open::Rule(0, Part::Column), column);
    choose(studio, cx, Open::Result(0), result);
}

/// Type a name for the column of this calculation.
pub(in crate::studio) fn name_work(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    at: usize,
    name: &str,
) {
    let input = form(studio, cx, |form, c| {
        let Kind::Group(group) = &form.kind else {
            panic!("a Group is open")
        };
        group.works[at].name.input.focus_handle(c)
    });
    cx.update(|w, c| w.focus(&input, c));
    settle(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(name);
    settle(cx);
}

/// The program takes back the right to use the columns of this form.
pub(in crate::studio) fn revoke(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update(cx, |s, c| {
        let form = s.picker.as_ref().and_then(|p| p.table_form.as_ref());
        let visit = &form.unwrap().kind.one_table().unwrap().visit;
        let known = &mut s.tabular_metadata.as_mut().unwrap().attachment;
        known.revoke_typed_table_visit(visit);
        c.notify();
    });
}

/// A path that is whole on this system, for a file that nobody opens.
pub(in crate::studio) const SOME_FILE: &str = if cfg!(windows) { "C:\\x" } else { "/x" };

/// Keep a preview in flight while the user changes a source.
pub(in crate::studio) fn delay_preview(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update(cx, |s, _| {
        let form = s.picker.as_mut().unwrap().table_form.as_mut().unwrap();
        form.preview.hold = Duration::from_secs(2);
    });
}

/// Stop the preview when the comparison step starts.
pub(in crate::studio) fn stop_preview_after_reads(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) {
    studio.update(cx, |s, _| {
        let form = s.picker.as_mut().unwrap().table_form.as_mut().unwrap();
        form.preview.stop_after_reads = true;
    });
}
