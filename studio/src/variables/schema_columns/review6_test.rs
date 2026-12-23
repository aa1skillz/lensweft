//! Review of "From file…": the answer of the dialog against what the user did
//! while it was open. The answer itself is given to the real settle step, so
//! no scoped read is needed.
use super::*;
use crate::catalog::Locale;
use gpui::{EntityInputHandler, TestAppContext, VisualTestContext, size};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::json;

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

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let hit = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(hit.center(), Modifiers::default());
    settle(cx);
}

/// The dialog of a table that Read CSV fills, with these columns staged.
fn dialog<'a>(
    app: &'a mut TestAppContext,
    columns: &[&str],
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    app.update(|c| {
        super::super::super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    let wire = json!({
        "schema_version":1,"workflow_id":"review6","name":"Names","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"raw","name":"raw","type":"DataTable","scope":"local"}],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"/a.csv"}}},
            "outputs":{"table":"raw"}}]
    });
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable fixture");
    };
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1024.), px(768.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        s.replace_document(
            crate::model::Document::Editable(Box::new(crate::model::Draft::new(draft))),
            "",
            w,
            c,
        );
        w.activate_window();
        s.open_variables(w, c);
    });
    settle(cx);
    click(cx, "define-columns-raw");
    for name in columns {
        click(cx, "schema-add");
        cx.simulate_input(name);
        settle(cx);
    }
    (studio, cx)
}

fn editor(studio: &Studio) -> &SchemaColumns {
    let form = studio.variables.as_ref().unwrap();
    form.schema_columns.as_ref().unwrap()
}

/// Press "From file…" and keep the ticket of the open system dialog.
fn ask(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Rc<()> {
    click(cx, "schema-from-file");
    studio.read_with(cx, |s, _| match &editor(s).from_file {
        FromFile::Opening(ticket) => Rc::clone(ticket),
        _ => panic!("the system dialog is open"),
    })
}

fn answer(studio: &Entity<Studio>, cx: &mut VisualTestContext, ticket: &Rc<()>, names: &[&str]) {
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    studio.update_in(cx, |s, w, c| {
        s.settle_header_file(ticket, Ok((names, PathBuf::from("/orders.csv"))), w, c);
    });
    settle(cx);
}

fn staged(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, c| {
        let rows = editor(s).rows.iter();
        rows.map(|row| row.caption.read(c).value().to_owned())
            .collect()
    })
}

/// Control: with nothing done in between, the answer is taken.
#[gpui::test]
fn an_untouched_dialog_takes_the_names(app: &mut TestAppContext) {
    let (studio, cx) = dialog(app, &["Old"]);
    let ticket = ask(&studio, cx);
    answer(&studio, cx, &ticket, &["Region", "Item"]);
    assert_eq!(staged(&studio, cx), ["Region", "Item"]);
}

/// Vietnamese is often typed through an input method. Text that it still marks
/// is typing too, and typing is meant to win over the answer.
#[gpui::test]
fn text_still_being_composed_is_not_replaced_by_the_answer(app: &mut TestAppContext) {
    let (studio, cx) = dialog(app, &["Old"]);
    let ticket = ask(&studio, cx);
    let caption = studio.read_with(cx, |s, _| editor(s).rows[0].caption.clone());
    cx.update(|w, c| {
        w.focus(&caption.focus_handle(c), c);
        caption.update(c, |input, c| {
            input.replace_and_mark_text_in_range(Some(0..3), "Việ", None, w, c);
        });
    });
    settle(cx);
    assert!(caption.read_with(cx, |input, _| input.is_composing()));
    answer(&studio, cx, &ticket, &["Region", "Item"]);
    assert_eq!(staged(&studio, cx), ["Việ"], "typing is kept");
}

/// Moving the focus is no edit, so the answer is taken. The focused row is then
/// gone, and the keyboard must still have a place in the dialog.
#[gpui::test]
fn the_keyboard_stays_in_the_dialog_when_the_focused_row_goes(app: &mut TestAppContext) {
    let (studio, cx) = dialog(app, &["Old"]);
    let ticket = ask(&studio, cx);
    for _ in 0..16 {
        cx.simulate_keystrokes("tab");
        settle(cx);
        if studio.update_in(cx, |s, w, _| editor(s).rows[0].row_focus.is_focused(w)) {
            break;
        }
    }
    assert!(
        studio.update_in(cx, |s, w, _| editor(s).rows[0].row_focus.is_focused(w)),
        "Tab reaches the row"
    );
    answer(&studio, cx, &ticket, &["Region", "Item"]);
    assert_eq!(staged(&studio, cx), ["Region", "Item"]);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(
        cx.debug_bounds("define-columns-dialog").is_none(),
        "Escape still closes the dialog"
    );
}

/// An answer belongs to the dialog that asked, not to the next one.
#[gpui::test]
fn a_late_answer_does_not_reach_a_reopened_dialog(app: &mut TestAppContext) {
    let (studio, cx) = dialog(app, &["Old"]);
    let ticket = ask(&studio, cx);
    click(cx, "schema-cancel");
    answer(&studio, cx, &ticket, &["Region"]);
    assert!(studio.read_with(cx, |s, _| s.tabular_metadata.is_none()));
    click(cx, "define-columns-raw");
    let _second = ask(&studio, cx);
    answer(&studio, cx, &ticket, &["Region"]);
    assert!(staged(&studio, cx).is_empty());
}

/// 512 columns are the limit of a definition; one more changes nothing.
#[gpui::test]
fn a_header_over_the_column_limit_leaves_the_list_alone(app: &mut TestAppContext) {
    let (studio, cx) = dialog(app, &["Old"]);
    let names: Vec<_> = (0..=MAX_SESSION_SCHEMA_COLUMNS)
        .map(|index| format!("c{index}"))
        .collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let ticket = ask(&studio, cx);
    answer(&studio, cx, &ticket, &names);
    assert_eq!(staged(&studio, cx), ["Old"]);
    let ticket = ask(&studio, cx);
    answer(&studio, cx, &ticket, &names[1..]);
    assert_eq!(staged(&studio, cx).len(), MAX_SESSION_SCHEMA_COLUMNS);
}
