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
            for name in lost {
                let told = format!("{name}, {}", locale.label(MISSING));
                assert!(says(cx, &told), "{kind}: {told}");
            }
            if has_rows_beside(kind) {
                // There is nothing to apply before a column is chosen.
                assert!(cx.debug_bounds("table-form-apply").is_none(), "{kind}");
            } else {
                assert!(says(cx, locale.label(RESELECT)), "{kind}");
                assert!(cx.debug_bounds(submit).is_none(), "{kind}");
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
    let shown = presses::columns(&studio, cx);
    assert_eq!(shown, ["Region"], "the saved key is shown");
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
    let missing = format!("Item, {}", Locale::En.label(MISSING));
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
                .is_some_and(|p| p.table_form.is_some())),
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
    presses::sort_direction(&studio, cx, 1);
    assert_eq!(presses::apply(&studio, cx), None);
    let applied = bytes(&studio, cx);
    open_form(&studio, cx, true);
    presses::sort_direction(&studio, cx, 0);
    keys(cx, "ctrl-z");
    assert_eq!(bytes(&studio, cx), applied, "the form keeps the keyboard");
    // The step goes away under the form.
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("after").unwrap());
        c.notify();
    });
    settle(cx);
    for _ in 0..2 {
        if cx.debug_bounds("table-form-apply").is_some() {
            click(cx, "table-form-apply");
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
        presses::press(cx, "sort-1-remove");
        assert_eq!(presses::apply(&studio, cx), None);
        assert!(studio.read_with(cx, |s, _| s.no_open_form()), "applied");
        open_form(&studio, cx, true);
        assert_eq!(
            presses::all_columns(&studio, cx),
            ["Region", "Item"],
            "both are offered; two branches: {branches}"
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
            .is_some_and(|p| p.table_form.is_some())),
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

/// Every kind of step, after the user accepted the names of the workflow: the
/// form still opens with the saved choice, says no longer that the names are
/// only those of the workflow, and a new step can follow.
#[gpui::test]
fn every_kind_opens_and_can_be_followed_after_accepting_the_names(app: &mut TestAppContext) {
    use crate::studio::tabular_authoring::saved::MISSING;
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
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
            // In reach without scrolling.
            wire["variables"].as_array_mut().unwrap().swap(1, 4);
        }
        save_flow(&file, &wire);
        let (studio, cx) = reopen(app, &file, (Locale::En, false));
        resize(cx, (1440., 900.));
        let opened = bytes(&studio, cx);
        let mut tables = vec!["define-columns-raw"];
        if kind == "data.join" {
            tables.push("define-columns-places");
        }
        for table in tables {
            open_columns(&studio, cx, table);
            click(cx, "schema-apply");
            keys(cx, "escape");
        }
        assert_eq!(bytes(&studio, cx), opened, "{kind}: no workflow edit");
        for _ in 0..2 {
            open_form(&studio, cx, true);
            assert!(shows(&studio, cx, kind, false), "{kind}");
            assert!(!says(cx, Locale::En.label(MISSING)), "{kind}");
            let form = says(cx, Locale::En.label(NOT_A_FILE));
            keys(cx, "escape");
            let properties = says(cx, Locale::En.label(NOT_A_FILE));
            assert_eq!((form, properties), (false, false), "{kind}");
        }
        studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
        settle(cx);
        offer(cx, "data.sort", "picker-sort-authorized");
        presses::first_key(&studio, cx, 0, 0);
        assert_eq!(presses::apply(&studio, cx), None);
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form(), "{kind}: the new step is added");
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 1);
        });
    }
}

/// Apply without a change says that the table has these columns and no other.
/// A step behind two branches then misses its own name. The form names it, and
/// adding it to the definition brings it back. The workflow never changes.
#[gpui::test]
fn a_name_that_acceptance_leaves_out_is_told_and_can_be_added(app: &mut TestAppContext) {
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
    let before = bytes(&studio, cx);
    open_columns(&studio, cx, "define-columns-raw");
    assert_eq!(names(&defined(&studio, cx)), ["Region"]);
    assert!(says(cx, "The table can have more columns."));
    click(cx, "schema-apply");
    keys(cx, "escape");
    let missing = format!("Item, {}", Locale::En.label(MISSING));
    open_form(&studio, cx, true);
    assert!(says(cx, &missing), "the field says which one");
    assert!(cx.debug_bounds("table-form-apply").is_none());
    keys(cx, "escape");

    open_columns(&studio, cx, "define-columns-raw");
    click(cx, "schema-add");
    cx.simulate_input("Item");
    settle(cx);
    click(cx, "schema-apply");
    keys(cx, "escape");
    open_form(&studio, cx, true);
    assert_eq!(presses::columns(&studio, cx), ["Item"]);
    assert!(!says(cx, &missing));
    keys(cx, "escape");
    assert_eq!(bytes(&studio, cx), before);
}

