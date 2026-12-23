/// Review of the edit of a reopened table step. The fixtures are those of
/// `edit_saved_tables_test.rs`.
const NOT_A_FILE: Msg = Msg::Source("not from a file", "không phải từ tệp");

fn choose_step(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &str) {
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new(step).unwrap());
        c.notify();
    });
    settle(cx);
}

/// Give the column at `index` of the open definition another name.
fn rename(cx: &mut VisualTestContext, index: &'static str, name: &str) {
    click(cx, index);
    keys(cx, "enter");
    keys(cx, "ctrl-a");
    cx.simulate_input(name);
    settle(cx);
}

/// Every kind of step names each column it lost and stages nothing.
#[gpui::test]
fn each_kind_names_every_lost_column_and_stages_nothing(app: &mut TestAppContext) {
    use crate::studio::tabular_authoring::saved::{MISSING, RESELECT};
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    for (locale, dark, bounds) in [
        (Locale::En, false, (1440., 900.)),
        (Locale::Vi, true, (640., 430.)),
    ] {
        for kind in [
            "data.filter",
            "data.validate",
            "data.sort",
            "data.group",
            "data.deduplicate",
            "data.join",
        ] {
            let mut wire = saved_flow(kind);
            if kind == "data.join" {
                // In reach without scrolling in the small window.
                wire["variables"].as_array_mut().unwrap().swap(1, 4);
            }
            save_flow(&file, &wire);
            let (studio, cx) = reopen(app, &file, (locale, dark));
            resize(cx, bounds);
            open_columns(&studio, cx, "define-columns-raw");
            rename(cx, "schema-column-0", "Zone");
            click(cx, "schema-apply");
            let mut lost = vec!["Region"];
            if kind == "data.join" {
                keys(cx, "escape");
                open_columns(&studio, cx, "define-columns-places");
                // Its other step comes first: Code, then Name.
                rename(cx, "schema-column-1", "Title");
                click(cx, "schema-apply");
                lost.push("Name");
            }
            keys(cx, "escape");
            let before = bytes(&studio, cx);
            open_form(&studio, cx, true);
            let submit = edit_of(kind).submit;
            if kind == "data.join" {
                click(cx, submit); // Check with two empty tables.
            }
            for name in lost {
                let told = format!("{}: {name}", locale.label(MISSING));
                assert!(says(cx, &told), "{kind}: {told}");
            }
            assert!(says(cx, locale.label(RESELECT)), "{kind}");
            for _ in 0..2 {
                click(cx, submit);
                assert!(says(cx, locale.label(RESELECT)), "{kind}: Stage refuses");
            }
            assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
            assert_eq!(bytes(&studio, cx), before, "{kind}");
        }
    }
}

/// Undo of a definition restores the names of the workflow, and with them the
/// fact that no file was read.
#[gpui::test]
fn undo_of_a_definition_tells_again_that_no_file_was_read(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    save_flow(&file, &saved_flow("data.sort"));
    let (studio, cx) = reopen(app, &file, (Locale::En, false));
    open_form(&studio, cx, true);
    assert!(cx.debug_bounds("columns-from-workflow").is_some());
    keys(cx, "escape");
    open_columns(&studio, cx, "define-columns-raw");
    click(cx, "schema-add");
    cx.simulate_input("Price");
    settle(cx);
    click(cx, "schema-apply");
    assert_eq!(names(&defined(&studio, cx)), ["Region", "Item", "Price"]);
    click(cx, "define-columns-raw");
    click(cx, "schema-undo");
    assert_eq!(names(&defined(&studio, cx)), ["Region", "Item"]);
    keys(cx, "escape");
    open_form(&studio, cx, true);
    assert!(
        cx.debug_bounds("columns-from-workflow").is_some(),
        "the same recalled names as before, now without their source"
    );
}

