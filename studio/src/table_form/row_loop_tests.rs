//! The form of a loop over the rows of a table, for a new step and a saved one.
use super::*;

const NAMED: [&str; 2] = ["Item", "Due date"];

fn token(name: &str, at: usize) -> Value {
    json!({"table_id": "orders", "provider_id": "p", "schema_id": "s", "schema_revision": "r",
        "column_id": format!("column_p_000000000000000{at}:{name}")})
}

/// orders -> for each row, with a text for each of two columns. The step inside
/// uses the first one. The columns are known only from the loop itself.
fn saved(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, Locale::En);
    exit(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    let text = |id: &str| json!({"id": id, "name": id, "type": "Text", "scope": "local"});
    let wire = json!({"schema_version": 1, "workflow_id": "check", "name": "Check", "revision": 1,
    "resources": [], "subflows": [], "layout": {"positions": {}},
    "variables": [
        {"id": "orders", "name": "orders", "type": "DataTable", "scope": "input"},
        {"id": "names", "name": "names", "type": "List", "scope": "local"},
        text("row"), text("what"), text("when")],
    "body": [{"id": "split", "kind": "action", "action": "text.split", "version": 1,
        "inputs": {"text": {"kind": "literal", "value": {"type": "Text", "value": "a,b"}},
            "delimiter": {"kind": "literal", "value": {"type": "Text", "value": ","}}},
        "outputs": {"parts": "names"}}, {"id": "every", "kind": "for_each", "version": 2, "items": "orders", "item": "row",
        "cells": [{"column": token(NAMED[0], 1), "item": "what"},
            {"column": token(NAMED[1], 2), "item": "when"}],
        "body": [{"id": "log", "kind": "action", "action": "system.log", "version": 1,
            "inputs": {"message": {"kind": "variable", "id": "what"}}, "outputs": {}}]}]});
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("rows.lwflow");
    std::fs::write(&file, serde_json::to_vec(&wire).unwrap()).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.load_fixture(file, w, c);
        let status = s.status_text();
        let draft = s.document.editable_mut();
        let draft = draft.unwrap_or_else(|| panic!("an open workflow: {status:?}"));
        draft.selected = Some(Id::new("every").unwrap());
        w.focus(&s.focus, c);
    });
    settle(cx);
    (studio, cx)
}

/// The chosen loop: its table, the row number, and the columns by name.
fn chosen(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (String, Vec<String>) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::ForEach { items, cells, .. }) = draft.selected_node() else {
            panic!("a loop");
        };
        let variables = draft.document().variables();
        let name = |id: &Id| {
            let found = variables.iter().find(|one| one.id == *id);
            found.unwrap().name.clone()
        };
        let cells = cells.iter().map(|cell| name(&cell.item)).collect();
        (items.as_str().to_owned(), cells)
    })
}

fn undo_depth(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().editor().undo_depth()
    })
}

fn edit(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    settle(cx);
    assert!(cx.debug_bounds("table-form").is_some());
}

#[gpui::test]
fn a_table_that_is_ready_gives_the_steps_inside_its_columns(app: &mut TestAppContext) {
    app.update(crate::ui::init_studio_kit);
    for (locale, words) in [(Locale::En, "for each"), (Locale::Vi, "vòng lặp")] {
        let (studio, cx) = fixture(app, locale);
        define(cx);
        exit(cx);
        cx.simulate_resize(size(px(1440.), px(900.)));
        settle(cx);
        let before = undo_depth(&studio, cx);
        let locals = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let document = s.document.editable().unwrap().document();
                let locals = document.variables().iter();
                let locals = locals.filter(|one| one.scope == Scope::Local);
                locals.map(|one| one.id.clone()).collect::<Vec<_>>()
            })
        };
        let there = locals(cx);
        picker(cx);
        cx.simulate_input(words);
        settle(cx);
        studio.read_with(cx, |s, c| {
            let entries = s.picker.as_ref().unwrap().search_results(c);
            assert_eq!(entries[0].id, crate::catalog::LOOP_ID, "{words}");
        });
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(cx.debug_bounds("table-form").is_some());
        // Nothing here has a list to go through.
        assert!(cx.debug_bounds("rows-use-list").is_none());
        click(cx, "rows-column-1");
        assert_eq!(undo_depth(&studio, cx), before);
        click(cx, APPLY);
        settle(cx);
        assert!(presses::closed(cx));
        let (table, columns) = chosen(&studio, cx);
        assert_eq!((table.as_str(), columns), ("source", vec!["Alpha".into()]));
        assert_eq!(undo_depth(&studio, cx), before + 1);

        // The other column comes back with its own name.
        edit(&studio, cx);
        click(cx, "rows-all");
        click(cx, APPLY);
        settle(cx);
        assert_eq!(chosen(&studio, cx).1, ["Alpha", "Beta"]);
        assert_eq!(undo_depth(&studio, cx), before + 2);

        cx.simulate_keystrokes("ctrl-z ctrl-z");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let document = s.document.editable().unwrap().document();
            assert!(document.body().is_empty());
        });
        assert_eq!(locals(cx), there);
    }
}

#[gpui::test]
fn a_column_that_a_step_inside_uses_stays(app: &mut TestAppContext) {
    let (studio, cx) = saved(app);
    edit(&studio, cx);
    // Take out the column that the step inside logs.
    click(cx, "rows-column-0");
    click(cx, APPLY);
    assert!(problem(&studio, cx).is_some());
    assert_eq!(chosen(&studio, cx).1, ["what", "when"]);
    assert_eq!(undo_depth(&studio, cx), 0);
    // The other one can go.
    click(cx, "rows-column-0");
    click(cx, "rows-column-1");
    click(cx, APPLY);
    settle(cx);
    assert!(presses::closed(cx));
    assert_eq!(chosen(&studio, cx).1, ["what"]);
    assert_eq!(undo_depth(&studio, cx), 1);
}

#[gpui::test]
fn no_change_is_no_edit_and_a_list_is_one_press_away(app: &mut TestAppContext) {
    let (studio, cx) = saved(app);
    edit(&studio, cx);
    click(cx, APPLY);
    settle(cx);
    assert_eq!(undo_depth(&studio, cx), 0);
    assert_eq!(chosen(&studio, cx).1, ["what", "when"]);

    // A table whose columns are in use is what the next loop is for.
    click(cx, "rows-column-1");
    click(cx, APPLY);
    settle(cx);
    assert_eq!(undo_depth(&studio, cx), 1);
    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    picker(cx);
    cx.simulate_input("for each");
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("table-form").is_some());
    click(cx, "rows-use-list");
    settle(cx);
    assert!(cx.debug_bounds("table-form").is_none());
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().expect("the form for a list");
        assert!(matches!(picker.phase, crate::studio::Phase::Loop(_)));
    });
}

#[std::prelude::v1::test]
fn a_heading_with_a_line_break_is_a_name() {
    use super::super::row_loop::in_one_line;
    assert_eq!(in_one_line("Due\ndate"), "Due date");
    assert_eq!(in_one_line(" \r\n\t"), "");
}
