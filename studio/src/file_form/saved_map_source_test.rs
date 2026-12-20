//! Mounted witness for only the exact saved Map Columns Input Table route.
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value, json};

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn select(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("alt-o home enter alt-3");
    cx.run_until_parked();
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("properties-scroll").is_some());
}

fn load(studio: &Entity<Studio>, cx: &mut VisualTestContext, seed: &Value) {
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(seed).unwrap()).unwrap()
    else {
        panic!("authored v1 Map is an editable draft");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Map",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx);
}

fn snapshot(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Value, usize) {
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        (
            serde_json::from_slice(&d.workflow_bytes()).unwrap(),
            d.editor().undo_depth(),
        )
    })
}

#[gpui::test]
fn map_saved_source_rebinds_only_a_distinct_declared_input_in_batch_v(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    let mut seed = json!({
        "schema_version":1,"workflow_id":"map_saved_source_batch_v","name":"Map Table",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"source_last","name":"Same","type":"DataTable","scope":"input"},
            {"id":"mapping","name":"Same","type":"Record","scope":"input"},
            {"id":"csv_local","name":"Same","type":"DataTable","scope":"local"},
            {"id":"output_wrong_scope","name":"Same","type":"DataTable","scope":"output"},
            {"id":"wrong_type","name":"Same","type":"Text","scope":"input"}
        ],
        "body":[{"id":"mapped","kind":"action","action":"data.map_columns","version":1,
            "inputs":{"table":{"kind":"variable","id":"source_last"},"mapping":{"kind":"variable","id":"mapping"}},
            "outputs":{"table":"output_wrong_scope"}}]
    });
    load(&studio, cx, &seed);
    assert!(
        cx.debug_bounds("edit-map-columns-source").is_none(),
        "only one eligible input"
    );
    assert!(
        cx.debug_bounds("edit-map-columns-destination").is_some(),
        "existing output route still works"
    );
    seed["variables"].as_array_mut().unwrap().insert(
        0,
        json!({"id":"source_first","name":"Same","type":"DataTable","scope":"input"}),
    );
    load(&studio, cx, &seed);
    let before = snapshot(&studio, cx);
    assert!(cx.debug_bounds("edit-map-columns-destination").is_some());
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    assert!(
        cx.debug_bounds("edit-map-columns-source").is_some(),
        "saved Map needs the actual Source control"
    );
    assert!(cx.debug_bounds("map-saved-source-declaration").is_some());
    click(cx, "edit-map-columns-source");
    let assert_selection = |cx: &mut VisualTestContext, wanted| {
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("pinned saved form")
            };
            let [row] = form.rows.as_slice() else {
                panic!("one directed source row")
            };
            let [source, mapping, output] = crate::catalog::map_columns_v1_fields().unwrap();
            assert!(std::ptr::eq(row.field, source));
            assert_eq!((&source.role, source.key), (&FieldRole::Input, "table"));
            assert_eq!((&output.role, output.key), (&FieldRole::Output, "table"));
            assert!(saved_form_fields(form.entry, FormMode::Single(output)).is_none());
            assert!(saved_form_fields(form.entry, FormMode::Single(mapping)).is_none());
            assert!(saved_form_fields(form.entry, FormMode::All).is_none());
            assert!(row.input.is_none() && row.new_local.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, label)| (id.as_str(), label.as_str()))
                    .collect::<Vec<_>>(),
                [
                    ("source_first", "Same · source_first"),
                    ("source_last", "Same · source_last")
                ]
            );
            assert_eq!(row.selected().unwrap().0.as_str(), wanted);
        });
    };
    assert_selection(cx, "source_last");
    click(cx, "map-saved-source-choice");
    assert_selection(cx, "source_first");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, "edit-map-columns-source");
    assert_selection(cx, "source_last");
    click(cx, "map-saved-source-choice");
    assert_selection(cx, "source_first");
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["table"] = json!({"kind":"variable","id":"source_first"});
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
    let raw = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&raw).unwrap() else {
        panic!("v1 remains editable")
    };
    assert_eq!(reopened.to_bytes().unwrap(), raw);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut restored = before.0;
    restored["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (restored, before.1));
    load(&studio, cx, &expected);
    click(cx, "edit-map-columns-source");
    assert_selection(cx, "source_first");
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), (expected, 0));
}

