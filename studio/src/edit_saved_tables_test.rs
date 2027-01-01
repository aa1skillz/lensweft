/// The text tokens of a column that an earlier session issued and saved.
fn saved_column(table: &str, serial: u64, name: &str) -> [(&'static str, String); 5] {
    let issued = format!("column_session_7_{serial:016x}");
    [
        ("table_id", table.into()),
        ("provider_id", "session_7".into()),
        ("schema_id", format!("schema_session_7_{table}")),
        ("schema_revision", "revision_session_7".into()),
        (
            "column_id",
            if name.is_empty() {
                issued
            } else {
                format!("{issued}:{name}")
            },
        ),
    ]
}

fn saved_record(table: &str, serial: u64, name: &str) -> Wire {
    let fields: serde_json::Map<_, _> = saved_column(table, serial, name)
        .into_iter()
        .map(|(key, value)| (key.into(), json!({"type":"Text","value":value})))
        .collect();
    json!({"type":"Record","value":fields})
}

fn from(table: &str) -> Wire {
    json!({"kind":"variable","id":table})
}

fn value(ty: &str, value: Wire) -> Wire {
    json!({"kind":"literal","value":{"type":ty,"value":value}})
}

fn sort_step(id: &str, table: &str, keys: &[(u64, &str)], to: &str) -> Wire {
    let keys: Vec<_> = keys
        .iter()
        .map(|(serial, name)| {
            json!({"type":"Record","value":{"column":saved_record(table, *serial, name),
                "direction":{"type":"Text","value":"asc"}}})
        })
        .collect();
    let inputs = json!({"table":from(table),"columns":value("List", json!(keys))});
    step(id, "data.sort", inputs, json!({"table":to}))
}

/// The step under test, saved with one column. The other names of its tables
/// stand in the Sort steps next to it.
fn saved_step(kind: &str) -> Wire {
    let region = || saved_record("raw", 3, "Region");
    let rules = || {
        let column: serde_json::Map<_, _> = saved_column("raw", 3, "Region")
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        value(
            "JSON",
            json!({"all":[{"column":column,"op":"ne","text":"South"}]}),
        )
    };
    let (inputs, outputs) = match kind {
        "data.filter" => (
            json!({"table":from("raw"),"condition":rules()}),
            json!({"table":"result"}),
        ),
        "data.validate" => (
            json!({"table":from("raw"),"schema":rules()}),
            json!({"valid":"result","errors":"rest"}),
        ),
        "data.sort" => return sort_step("step", "raw", &[(3, "Region")], "result"),
        "data.group" => (
            json!({"table":from("raw"),"keys":value("List", json!([region()])),
                "aggregations":value("JSON", json!({"op":"count_rows","alias":"Orders"}))}),
            json!({"table":"result"}),
        ),
        "data.deduplicate" => (
            json!({"table":from("raw"),"keys":value("List", json!([region()])),
                "policy":typed("Text", "keep_first")}),
            json!({"table":"result","duplicates":"rest"}),
        ),
        _ => {
            let pair = json!({"type":"Record","value":
                {"left":region(),"right":saved_record("places", 9, "Name")}});
            (
                json!({"left":from("raw"),"right":from("places"),
                    "keys":value("List", json!([pair])),"mode":typed("Text", "inner"),
                    "cardinality":typed("Text", "one_to_one")}),
                json!({"table":"result","unmatched":"rest"}),
            )
        }
    };
    step("step", kind, inputs, outputs)
}

fn saved_flow(kind: &str) -> Wire {
    let missing = |name| literal(&std::path::Path::new("/lensweft-missing").join(name));
    let mut tables = vec![
        table("raw", "local"),
        table("aside", "local"),
        table("rest", "local"),
        table("result", "output"),
    ];
    let mut body = vec![read_step("read", missing("orders.csv"), "raw")];
    if kind == "data.join" {
        tables.extend([table("places", "local"), table("other", "local")]);
        body.push(read_step("read_places", missing("places.csv"), "places"));
        body.push(sort_step("near", "places", &[(8, "Code")], "other"));
    }
    body.push(saved_step(kind));
    body.push(sort_step("after", "raw", &[(5, "Item")], "aside"));
    flow(json!(tables), json!(body))
}

/// Write the workflow as Studio itself saves it.
fn save_flow(file: &std::path::Path, wire: &Wire) {
    use lensweft_editor::workflow::column_identity::saved::decode_for_run;
    let OpenedWorkflow::Editable(flow) =
        decode_for_run(&serde_json::to_vec(wire).unwrap()).unwrap()
    else {
        panic!("editable fixture");
    };
    std::fs::write(file, flow.to_bytes().unwrap()).unwrap();
}

/// Another Studio opens the file with Ctrl+O and selects the step.
fn reopen<'a>(
    app: &'a mut TestAppContext,
    file: &std::path::Path,
    (locale, dark): (Locale, bool),
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), locale, dark);
    keys(cx, "ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![file.to_owned()]));
    settle(cx);
    studio.update(cx, |s, c| {
        assert!(s.tabular_metadata.is_none(), "nobody defined a column");
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("step").unwrap());
        c.notify();
    });
    settle(cx);
    assert!(
        bytes(&studio, cx) == std::fs::read(file).unwrap(),
        "opening changes nothing"
    );
    (studio, cx)
}