/// The columns of a Group result come from the workflow as well. Looking at
/// the form must not change what Properties says about them.
#[gpui::test]
fn a_step_on_a_grouped_table_tells_the_source_of_its_names(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    let mut wire = saved_flow("data.group");
    let mut group = saved_step("data.group");
    group["id"] = json!("grouping");
    group["outputs"] = json!({"table":"rest"});
    wire["body"][1] = group;
    wire["body"][2] = sort_step("step", "rest", &[(12, "Region")], "result");
    save_flow(&file, &wire);
    let (studio, cx) = reopen(app, &file, (Locale::En, false));
    resize(cx, (1440., 900.));
    if cx.debug_bounds("properties-scroll").is_none() {
        keys(cx, "ctrl-alt-b");
    }
    assert!(
        says(cx, Locale::En.label(NOT_A_FILE)),
        "Properties before the form"
    );
    open_form(&studio, cx, true);
    assert!(says(cx, "1. 1 · Region"), "the saved key is shown");
    let form = says(cx, Locale::En.label(NOT_A_FILE));
    keys(cx, "escape");
    let after = says(cx, Locale::En.label(NOT_A_FILE));
    assert_eq!(
        (form, after),
        (true, true),
        "(form, Properties after Cancel)"
    );
}

/// Both branches of a condition write one table. The step that reads it still
/// has the column that it was saved with.
#[gpui::test]
fn a_step_after_two_branches_shows_its_saved_column(app: &mut TestAppContext) {
    use crate::studio::tabular_authoring::saved::MISSING;
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    let mut wire = saved_flow("data.filter");
    let branch = |id: &str| {
        let mut filter = saved_step("data.filter");
        filter["id"] = json!(id);
        filter["outputs"] = json!({"table":"rest"});
        filter
    };
    wire["body"][1] = json!({"kind":"if","id":"either",
        "condition":value("Boolean", json!(true)),
        "then":[branch("yes")],"else":[branch("no")]});
    wire["body"][2] = sort_step("step", "rest", &[(8, "Item")], "result");
    save_flow(&file, &wire);
    let (studio, cx) = reopen(app, &file, (Locale::En, false));
    resize(cx, (1440., 900.));
    open_form(&studio, cx, true);
    let missing = format!("{}: Item", Locale::En.label(MISSING));
    assert!(!says(cx, &missing), "the workflow itself names Item");
}

/// Two workflow Inputs. Opening and leaving the form of one step must not
/// decide whether another step can be edited.
#[gpui::test]
fn a_look_at_one_step_does_not_block_a_step_on_another_input(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    let tables = json!([
        table("raw", "input"),
        table("places", "input"),
        table("aside", "local"),
        table("result", "output")
    ]);
    let body = json!([
        sort_step("first", "raw", &[(3, "Region")], "aside"),
        // Saved without its name, so the user defines this table.
        sort_step("step", "places", &[(9, "")], "result")
    ]);
    save_flow(&file, &flow(tables, body));
    for look in [false, true] {
        let (studio, cx) = reopen(app, &file, (Locale::En, false));
        resize(cx, (1440., 900.));
        if look {
            choose_step(&studio, cx, "first");
            open_form(&studio, cx, true);
            keys(cx, "escape");
            choose_step(&studio, cx, "step");
        }
        studio.update_in(cx, |s, w, c| {
            s.open_variables(w, c);
        });
        settle(cx);
        keys(cx, "alt-i");
        click(cx, "define-columns-places");
        click(cx, "schema-add");
        cx.simulate_input("Name");
        settle(cx);
        click(cx, "schema-apply");
        keys(cx, "escape");
        if cx.debug_bounds("properties-scroll").is_none() {
            keys(cx, "ctrl-alt-b");
        }
        click(cx, "saved-table-edit");
        assert!(
            studio.read_with(cx, |s, _| s
                .picker
                .as_ref()
                .is_some_and(|p| p.sort.is_some())),
            "the form opens; looked at the other step first: {look}"
        );
    }
}