#[gpui::test]
fn map_saved_mapping_rebinds_only_an_opaque_declared_record_in_batch_v(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    let mut seed = json!({
        "schema_version":1,"workflow_id":"map_saved_mapping_batch_v","name":"Map Mapping",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"mapping_last","name":"Same","type":"Record","scope":"input"},
            {"id":"input_table","name":"Same","type":"DataTable","scope":"input"},
            {"id":"other_input_table","name":"Same","type":"DataTable","scope":"input"},
            {"id":"output_table","name":"Same","type":"DataTable","scope":"output"},
            {"id":"local_table","name":"Same","type":"DataTable","scope":"local"},
            {"id":"local_record","name":"Same","type":"Record","scope":"local"},
            {"id":"output_record","name":"Same","type":"Record","scope":"output"}
        ],
        "body":[{"id":"mapped","kind":"action","action":"data.map_columns","version":1,
            "inputs":{"table":{"kind":"variable","id":"input_table"},"mapping":{"kind":"variable","id":"mapping_last"}},
            "outputs":{"table":"output_table"}}]
    });
    load(&studio, cx, &seed);
    assert!(cx.debug_bounds("edit-map-columns-source").is_some());
    assert!(cx.debug_bounds("edit-map-columns-destination").is_some());
    assert!(cx.debug_bounds("edit-map-columns-mapping").is_none());

    seed["variables"].as_array_mut().unwrap().insert(
        0,
        json!({"id":"mapping_first","name":"Same","type":"Record","scope":"input"}),
    );
    load(&studio, cx, &seed);
    let before = snapshot(&studio, cx);
    assert!(
        cx.debug_bounds("edit-map-columns-mapping").is_some(),
        "two eligible Workflow Input Records need the exact saved Mapping control"
    );
    assert!(cx.debug_bounds("map-saved-mapping-declaration").is_some());
    assert!(cx.debug_bounds("edit-all-fields").is_none());

    let assert_mapping = |cx: &mut VisualTestContext, wanted| {
        assert!(cx.debug_bounds("map-saved-mapping-scope").is_some());
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("pinned saved form")
            };
            let [row] = form.rows.as_slice() else {
                panic!("one directed Mapping row")
            };
            let [source, mapping, output] = crate::catalog::map_columns_v1_fields().unwrap();
            assert!(std::ptr::eq(row.field, mapping));
            assert_eq!((&mapping.role, mapping.key), (&FieldRole::Input, "mapping"));
            assert!(!std::ptr::eq(row.field, source));
            assert!(!std::ptr::eq(row.field, output));
            assert!(saved_form_fields(form.entry, FormMode::Single(source)).is_none());
            assert!(saved_form_fields(form.entry, FormMode::Single(output)).is_none());
            assert!(saved_form_fields(form.entry, FormMode::All).is_none());
            assert!(row.input.is_none() && row.new_local.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, label)| (id.as_str(), label.as_str()))
                    .collect::<Vec<_>>(),
                [
                    ("mapping_first", "Same · mapping_first"),
                    ("mapping_last", "Same · mapping_last")
                ]
            );
            assert_eq!(row.selected().unwrap().0.as_str(), wanted);
        });
    };

    click(cx, "edit-map-columns-mapping");
    assert_mapping(cx, "mapping_last");
    click(cx, "map-saved-mapping-choice");
    assert_mapping(cx, "mapping_first");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, "edit-map-columns-mapping");
    assert_mapping(cx, "mapping_last");
    click(cx, "map-saved-mapping-choice");
    assert_mapping(cx, "mapping_first");
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["mapping"] = json!({"kind":"variable","id":"mapping_first"});
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
    let raw = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&raw).unwrap() else {
        panic!("v1 remains editable");
    };
    assert_eq!(reopened.to_bytes().unwrap(), raw);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut restored = before.0;
    restored["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (restored, before.1));

    load(&studio, cx, &expected);
    click(cx, "edit-map-columns-mapping");
    assert_mapping(cx, "mapping_first");
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), (expected, 0));

    seed["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|v| v["id"] != "mapping_first");
    load(&studio, cx, &seed);
    assert!(cx.debug_bounds("map-saved-mapping-declaration").is_some());
    assert!(cx.debug_bounds("edit-map-columns-mapping").is_none());
}