/// Press Tab until this control has the focus, then Enter.
fn press(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    what: &str,
    control: impl Fn(&Studio, &App) -> FocusHandle,
) {
    for _ in 0..80 {
        let there = cx.update(|w, c| {
            let focus = control(studio.read(c), c);
            focus.is_focused(w) && focus.is_rendered(w)
        });
        if there {
            return keys(cx, "enter");
        }
        keys(cx, "tab");
    }
    panic!(
        "Tab does not reach {what}; size {:?}",
        cx.update(|w, _| w.viewport_size())
    );
}

fn open_form(studio: &Entity<Studio>, cx: &mut VisualTestContext, mouse: bool) {
    if !studio.read_with(cx, |s, _| s.shows_step_form()) {
        keys(cx, "ctrl-alt-b");
    }
    if !mouse {
        // Enter on the step goes to its first field.
        cx.update(|w, c| w.focus(&studio.read(c).focus.clone(), c));
        keys(cx, "enter");
    }
    studio.read_with(cx, |s, _| {
        assert!(s.picker.as_ref().unwrap().authorizing_tabular_insert());
    });
}

/// The control of a table form by its test name.
fn form_control(s: &Studio, c: &App, name: &str) -> FocusHandle {
    let picker = s.picker.as_ref().expect("the form is open");
    if name.ends_with("-submit") || name == "table-form-apply" {
        return picker.submit.clone();
    }
    let at = |names: &[&str]| names.iter().position(|known| *known == name).unwrap();
    if let Some(predicate) = &picker.predicate {
        return predicate.focus_controls(c)[at(&[
            "native-predicate-column",
            "native-predicate-operator",
            "native-predicate-text",
            "native-predicate-add-rule",
        ])]
        .clone();
    }
    let grouping = picker.grouping.as_ref().unwrap();
    grouping.focus_controls()[at(&["native-grouping-column", "native-grouping-add-key"])].clone()
}

struct Edit {
    controls: &'static [&'static str],
    submit: &'static str,
    /// What the form shows for the saved choice, and for both after the edit.
    shows: [&'static str; 2],
    rows: &'static [&'static str],
}

fn edit_of(kind: &str) -> Edit {
    let predicate = |rows| Edit {
        controls: &[
            "native-predicate-column",
            "native-predicate-text",
            "native-predicate-add-rule",
        ],
        submit: "native-predicate-submit",
        shows: ["1. 1 · Region", "2. 2 · Item"],
        rows,
    };
    match kind {
        // Its form has no steps before Apply; see `edit_rules`.
        "data.filter" => Edit {
            controls: &[],
            submit: "table-form-apply",
            shows: ["Region", "Item"],
            rows: &["North,Tea"],
        },
        "data.validate" => predicate(&["North,Tea"]),
        "data.sort" => Edit {
            controls: &[],
            submit: "table-form-apply",
            shows: ["Region", "Item"],
            rows: &["South,Ink", "North,Pen", "North,Tea", "East,Cup"],
        },
        "data.group" => Edit {
            controls: &[],
            submit: "table-form-apply",
            shows: ["Region", "Item"],
            rows: &["North,Tea,1", "South,Ink,1", "North,Pen,1", "East,Cup,1"],
        },
        "data.deduplicate" => Edit {
            controls: &["native-grouping-column", "native-grouping-add-key"],
            submit: "native-grouping-submit",
            shows: ["1 · Region", "1 · Region → 2 · Item"],
            rows: &["North,Tea", "South,Ink", "North,Pen", "East,Cup"],
        },
        _ => Edit {
            controls: &[],
            submit: "table-form-apply",
            shows: ["Region = Name", "Item = Code"],
            rows: &["North,Tea,9", "East,Cup,7"],
        },
    }
}