/// The form neither takes part in Undo nor survives it.
#[gpui::test]
fn undo_with_an_open_form_never_applies_the_old_form(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    save_flow(&file, &saved_flow("data.sort"));
    let (studio, cx) = reopen(app, &file, (Locale::En, false));
    resize(cx, (1440., 900.));
    open_form(&studio, cx, true);
    for control in [
        "sort-picker-direction",
        "sort-picker-submit",
        "sort-picker-submit",
    ] {
        click(cx, control);
    }
    let applied = bytes(&studio, cx);
    open_form(&studio, cx, true);
    click(cx, "sort-picker-direction");
    keys(cx, "ctrl-z");
    assert_eq!(bytes(&studio, cx), applied, "the form keeps the keyboard");
    // The step goes away under the form.
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("after").unwrap());
        c.notify();
    });
    settle(cx);
    for _ in 0..2 {
        if cx.debug_bounds("sort-picker-submit").is_some() {
            click(cx, "sort-picker-submit");
        }
    }
    assert_eq!(bytes(&studio, cx), applied, "a stale form changes nothing");
}

/// The answer of a dialog that was opened for another workflow goes nowhere,
/// and the button works again after it.
#[gpui::test]
fn a_file_dialog_of_an_earlier_workflow_ends_the_wait_and_fills_nothing(app: &mut TestAppContext) {
    let read = || read_step("read", literal(std::path::Path::new("/a.csv")), "raw");
    let (studio, cx) = mount_read(app, read(), Locale::En, false);
    open_columns(&studio, cx, "define-columns-raw");
    click(cx, "schema-from-file");
    click(cx, "schema-cancel");
    keys(cx, "escape");
    let variables = json!([table("raw", "local"), table("plain", "input")]);
    let mut wire = flow(variables, json!([read()]));
    wire["workflow_id"] = json!("another");
    let OpenedWorkflow::Editable(next) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable fixture");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::new(next))), "", w, c);
        w.focus(&s.focus, c);
        c.notify();
    });
    settle(cx);
    open_columns(&studio, cx, "define-columns-raw");
    click(cx, "schema-from-file");
    assert!(says(cx, "The earlier file dialog is still open."));
    // Whatever the read gives, names or a refusal, this dialog did not ask.
    answer(cx, std::path::Path::new("/a.csv"));
    assert!(!cx.did_prompt_for_paths());
    assert!(cx.debug_bounds("schema-from-file-state").is_none());
    assert!(cx.debug_bounds("schema-column-0").is_none());
    click(cx, "schema-from-file");
    assert!(cx.did_prompt_for_paths(), "the button works again");
    cx.simulate_path_prompt_response(|_| None);
    settle(cx);
    assert!(cx.debug_bounds("schema-from-file-state").is_none());
}

/// "Define columns" shows the names of the workflow. Who accepts them with
/// Apply can add a step on this table.
#[gpui::test]
fn accepting_the_recalled_names_makes_them_known(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    save_flow(&file, &saved_flow("data.sort"));
    for add in [true, false] {
        let (studio, cx) = reopen(app, &file, (Locale::En, false));
        resize(cx, (1440., 900.));
        open_columns(&studio, cx, "define-columns-raw");
        assert_eq!(names(&defined(&studio, cx)), ["Region", "Item"]);
        if add {
            click(cx, "schema-add");
            cx.simulate_input("Price");
            settle(cx);
        }
        click(cx, "schema-apply");
        keys(cx, "escape");
        studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
        settle(cx);
        keys(cx, "a");
        cx.simulate_input("data.sort");
        settle(cx);
        assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
        assert!(
            cx.debug_bounds("picker-sort-authorized").is_some(),
            "Apply was pressed, but the columns are unknown; one was added: {add}"
        );
    }
}