#[gpui::test]
fn saved_map_inputs_search_existing_directed_declarations_only(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1320.), px(820.)));
    let seed = json!({
        "schema_version":1,"workflow_id":"map_search","name":"Map",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"table_a","name":"Dữ liệu","type":"DataTable","scope":"input"},
            {"id":"table_b","name":"Dữ liệu","type":"DataTable","scope":"input"},
            {"id":"record_a","name":"Dữ liệu","type":"Record","scope":"input"},
            {"id":"record_b","name":"Dữ liệu","type":"Record","scope":"input"},
            {"id":"table_out","name":"Dữ liệu","type":"DataTable","scope":"output"},
            {"id":"record_local","name":"Dữ liệu","type":"Record","scope":"local"}
        ],
        "body":[{"id":"mapped","kind":"action","action":"data.map_columns","version":1,
            "inputs":{"table":{"kind":"variable","id":"table_a"},"mapping":{"kind":"variable","id":"record_a"}},
            "outputs":{"table":"table_out"}}]
    });
    for (key, opener, incumbent, wanted, match_button, other_type) in [
        (
            "table",
            "edit-map-columns-source",
            "table_a",
            "table_b",
            "binding-source-match-table_b",
            "binding-source-match-record_b",
        ),
        (
            "mapping",
            "edit-map-columns-mapping",
            "record_a",
            "record_b",
            "binding-source-match-record_b",
            "binding-source-match-table_b",
        ),
    ] {
        load(&studio, cx, &seed);
        let before = snapshot(&studio, cx);
        let assert_staged = |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, _| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!("existing saved Map Single");
                };
                let [row] = form.rows.as_slice() else {
                    panic!("one directed Map input, not a second mode");
                };
                assert_eq!((&row.field.role, row.field.key), (&FieldRole::Input, key));
                assert!(row.literal().is_none() && row.new_local.is_none());
                assert_eq!(row.selected().unwrap().0.as_str(), expected);
            });
        };
        let search = |cx: &mut VisualTestContext| {
            click(cx, opener);
            assert!(
                cx.debug_bounds("binding-source-filter").is_some(),
                "existing saved Map {key} needs typed input search"
            );
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!("pinned Map Single");
                };
                let focus = form
                    .destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(c);
                assert!(focus.is_focused(w), "real Tab reached the filter");
            });
            cx.simulate_input("DU LIEU");
            cx.run_until_parked();
            assert!(cx.debug_bounds(match_button).is_some());
            assert!(cx.debug_bounds(other_type).is_none());
            assert!(cx.debug_bounds("binding-source-match-table_out").is_none());
            assert!(
                cx.debug_bounds("binding-source-match-record_local")
                    .is_none()
            );
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert_staged(cx, incumbent);
            assert_eq!(snapshot(&studio, cx), before);
        };

        search(cx);
        click(cx, match_button);
        assert_staged(cx, wanted);
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        search(cx);
        studio.update(cx, |s, c| {
            // Same wire, selected node and revision are not the same draft visit.
            s.document_session = Rc::new(());
            c.notify();
        });
        cx.run_until_parked();
        click(cx, match_button);
        assert_staged(cx, incumbent);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            let p = s.picker.as_ref().unwrap();
            assert_eq!(p.error, Some(p.filter.locale.label(Msg::FormStale)));
        });
        click(cx, "cancel-insert");

        search(cx);
        click(cx, match_button);
        assert_staged(cx, wanted);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"][key] = json!({"kind":"variable","id":wanted});
        assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
        let raw = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(opened) = decode(&raw).unwrap() else {
            panic!("typed Map remains editable on reopen");
        };
        assert_eq!(opened.to_bytes().unwrap(), raw);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut original = before.0;
        original["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (original, before.1));
        load(&studio, cx, &expected);
        click(cx, opener);
        assert_staged(cx, wanted);
        click(cx, "cancel-insert");
    }
}