/// The form with rows beside it. It changes the workflow with one Apply.
fn has_rows_beside(kind: &str) -> bool {
    matches!(kind, "data.filter" | "data.sort" | "data.group" | "data.join")
}

/// Whether the form shows the saved choice, and both once there are two.
fn shows(studio: &Entity<Studio>, cx: &mut VisualTestContext, kind: &str, both: bool) -> bool {
    let shows = edit_of(kind).shows;
    if has_rows_beside(kind) {
        presses::columns(studio, cx) == shows[..1 + usize::from(both)]
    } else {
        says(cx, shows[usize::from(both)])
    }
}

/// One more rule: Item is Tea. One more pair: Item and Code. Or the saved key
/// from Z to A, and then Item. In a Group Item as well.
fn edit_rules(studio: &Entity<Studio>, cx: &mut VisualTestContext, kind: &str) {
    if kind == "data.join" {
        presses::press(cx, "join-add-pair");
        for (side, name) in ["Item", "Code"].into_iter().enumerate() {
            let row = presses::offered(studio, cx, side, name);
            let column = table_form::PairPart::Column(side);
            presses::choose(studio, cx, table_form::Open::Pair(1, column), row);
        }
        return;
    }
    if kind == "data.sort" {
        presses::sort_direction(studio, cx, 1);
        presses::press(cx, "sort-add-key");
        presses::choose(studio, cx, table_form::Open::Rule(1, table_form::Part::Column), 1);
        return;
    }
    if kind == "data.group" {
        presses::press(cx, "group-add-key");
        // The saved column and the calculation have the first two numbers.
        presses::choose(studio, cx, table_form::Open::Rule(2, table_form::Part::Column), 1);
        return;
    }
    presses::press(cx, "filter-add-rule");
    presses::choose(studio, cx, table_form::Open::Rule(1, table_form::Part::Column), 1);
    presses::write(studio, cx, 1, 0, "Tea");
}