/// The user defined `places` alone. A form on `raw` then looks at the names of
/// the workflow. Cancel leaves the definition. If the workflow went another
/// way under the form, Cancel brings no columns of the old one back.
#[gpui::test]
fn cancel_restores_the_definition_but_never_an_old_workflow(app: &mut TestAppContext) {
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
        sort_step("step", "places", &[(9, "")], "result")
    ]);
    save_flow(&file, &flow(tables, body));
    for change in ["none", "undo", "delete"] {
        let (studio, cx) = reopen(app, &file, (Locale::En, false));
        resize(cx, (1440., 900.));
        let columns = |cx: &mut VisualTestContext, name: &str| -> Option<Vec<String>> {
            studio.read_with(cx, |s, _| {
                let attached = s.tabular_metadata.as_ref()?;
                let document = s.document.editable()?.document();
                let table = Id::new(name).unwrap();
                let schema =
                    attached
                        .attachment
                        .describe_schema(document, &s.document_session, &table);
                let columns = schema.ok()?.columns().iter();
                Some(columns.map(|c| c.saved_id()).collect())
            })
        };
        studio.update_in(cx, |s, w, c| s.open_variables(w, c));
        settle(cx);
        keys(cx, "alt-i");
        click(cx, "define-columns-places");
        click(cx, "schema-add");
        cx.simulate_input("Name");
        settle(cx);
        click(cx, "schema-apply");
        keys(cx, "escape");
        open_form(&studio, cx, true);
        presses::press(cx, "sort-0-remove");
        presses::press(cx, "sort-add-key");
        let column = table_form::Open::Rule(1, table_form::Part::Column);
        presses::choose(&studio, cx, column, 0);
        assert_eq!(presses::apply(&studio, cx), None);
        assert!(studio.read_with(cx, |s, _| s.no_open_form()), "applied");
        let mine = columns(cx, "places").expect("defined");
        assert_eq!(columns(cx, "raw"), None);

        choose_step(&studio, cx, "first");
        open_form(&studio, cx, true);
        assert!(columns(cx, "raw").is_some(), "the form looked");
        assert_eq!(columns(cx, "places").as_ref(), Some(&mine));
        studio.update(cx, |s, c| {
            let draft = s.document.editable_mut().unwrap();
            match change {
                "undo" => draft.undo().unwrap(),
                "delete" => {
                    let target = draft.action_target().unwrap();
                    draft.delete_action(&target).unwrap();
                }
                _ => {}
            }
            c.notify();
        });
        settle(cx);
        let now = bytes(&studio, cx);
        for _ in 0..2 {
            if cx.debug_bounds("table-form-apply").is_some() {
                click(cx, "table-form-apply");
            }
        }
        if studio.read_with(cx, |s, _| s.picker.is_some()) {
            keys(cx, "escape");
        }
        if change == "none" {
            // Stage and Apply of the unchanged step are no edit.
            assert_eq!(columns(cx, "places").map(|c| c.len()), Some(1));
        } else {
            assert_eq!(bytes(&studio, cx), now, "{change}: a stale form");
            // The form of a chosen step looks at the table again.
            studio.update(cx, |s, c| {
                s.document.editable_mut().unwrap().selected = None;
                c.notify();
            });
            settle(cx);
            assert_eq!(columns(cx, "raw"), None, "{change}");
            // The column that the user named by hand may come back with the look
            // of the chosen step, and nothing else does.
            let places = columns(cx, "places").unwrap_or_default();
            assert!(
                places.iter().all(|id| id.ends_with(":Name")) && places.len() <= 1,
                "{change}: {places:?}"
            );
            if change == "undo" {
                choose_step(&studio, cx, "first");
                open_form(&studio, cx, true);
                let shown = presses::columns(&studio, cx);
                assert_eq!(shown, ["Region"], "a fresh look works");
                keys(cx, "escape");
            }
            continue;
        }

        // The same without Apply.
        let (studio, cx) = reopen(app, &file, (Locale::En, false));
        resize(cx, (1440., 900.));
        studio.update_in(cx, |s, w, c| s.open_variables(w, c));
        settle(cx);
        keys(cx, "alt-i");
        click(cx, "define-columns-places");
        click(cx, "schema-add");
        cx.simulate_input("Name");
        settle(cx);
        click(cx, "schema-apply");
        keys(cx, "escape");
        let known = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let captions = s.tabular_metadata.as_ref().unwrap();
                let mut names: Vec<_> = captions
                    .attachment
                    .column_captions()
                    .into_iter()
                    .map(|(_, name)| name)
                    .collect();
                names.sort();
                (names, s.run_columns().len())
            })
        };
        let before = known(cx);
        for _ in 0..2 {
            choose_step(&studio, cx, "first");
            open_form(&studio, cx, true);
            assert_ne!(known(cx), before);
            keys(cx, "escape");
            // The form stays with its step and goes with it.
            studio.update(cx, |s, c| {
                s.document.editable_mut().unwrap().selected = None;
                c.notify();
            });
            settle(cx);
            assert_eq!(known(cx), before, "Cancel leaves the definition alone");
        }
    }
}