#[gpui::test]
fn saved_map_destination_search_stages_only_existing_writable_datatables(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1320.), px(820.)));
    let seed = json!({
        "schema_version":1,"workflow_id":"map_dest_search","name":"Map",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"map_source","name":"Dữ liệu","type":"DataTable","scope":"input"},
            {"id":"map_mapping","name":"Dữ liệu","type":"Record","scope":"input"},
            {"id":"dest_current","name":"Dữ liệu","type":"DataTable","scope":"local"},
            {"id":"dest_next","name":"Dữ liệu","type":"DataTable","scope":"output"},
            {"id":"wrong_output","name":"Dữ liệu","type":"Record","scope":"output"}
        ],
        "body":[{"id":"mapped","kind":"action","action":"data.map_columns","version":1,
            "inputs":{"table":{"kind":"variable","id":"map_source"},"mapping":{"kind":"variable","id":"map_mapping"}},
            "outputs":{"table":"dest_current"}}]
    });
    load(&studio, cx, &seed);
    let before = snapshot(&studio, cx);
    let opener = "edit-map-columns-destination";
    let hit = "binding-destination-match-dest_next";
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    let selected = |cx: &mut VisualTestContext, expected: &str| {
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("current saved Map Single");
            };
            let [row] = form.rows.as_slice() else {
                panic!("one directed output, not a second mode");
            };
            let [source, mapping, output] = crate::catalog::map_columns_v1_fields().unwrap();
            assert!(std::ptr::eq(row.field, output));
            assert_eq!(
                (&row.field.role, row.field.key),
                (&FieldRole::Output, "table")
            );
            assert_eq!(source.key, output.key);
            assert!(saved_form_fields(form.entry, FormMode::Single(source)).is_none());
            assert!(saved_form_fields(form.entry, FormMode::Single(mapping)).is_none());
            assert!(saved_form_fields(form.entry, FormMode::All).is_none());
            assert!(row.literal().is_none() && row.new_local.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["dest_current", "dest_next"]
            );
            assert_ne!(row.choices[0].1, row.choices[1].1);
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
        });
    };
    let search = |cx: &mut VisualTestContext| {
        click(cx, opener);
        selected(cx, "dest_current");
        assert!(
            cx.debug_bounds("binding-destination-filter").is_some(),
            "the existing Map Table output needs direct typed destination search"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("pinned Map Single");
            };
            assert!(
                form.destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
        });
        cx.simulate_input("DU LIEU");
        cx.run_until_parked();
        assert!(cx.debug_bounds(hit).is_some());
        assert!(
            cx.debug_bounds("binding-destination-match-dest_current")
                .is_some()
        );
        assert!(
            cx.debug_bounds("binding-destination-match-map_source")
                .is_none()
        );
        assert!(
            cx.debug_bounds("binding-destination-match-wrong_output")
                .is_none()
        );
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("dest_next");
        cx.run_until_parked();
        assert!(cx.debug_bounds(hit).is_some());
        assert!(
            cx.debug_bounds("binding-destination-match-dest_current")
                .is_none()
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        selected(cx, "dest_current");
        assert_eq!(snapshot(&studio, cx), before);
    };

    search(cx);
    click(cx, hit);
    selected(cx, "dest_next");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    search(cx);
    studio.update(cx, |s, c| {
        s.document_session = Rc::new(());
        c.notify();
    });
    cx.run_until_parked();
    click(cx, hit);
    selected(cx, "dest_current");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert_eq!(
            picker.error,
            Some(picker.filter.locale.label(Msg::FormStale))
        );
    });
    click(cx, "cancel-insert");

    search(cx);
    click(cx, hit);
    selected(cx, "dest_next");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut desired = before.0.clone();
    desired["revision"] = json!(8);
    desired["body"][0]["outputs"]["table"] = json!("dest_next");
    assert_eq!(snapshot(&studio, cx), (desired.clone(), before.1 + 1));
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("saved Map destination remains editable");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut restored = before.0;
    restored["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (restored, before.1));

    load(&studio, cx, &desired);
    click(cx, opener);
    selected(cx, "dest_next");
    click(cx, "cancel-insert");
}