fn edit_after_reopening(app: &mut TestAppContext, kind: &str) {
    let folder = folder();
    let orders = folder.path().join("orders.csv");
    std::fs::write(&orders, ROWS).unwrap();
    let places = folder.path().join("places.csv");
    // Join pairs one row with one row, also before the second key.
    std::fs::write(&places, "Name,Code,Rank\nNorth,Tea,9\nEast,Cup,7\n").unwrap();
    let edit = edit_of(kind);
    let undo = |s: &Studio| s.document.editable().unwrap().editor().undo_depth();
    for (index, (locale, dark, bounds)) in SIZES
        .into_iter()
        .chain([(Locale::Vi, false, (640., 430.))])
        .enumerate()
    {
        let mouse = index == 0;
        let file = folder.path().join(format!("{index}.lwflow"));
        save_flow(&file, &saved_flow(kind));
        let (studio, cx) = reopen(app, &file, (locale, dark));
        let opened = bytes(&studio, cx);
        resize(cx, bounds);

        // Opening the form and leaving it changes nothing.
        open_form(&studio, cx, mouse);
        assert!(cx.debug_bounds("columns-from-workflow").is_some());
        let not_a_file = Msg::Source("not from a file", "không phải từ tệp");
        assert!(says(cx, locale.label(not_a_file)), "the source is told");
        if has_rows_beside(kind) {
            let sheet = cx.debug_bounds("table-form").unwrap();
            let result = cx.debug_bounds("table-form-result").unwrap();
            assert!(result.right() < sheet.right(), "nothing is cut off");
        }
        keys(cx, "escape");
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form() && !s.document.editable().unwrap().is_dirty());
            assert_eq!(undo(s), 0);
        });
        assert_eq!(bytes(&studio, cx), opened);

        let submit = |cx: &mut VisualTestContext| {
            if mouse {
                click(cx, edit.submit);
            } else {
                press(&studio, cx, edit.submit, |s, c| {
                    form_control(s, c, edit.submit)
                });
            }
        };
        // The second round starts from the undone edit.
        for last in [false, true] {
            let before = bytes(&studio, cx);
            open_form(&studio, cx, mouse);
            assert!(shows(&studio, cx, kind, false), "the saved choice is shown");
            assert!(!says(cx, locale.label(tabular_authoring::saved::MISSING)));
            for control in edit.controls {
                if *control == "native-predicate-text" {
                    if mouse {
                        type_into(cx, control, "Tea");
                    } else {
                        // Enter in a one-line field adds nothing by itself.
                        press(&studio, cx, control, |s, c| form_control(s, c, control));
                        cx.simulate_input("Tea");
                        settle(cx);
                    }
                } else if mouse {
                    click(cx, control);
                } else {
                    press(&studio, cx, control, |s, c| form_control(s, c, control));
                }
            }
            if has_rows_beside(kind) {
                edit_rules(&studio, cx, kind);
            }
            assert!(shows(&studio, cx, kind, true), "both choices are shown");
            if !has_rows_beside(kind) {
                submit(cx);
            }
            assert_eq!(bytes(&studio, cx), before, "nothing changes before Apply");
            submit(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.no_open_form(), "Apply closes the form");
                assert_eq!(undo(s), 1, "one Apply is one Undo");
            });
            let applied = bytes(&studio, cx);
            let body =
                |bytes: &[u8]| serde_json::from_slice::<Wire>(bytes).unwrap()["body"].clone();
            for (before, after) in body(&opened)
                .as_array()
                .unwrap()
                .iter()
                .zip(body(&applied).as_array().unwrap())
            {
                assert_eq!(before == after, before["id"] != "step", "only this step");
            }
            if !last {
                keys(cx, "ctrl-z");
                assert_eq!(body(&bytes(&studio, cx)), body(&opened));
                assert_eq!(studio.read_with(cx, |s, _| undo(s)), 0);
            }
        }
        keys(cx, "ctrl-s");
        assert_eq!(std::fs::read(&file).unwrap(), bytes(&studio, cx));
        assert!(cx.simulate_close(), "nothing is left to save");

        // A third Studio still knows both columns, and the run finds them.
        let (studio, cx) = reopen(app, &file, (locale, dark));
        open_form(&studio, cx, true);
        assert!(shows(&studio, cx, kind, true));
        assert!(!says(cx, locale.label(tabular_authoring::saved::MISSING)));
        keys(cx, "escape");
        setup(cx);
        click(cx, "run-file-browse-0");
        answer(cx, &orders);
        if kind == "data.join" {
            click(cx, "run-file-browse-1");
            answer(cx, &places);
        }
        click(cx, "runtime-v1-submit");
        assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
        studio.read_with(cx, |s, _| {
            let outputs = &s.last_report().unwrap().outputs;
            // The tables that no step reads are results as well.
            let result = outputs.iter().find(|(name, _)| name.as_str() == "result");
            let Some((_, Value::Table(table))) = result else {
                panic!("a table");
            };
            let rows: Vec<_> = table
                .rows()
                .iter()
                .map(|row| row.cells().join(","))
                .collect();
            assert_eq!(rows, edit.rows, "{kind}");
        });
    }
}

#[gpui::test]
fn a_reopened_filter_is_edited_at_once_and_runs(app: &mut TestAppContext) {
    edit_after_reopening(app, "data.filter");
}

#[gpui::test]
fn a_reopened_validate_is_edited_at_once_and_runs(app: &mut TestAppContext) {
    edit_after_reopening(app, "data.validate");
}

#[gpui::test]
fn a_reopened_sort_is_edited_at_once_and_runs(app: &mut TestAppContext) {
    edit_after_reopening(app, "data.sort");
}