/// Properties keeps which tables the steps name. After every way to another
/// draft, the answer on the screen is that of the draft on the screen.
#[gpui::test]
fn the_named_tables_are_those_of_the_draft_on_the_screen(app: &mut TestAppContext) {
    use lensweft_editor::workflow::column_identity::{
        authoring_provider::recalled_tables, saved::decode_for_run,
    };
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    let other = folder.path().join("other.lwflow");
    let wire = |first: &str| {
        let tables = json!([
            table("raw", "input"),
            table("places", "input"),
            table("aside", "local"),
            table("result", "output")
        ]);
        let body = json!([
            sort_step("first", first, &[(3, "Region")], "aside"),
            sort_step("step", "places", &[(9, "Name")], "result")
        ]);
        flow(tables, body)
    };
    save_flow(&file, &wire("raw"));
    // The same workflow at the same revision, but no step names `raw`.
    save_flow(&other, &wire("places"));
    let (studio, cx) = reopen(app, &file, (Locale::En, false));
    resize(cx, (1440., 900.));
    if cx.debug_bounds("properties-scroll").is_none() {
        keys(cx, "ctrl-alt-b");
    }
    let shown = |cx: &mut VisualTestContext, case: &str| -> (Vec<String>, u64) {
        choose_step(&studio, cx, "step");
        studio.read_with(cx, |s, _| {
            let document = s.document.editable().unwrap().document();
            let named = s.named_tables.borrow();
            let (pin, tables) = named.as_ref().expect("Properties asked");
            assert!(pin.matches(s), "{case}: an old draft");
            assert_eq!(tables, &recalled_tables(document), "{case}");
            let mut tables: Vec<_> = tables.iter().map(|t| t.as_str().to_owned()).collect();
            tables.sort();
            (tables, document.revision())
        })
    };
    let (both, opened) = shown(cx, "opened");
    assert_eq!(both, ["places", "raw"]);
    let delete = |cx: &mut VisualTestContext| {
        choose_step(&studio, cx, "first");
        studio.update(cx, |s, c| {
            let draft = s.document.editable_mut().unwrap();
            let target = draft.action_target().unwrap();
            draft.delete_action(&target).unwrap();
            c.notify();
        });
        settle(cx);
    };
    delete(cx);
    assert_eq!(shown(cx, "deleted").0, ["places"]);
    studio.update_in(cx, |s, w, c| s.undo(w, c));
    settle(cx);
    assert_eq!(shown(cx, "undone").0, both);
    studio.update_in(cx, |s, w, c| s.redo_if_edit(w, c));
    settle(cx);
    assert_eq!(shown(cx, "redone").0, ["places"]);
    studio.update_in(cx, |s, w, c| s.undo(w, c));
    settle(cx);
    assert_eq!(shown(cx, "undone again").0, both);
    delete(cx);
    assert_eq!(shown(cx, "deleted again").0, ["places"]);
    for (path, tables) in [(&file, &both[..]), (&other, &both[..1]), (&file, &both[..])] {
        let bytes = std::fs::read(path).unwrap();
        let OpenedWorkflow::Editable(next) = decode_for_run(&bytes).unwrap() else {
            panic!("editable fixture");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(Document::Editable(Box::new(Draft::new(next))), "", w, c);
            c.notify();
        });
        settle(cx);
        assert_eq!(shown(cx, "another file"), (tables.to_vec(), opened));
    }
    // A look and its Cancel change neither the draft nor the answer.
    open_form(&studio, cx, true);
    keys(cx, "escape");
    assert_eq!(shown(cx, "looked").0, both);
}