/// Two branches write the table, and only its reader names Item. Dropping the
/// key and applying is an ordinary edit: the column can be chosen again.
#[gpui::test]
fn a_dropped_key_can_be_added_again_after_apply(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    for branches in [false, true] {
        let mut wire = saved_flow("data.filter");
        let branch = |id: &str| {
            let mut filter = saved_step("data.filter");
            filter["id"] = json!(id);
            filter["outputs"] = json!({"table":"rest"});
            filter
        };
        wire["body"][1] = if branches {
            json!({"kind":"if","id":"either",
                "condition":value("Boolean", json!(true)),
                "then":[branch("yes")],"else":[branch("no")]})
        } else {
            branch("yes")
        };
        let keys_of_step = [(7, "Region"), (8, "Item")];
        wire["body"][2] = sort_step("step", "rest", &keys_of_step, "result");
        save_flow(&file, &wire);
        let (studio, cx) = reopen(app, &file, (Locale::En, false));
        resize(cx, (1440., 900.));
        open_form(&studio, cx, true);
        for control in [
            "sort-picker-remove-key",
            "sort-picker-submit",
            "sort-picker-submit",
        ] {
            click(cx, control);
        }
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()), "applied");
        open_form(&studio, cx, true);
        click(cx, "sort-picker-column");
        assert!(
            says(cx, "2 · Item"),
            "Item is no longer offered; two branches: {branches}"
        );
    }
}

/// The user defines the tables that both branches read. "Edit table step" of
/// the step after them must not lead back to "define the columns first".
#[gpui::test]
fn a_step_after_two_defined_branches_still_opens(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    let tables = json!([
        table("raw", "input"),
        table("places", "input"),
        table("rest", "local"),
        table("result", "output")
    ]);
    let body = json!([
        {"kind":"if","id":"either","condition":value("Boolean", json!(true)),
            "then":[sort_step("yes", "raw", &[(3, "Region")], "rest")],
            "else":[sort_step("no", "places", &[(4, "Name")], "rest")]},
        sort_step("step", "rest", &[(8, "Item")], "result")
    ]);
    save_flow(&file, &flow(tables, body));
    let (studio, cx) = reopen(app, &file, (Locale::En, false));
    resize(cx, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.open_variables(w, c));
    settle(cx);
    keys(cx, "alt-i");
    for table in ["define-columns-raw", "define-columns-places"] {
        click(cx, table);
        click(cx, "schema-add");
        cx.simulate_input("Item");
        settle(cx);
        click(cx, "schema-apply");
    }
    keys(cx, "escape");
    if cx.debug_bounds("properties-scroll").is_none() {
        keys(cx, "ctrl-alt-b");
    }
    click(cx, "saved-table-edit");
    assert!(
        studio.read_with(cx, |s, _| s
            .picker
            .as_ref()
            .is_some_and(|p| p.sort.is_some())),
        "the button is offered but the form does not open"
    );
}

/// Cancel drops what the form recalled, never what the user defined.
#[gpui::test]
fn cancel_keeps_the_columns_that_the_user_defined(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    for kind in ["data.sort", "data.join"] {
        save_flow(&file, &saved_flow(kind));
        let (studio, cx) = reopen(app, &file, (Locale::En, false));
        resize(cx, (1440., 900.));
        open_form(&studio, cx, true);
        keys(cx, "escape");
        open_columns(&studio, cx, "define-columns-raw");
        click(cx, "schema-add");
        cx.simulate_input("Price");
        settle(cx);
        click(cx, "schema-apply");
        keys(cx, "escape");
        let mine = defined(&studio, cx);
        assert_eq!(names(&mine), ["Region", "Item", "Price"]);
        for _ in 0..2 {
            open_form(&studio, cx, true);
            keys(cx, "escape");
            open_columns(&studio, cx, "define-columns-raw");
            click(cx, "schema-cancel");
            keys(cx, "escape");
            assert_eq!(defined(&studio, cx), mine, "{kind}");
        }
        assert!(!studio.read_with(cx, |s, _| s.run_columns().is_empty()));
    }
}