#[gpui::test]
fn a_reopened_group_is_edited_at_once_and_runs(app: &mut TestAppContext) {
    edit_after_reopening(app, "data.group");
}

#[gpui::test]
fn a_reopened_deduplicate_is_edited_at_once_and_runs(app: &mut TestAppContext) {
    edit_after_reopening(app, "data.deduplicate");
}

#[gpui::test]
fn a_reopened_join_is_edited_at_once_and_runs(app: &mut TestAppContext) {
    edit_after_reopening(app, "data.join");
}

/// Group of version 1 takes every text as it is, and later steps find its count
/// by the name with all its spaces. Both stay when something else changes.
#[gpui::test]
fn a_reopened_group_keeps_its_exact_texts_and_its_name(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    let mut wire = saved_flow("data.group");
    let alias = "  Số hàng  ";
    wire["body"][1]["inputs"]["aggregations"]["value"]["value"]["alias"] = json!(alias);
    save_flow(&file, &wire);
    let (studio, cx) = reopen(app, &file, (Locale::Vi, true));
    open_form(&studio, cx, false);
    edit_rules(&studio, cx, "data.group");
    assert_eq!(presses::apply(&studio, cx), None);
    let saved: Wire = serde_json::from_slice(&bytes(&studio, cx)).unwrap();
    let options = &saved["body"][1]["inputs"]["options"]["value"]["value"];
    assert_eq!(options["calculations"][0]["name"], alias);
    let keys = options["keys"].as_array().unwrap();
    assert_eq!((keys.len(), &keys[0]["ignore_case"]), (2, &json!(false)));
    assert_eq!(keys[0]["ignore_spaces"], false);
}

/// A choice that cannot be found is named, and nothing is put in its place.
#[gpui::test]
fn a_missing_or_unclear_saved_column_is_named_and_not_replaced(app: &mut TestAppContext) {
    use crate::studio::tabular_authoring::saved::MISSING;
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    let unclear = Msg::Source("fits more than one column", "khớp nhiều cột");
    for (locale, dark, bounds) in SIZES {
        for (saved, told) in [
            (&[(3, "")][..], locale.label(MISSING).to_owned()),
            (
                &[(3, "Region"), (4, "Region")][..],
                format!("Region, {}", locale.label(unclear)),
            ),
        ] {
            let mut wire = saved_flow("data.sort");
            wire["body"][1] = sort_step("step", "raw", saved, "result");
            save_flow(&file, &wire);
            let (studio, cx) = reopen(app, &file, (locale, dark));
            resize(cx, bounds);
            open_form(&studio, cx, false);
            assert!(says(cx, &told), "{told}");
            let before = bytes(&studio, cx);
            // There is nothing to apply before a column is chosen.
            assert!(cx.debug_bounds("table-form-apply").is_none());
            assert_eq!(bytes(&studio, cx), before);
            // Something else in the form does not make up for it.
            let choose = locale.label(Msg::Source("Choose a column", "Chọn cột"));
            presses::sort_direction(&studio, cx, 1);
            assert_eq!(presses::apply(&studio, cx), Some(choose), "Apply refuses it");
            assert!(says(cx, choose), "and says what to do");
            assert!(says(cx, &told), "{told} is still named");
            assert_eq!(bytes(&studio, cx), before);
        }

        // The user renames the column that the step uses.
        save_flow(&file, &saved_flow("data.sort"));
        let (studio, cx) = reopen(app, &file, (locale, dark));
        resize(cx, bounds);
        let before = bytes(&studio, cx);
        open_columns(&studio, cx, "define-columns-raw");
        let origin = Msg::Source(
            "These names come from the steps of this workflow",
            "Các tên này lấy từ các bước của quy trình này",
        );
        assert!(says(cx, locale.label(origin)));
        assert_eq!(names(&defined(&studio, cx)), ["Region", "Item"]);
        keys(cx, "ctrl-a");
        cx.simulate_input("Zone");
        settle(cx);
        assert!(!says(cx, locale.label(origin)), "these are typed now");
        click(cx, "schema-apply");
        assert_eq!(names(&defined(&studio, cx)), ["Zone", "Item"]);
        keys(cx, "escape");
        open_form(&studio, cx, true);
        assert!(cx.debug_bounds("columns-from-workflow").is_none());
        assert!(says(cx, &format!("Region, {}", locale.label(MISSING))));
        keys(cx, "escape");
        assert_eq!(bytes(&studio, cx), before, "columns are no workflow edit");
    }
}

/// More names, typed or from a file, leave the saved choice as it is.
#[gpui::test]
fn names_can_be_added_to_those_of_the_workflow(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    save_flow(&file, &saved_flow("data.sort"));
    for (locale, dark, bounds) in SIZES {
        let (studio, cx) = reopen(app, &file, (locale, dark));
        resize(cx, bounds);
        open_columns(&studio, cx, "define-columns-raw");
        click(cx, "schema-add");
        cx.simulate_input("Price");
        settle(cx);
        click(cx, "schema-apply");
        keys(cx, "escape");
        open_form(&studio, cx, false);
        presses::press(cx, "sort-add-key");
        let column = table_form::Open::Rule(1, table_form::Part::Column);
        presses::choose(&studio, cx, column, 2);
        assert_eq!(presses::columns(&studio, cx), ["Region", "Price"]);
        assert_eq!(presses::apply(&studio, cx), None);
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        // The step is saved with the live columns now. More names change
        // nothing for it either.
        open_columns(&studio, cx, "define-columns-raw");
        click(cx, "schema-add");
        cx.simulate_input("Note");
        settle(cx);
        click(cx, "schema-apply");
        keys(cx, "escape");
        open_form(&studio, cx, false);
        assert_eq!(presses::columns(&studio, cx), ["Region", "Price"]);
        assert!(!says(cx, locale.label(tabular_authoring::saved::MISSING)));
    }
}

/// Cancel closes the dialog of Studio, not the one of the system.
#[gpui::test]
fn a_second_file_dialog_waits_for_the_first_also_after_cancel(app: &mut TestAppContext) {
    let still_open = Msg::Source(
        "The earlier file dialog is still open.",
        "Hộp thoại chọn tệp trước đó vẫn đang mở.",
    );
    for (locale, dark, bounds) in SIZES {
        let read = read_step("read", literal(std::path::Path::new("/a.csv")), "raw");
        let (studio, cx) = mount_read(app, read, locale, dark);
        resize(cx, bounds);
        open_columns(&studio, cx, "define-columns-raw");
        click(cx, "schema-from-file");
        click(cx, "schema-cancel");
        click(cx, "define-columns-raw");
        click(cx, "schema-from-file");
        assert!(says(cx, locale.label(still_open)));
        // The only open dialog is the first one. Its answer goes nowhere.
        answer(cx, std::path::Path::new("/a.csv"));
        assert!(!cx.did_prompt_for_paths(), "one system dialog at a time");
        assert!(cx.debug_bounds("schema-from-file-state").is_none());
        assert!(defined(&studio, cx).is_empty());
        click(cx, "schema-from-file");
        assert!(cx.did_prompt_for_paths(), "now it can open again");
        cx.simulate_path_prompt_response(|_| None);
        settle(cx);
        assert!(cx.debug_bounds("schema-from-file-state").is_none());
    }
}

/// Opening a form or Define columns and leaving it keeps nothing behind.
#[gpui::test]
fn a_look_leaves_no_columns_behind(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    for kind in ["data.sort", "data.filter", "data.group", "data.join"] {
        save_flow(&file, &saved_flow(kind));
        let (studio, cx) = reopen(app, &file, (Locale::En, false));
        resize(cx, (640., 430.));
        for _ in 0..2 {
            open_form(&studio, cx, true);
            assert!(studio.read_with(cx, |s, _| s.tabular_metadata.is_some()));
            keys(cx, "escape");
            studio.read_with(cx, |s, _| {
                assert!(s.tabular_metadata.is_none(), "{kind}");
                assert!(s.run_columns().is_empty(), "{kind}");
            });
        }
        open_columns(&studio, cx, "define-columns-raw");
        assert_eq!(names(&defined(&studio, cx)), ["Region", "Item"]);
        click(cx, "schema-cancel");
        assert!(studio.read_with(cx, |s, _| s.tabular_metadata.is_none()));
    }
}

/// The system dialog is closed, but its file is not read yet.
#[gpui::test]
fn a_file_that_is_still_read_is_not_called_an_open_dialog(app: &mut TestAppContext) {
    let open = Msg::Source(
        "The earlier file dialog is still open.",
        "Hộp thoại chọn tệp trước đó vẫn đang mở.",
    );
    let reading = Msg::Source(
        "The file chosen earlier is still being read.",
        "Tệp đã chọn trước đó vẫn đang được đọc.",
    );
    for locale in [Locale::En, Locale::Vi] {
        let read = read_step("read", literal(std::path::Path::new("/a.csv")), "raw");
        let (studio, cx) = mount_read(app, read, locale, false);
        open_columns(&studio, cx, "define-columns-raw");
        click(cx, "schema-from-file");
        click(cx, "schema-cancel");
        click(cx, "define-columns-raw");
        click(cx, "schema-from-file");
        assert!(says(cx, locale.label(open)));
        cx.simulate_path_prompt_response(|_| Some(vec!["/a.csv".into()]));
        let mut told = false;
        // One task at a time, so that the reading has not ended.
        while !told && cx.executor().tick() {
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
            told = says(cx, locale.label(reading));
            assert!(told || says(cx, locale.label(open)));
        }
        assert!(told, "the user is told what goes on");
        assert!(!says(cx, locale.label(open)));
        settle(cx);
        assert!(cx.debug_bounds("schema-from-file-state").is_none());
    }
}

/// Only one step names these columns of a Join result. A key that is dropped
/// there can be chosen again, and the columns keep their identities.
#[gpui::test]
fn a_dropped_key_of_a_join_result_can_be_chosen_again(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    let mut wire = saved_flow("data.join");
    let last = wire["body"].as_array().unwrap().len() - 1;
    wire["body"][last - 1]["id"] = json!("joined");
    wire["body"][last - 1]["outputs"]["table"] = json!("aside");
    wire["body"][last] = sort_step("step", "aside", &[(7, "Town"), (8, "Zip")], "result");
    save_flow(&file, &wire);
    let (studio, cx) = reopen(app, &file, (Locale::En, false));
    resize(cx, (1440., 900.));
    open_form(&studio, cx, true);
    let zip = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let attached = s.tabular_metadata.as_ref().expect("live columns");
            let columns = attached.attachment.column_captions();
            let zip: Vec<_> = columns.into_iter().filter(|(_, n)| n == "Zip").collect();
            // The table of the Join and what the step itself writes.
            assert_eq!(zip.len(), 2);
            zip
        })
    };
    let before = zip(cx);
    presses::press(cx, "sort-1-remove");
    assert_eq!(presses::apply(&studio, cx), None);
    assert!(studio.read_with(cx, |s, _| s.no_open_form()), "applied");
    open_form(&studio, cx, true);
    let after = zip(cx);
    for (column, _) in &after {
        assert!(before.iter().any(|(old, _)| old.same_identity(column)));
    }
    let offered = presses::all_columns(&studio, cx);
    assert!(offered.contains(&"Zip".to_owned()), "Zip is offered");
}

/// Apply without a change makes the names of the workflow the definition of
/// the user. A form that is cancelled later does not take them back.
#[gpui::test]
fn accepted_names_outlive_a_cancelled_form(app: &mut TestAppContext) {
    let folder = folder();
    let file = folder.path().join("flow.lwflow");
    save_flow(&file, &saved_flow("data.sort"));
    let (studio, cx) = reopen(app, &file, (Locale::En, false));
    resize(cx, (1440., 900.));
    open_columns(&studio, cx, "define-columns-raw");
    click(cx, "schema-apply");
    keys(cx, "escape");
    let raw = lensweft_editor::Id::new("raw").unwrap();
    let accepted = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let attached = s.tabular_metadata.as_ref().expect("live columns");
            assert!(!attached.attachment.told_by_steps(&raw));
        });
    };
    accepted(cx);
    open_form(&studio, cx, true);
    keys(cx, "escape");
    accepted(cx);
    open_columns(&studio, cx, "define-columns-raw");
    assert_eq!(names(&defined(&studio, cx)), ["Region", "Item"]);
}
