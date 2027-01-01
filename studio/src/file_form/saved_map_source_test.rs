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
    cx.simulate_keystrokes("alt-3 home");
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
    crate::studio::step_shown::one_field_at_a_time::turn_on();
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
    assert!(crate::studio::step_menu::test_presses::offers_all_fields(
        cx
    ));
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
    crate::studio::step_shown::one_field_at_a_time::turn_on();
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
    assert!(crate::studio::step_menu::test_presses::offers_all_fields(
        cx
    ));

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
    crate::studio::step_shown::one_field_at_a_time::turn_on();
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
    crate::studio::step_shown::one_field_at_a_time::turn_on();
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
    assert!(crate::studio::step_menu::test_presses::offers_all_fields(
        cx
    ));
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

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_map_mapping_ignores_a_held_record_result_across_query_repaint(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
    };

    let seed = json!({
        "schema_version":1,"workflow_id":"held_map_mapping","name":"Map",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"table_in","name":"Shared mapping","type":"DataTable","scope":"input"},
            {"id":"record_first","name":"Shared mapping","type":"Record","scope":"input"},
            {"id":"record_next","name":"Shared mapping","type":"Record","scope":"input"},
            {"id":"table_out","name":"Shared mapping","type":"DataTable","scope":"output"},
            {"id":"record_local","name":"Shared mapping","type":"Record","scope":"local"},
            {"id":"record_output","name":"Shared mapping","type":"Record","scope":"output"}
        ],
        "body":[{"id":"mapped","kind":"action","action":"data.map_columns","version":1,
            "inputs":{"table":{"kind":"variable","id":"table_in"},"mapping":{"kind":"variable","id":"record_first"}},
            "outputs":{"table":"table_out"}}]
    });
    load(&studio, cx, &seed);
    let before = snapshot(&studio, cx);
    click(cx, "edit-map-columns-mapping");
    assert!(cx.debug_bounds("binding-source-filter").is_some());
    cx.simulate_keystrokes("tab");
    draw(cx);
    let query = cx.update(|w, c| {
        let s = studio.read(c);
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("saved Mapping Single");
        };
        let [row] = form.rows.as_slice() else {
            panic!("one directed Mapping row");
        };
        assert_eq!((&row.field.role, row.field.key, &row.field.ty),
            (&FieldRole::Input, "mapping", &FieldType::Record));
        assert!(row.literal().is_none() && row.new_local.is_none());
        assert_eq!(
            row.choices.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            ["record_first", "record_next"],
            "only already-declared Workflow Input Records, not similarly named tables or writable Records"
        );
        let filter = form.destination_filter.as_ref().unwrap();
        assert!(form.destination_filter_current(s));
        assert!(filter.input.focus_handle(c).is_focused(w));
        filter.input.clone()
    });
    let selected = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("saved Mapping Single");
            };
            form.rows[0].selected().unwrap().0.clone()
        })
    };

    cx.simulate_input("record_next");
    cx.simulate_keystrokes("tab");
    draw(cx);
    let selector = "binding-source-match-record_next";
    let center = cx
        .debug_bounds(selector)
        .expect("exact Record result")
        .center();
    let verify_live_result = |cx: &mut VisualTestContext, text: &str| {
        assert!(cx.debug_bounds(selector).unwrap().contains(&center));
        studio.read_with(cx, |s, c| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("same saved Mapping Single");
            };
            let [row] = form.rows.as_slice() else {
                panic!("same exact row");
            };
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(form.destination_filter_current(s));
            assert!(
                form.scroll.bounds().contains(&center) && filter.scroll.bounds().contains(&center)
            );
            assert_eq!(filter.input.read(c).value(), text);
            let matches = filter.visible_indices(row, c);
            let [only] = matches.as_slice() else {
                panic!("one match across query paints");
            };
            assert_eq!(row.choices[*only].0.as_str(), "record_next");
        });
    };

    verify_live_result(cx, "record_next");
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    });
    assert_eq!(selected(cx).as_str(), "record_first");
    // The existing input can settle edits during a pointer press. Keep the
    // same result ID, focus handle and geometry on every repaint.
    for query_text in ["RECORD_NEXT", "record_next"] {
        studio.update_in(cx, |_, w, c| {
            query.update(c, |field, c| {
                let len = field.value().encode_utf16().count();
                field.replace_text_in_range(Some(0..len), query_text, w, c);
            });
        });
        draw(cx);
        verify_live_result(cx, query_text);
    }
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
    });
    draw(cx);
    assert_eq!(
        selected(cx).as_str(),
        "record_first",
        "retired Mapping query must not stage"
    );
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, selector);
    assert_eq!(
        selected(cx).as_str(),
        "record_next",
        "fresh click stages the eligible Record"
    );
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["mapping"] = json!({"kind":"variable","id":"record_next"});
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
    let authored = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&authored).unwrap() else {
        panic!("directed Map v1 still reopens");
    };
    assert_eq!(reopened.to_bytes().unwrap(), authored);
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    let mut original = before.0;
    original["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (original, before.1));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_map_output_search_and_choice_do_not_alias_distinct_local_ids(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let seed = json!({
        "schema_version":1,"workflow_id":"map_output_identity","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"table_source","name":"Source","type":"DataTable","scope":"input"},
            {"id":"mapping","name":"Rules","type":"Record","scope":"input"},
            {"id":"out_a","name":"Repeated mapped result","type":"DataTable","scope":"local"},
            {"id":"out_alias","name":"Repeated mapped result · out_a","type":"DataTable","scope":"local"},
            {"id":"out_b","name":"Repeated mapped result","type":"DataTable","scope":"local"},
            {"id":"published","name":"Repeated mapped result · out_b","type":"DataTable","scope":"output"},
            {"id":"out_wrong_type","name":"Repeated mapped result decoy","type":"Record","scope":"output"}
        ],
        "body":[{"kind":"action","id":"mapped","action":"data.map_columns","version":1,
            "inputs":{"table":{"kind":"variable","id":"table_source"},
                      "mapping":{"kind":"variable","id":"mapping"}},
            "outputs":{"table":"out_a"}}]
    });
    let locale = Locale::Vi;
    load(&studio, cx, &seed);
    studio.update(cx, |s, c| {
        s.locale = locale;
        c.notify();
    });
    cx.run_until_parked();
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
    };
    let read_accessible = |cx: &mut VisualTestContext, pref: &str| {
        draw(cx);
        cx.update(|w, _| {
            let json = w
                .debug_a11y_tree_json()
                .expect("real TestApp accessibility bridge");
            let tree: Value = serde_json::from_str(&json).unwrap();
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter_map(|row| {
                    let aria = &row["aria"];
                    aria["label"]
                        .as_str()
                        .filter(|label| aria["role"] == "Button" && label.starts_with(pref))
                        .map(str::to_owned)
                })
                .collect::<Vec<_>>()
        })
    };
    let before = snapshot(&studio, cx);
    let before_history = studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().editor().history_state()
    });
    let selector = "map-saved-table-destination";
    let chooser_prefix = format!("{} · {{", locale.label(crate::catalog::words::RESULT));
    let read_choice = |cx: &mut VisualTestContext, expected: &str, scope: Msg| {
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("real saved Map Single");
            };
            let [row] = form.rows.as_slice() else {
                panic!("one directed output")
            };
            assert_eq!(
                (&row.field.role, row.field.key),
                (&FieldRole::Output, "table")
            );
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
        });
        let labels = read_accessible(cx, &chooser_prefix);
        let [label] = labels.as_slice() else {
            panic!("one real staged output button, got {labels:?}")
        };
        assert!(label.ends_with(locale.label(scope)));
        label.clone()
    };

    click(cx, "edit-map-columns-destination");
    cx.simulate_resize(size(px(640.), px(820.)));
    draw(cx);
    let first = read_choice(cx, "out_a", Msg::BindingLocal);
    click(cx, selector);
    let alias = read_choice(cx, "out_alias", Msg::BindingLocal);
    assert_ne!(
        first, alias,
        "different writable IDs in the same scope painted the same caption"
    );
    assert!(first.contains("[out_a]") && alias.contains("[out_alias]"));
    let bounds = cx.debug_bounds(selector).unwrap();
    let id = cx.debug_bounds("map-destination-choice-stable-id").unwrap();
    assert!(id.size.width > px(0.) && id.right() <= bounds.right());
    assert!(id.size.height > px(0.) && id.bottom() <= bounds.bottom());
    click(cx, selector);
    let local = read_choice(cx, "out_b", Msg::BindingLocal);
    assert!(local.contains("Repeated mapped result · out_b") && !local.contains("["));
    assert!(
        cx.debug_bounds("map-destination-choice-stable-id")
            .is_none()
    );
    click(cx, selector);
    let published = read_choice(cx, "published", Msg::BindingOutput);
    assert!(published.contains("Repeated mapped result · out_b") && !published.contains("["));
    assert!(
        cx.debug_bounds("map-destination-choice-stable-id")
            .is_none()
    );
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    cx.simulate_resize(size(px(1320.), px(820.)));
    draw(cx);
    click(cx, "edit-map-columns-destination");
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("saved Single")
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
    // Both alias rows fit the native result viewport. Don't infer visibility
    // of scrolled-off rows from accessibility dispatch-tree registration.
    cx.simulate_input("out_a");
    draw(cx);
    let results = read_accessible(cx, "Repeated mapped result");
    assert_eq!(results.len(), 2);
    for token in ["[out_a]", "[out_alias]"] {
        assert_eq!(
            results.iter().filter(|text| text.contains(token)).count(),
            1
        );
    }
    assert!(
        cx.debug_bounds("binding-destination-match-out_wrong_type")
            .is_none()
    );
    assert!(
        cx.debug_bounds("binding-destination-match-table_source")
            .is_none()
    );
    assert!(
        cx.debug_bounds("map-destination-filter-stable-id-out_a")
            .is_some()
    );
    assert!(
        cx.debug_bounds("map-destination-filter-stable-id-out_alias")
            .is_some()
    );
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("out_b");
    draw(cx);
    let scopes = read_accessible(cx, "Repeated mapped result");
    assert_eq!(scopes.len(), 2);
    assert!(
        scopes
            .iter()
            .any(|text| text.ends_with(locale.label(Msg::BindingLocal)))
    );
    assert!(
        scopes
            .iter()
            .any(|text| text.ends_with(locale.label(Msg::BindingOutput)))
    );
    assert!(
        cx.debug_bounds("map-destination-filter-stable-id-out_b")
            .is_none()
    );
    assert!(
        cx.debug_bounds("map-destination-filter-stable-id-published")
            .is_none()
    );
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("out_alias");
    draw(cx);
    click(cx, "binding-destination-match-out_alias");
    assert_eq!(read_choice(cx, "out_alias", Msg::BindingLocal), alias);
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["table"] = json!("out_alias");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));

    // Only a new synthetic workflow document, never a CSV or workbook operand.
    assert!(!cx.did_prompt_for_paths());
    let folder = tempfile::tempdir().unwrap();
    let saved = folder.path().join("map-table-output-choice.lwflow");
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    draw(cx);
    let bytes = std::fs::read(&saved).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);

    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    let mut original = before.0.clone();
    original["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (original, before.1));
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .history_state()),
        before_history
    );

    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![saved]));
    draw(cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(locale.label(Msg::Discard));
    draw(cx);
    assert_eq!(snapshot(&studio, cx), (expected, 0));
    assert_eq!(
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes()),
        bytes
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_map_destination_ignores_a_held_datatable_result_across_query_repaint(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler;

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
    };

    let seed = json!({
        "schema_version":1,"workflow_id":"held_map_destination","name":"Map",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"table_in","name":"Shared data","type":"DataTable","scope":"input"},
            {"id":"mapping","name":"Shared data","type":"Record","scope":"input"},
            {"id":"dest_current","name":"Shared data","type":"DataTable","scope":"local"},
            {"id":"dest_next","name":"Shared data","type":"DataTable","scope":"output"},
            {"id":"record_output","name":"Shared data","type":"Record","scope":"output"}
        ],
        "body":[{"id":"mapped","kind":"action","action":"data.map_columns","version":1,
            "inputs":{"table":{"kind":"variable","id":"table_in"},"mapping":{"kind":"variable","id":"mapping"}},
            "outputs":{"table":"dest_current"}}]
    });
    load(&studio, cx, &seed);
    let before = snapshot(&studio, cx);
    click(cx, "edit-map-columns-destination");
    assert!(cx.debug_bounds("binding-destination-filter").is_some());
    cx.simulate_keystrokes("tab");
    draw(cx);
    let query = cx.update(|w, c| {
        let s = studio.read(c);
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("saved Table destination Single");
        };
        let [row] = form.rows.as_slice() else {
            panic!("one directed Table output");
        };
        let [source, mapping, destination] = crate::catalog::map_columns_v1_fields().unwrap();
        assert!(std::ptr::eq(row.field, destination));
        assert_eq!((source.key, row.field.key), ("table", "table"));
        assert_eq!(
            (&row.field.role, row.field.key, &row.field.ty),
            (&FieldRole::Output, "table", &FieldType::DataTable)
        );
        assert!(saved_form_fields(form.entry, FormMode::Single(source)).is_none());
        assert!(saved_form_fields(form.entry, FormMode::Single(mapping)).is_none());
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        assert!(row.literal().is_none() && row.new_local.is_none());
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["dest_current", "dest_next"],
            "only writable DataTable IDs, not the same-key source or a same-name Record output"
        );
        let filter = form.destination_filter.as_ref().unwrap();
        assert!(form.destination_filter_current(s));
        assert!(filter.input.focus_handle(c).is_focused(w));
        filter.input.clone()
    });
    let selected = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("saved Table destination Single");
            };
            form.rows[0].selected().unwrap().0.clone()
        })
    };

    cx.simulate_input("dest_next");
    cx.simulate_keystrokes("tab");
    draw(cx);
    let selector = "binding-destination-match-dest_next";
    let center = cx
        .debug_bounds(selector)
        .expect("exact DataTable result")
        .center();
    let verify_live_result = |cx: &mut VisualTestContext, text: &str| {
        assert!(cx.debug_bounds(selector).unwrap().contains(&center));
        studio.read_with(cx, |s, c| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("same saved Table destination Single");
            };
            let [row] = form.rows.as_slice() else {
                panic!("same exact row");
            };
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(form.destination_filter_current(s));
            assert!(
                form.scroll.bounds().contains(&center) && filter.scroll.bounds().contains(&center)
            );
            assert_eq!(filter.input.read(c).value(), text);
            let matches = filter.visible_indices(row, c);
            let [only] = matches.as_slice() else {
                panic!("one match across query paints");
            };
            assert_eq!(row.choices[*only].0.as_str(), "dest_next");
        });
    };

    verify_live_result(cx, "dest_next");
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    });
    assert_eq!(selected(cx).as_str(), "dest_current");
    // The existing input can settle edits during a pointer press. Keep the
    // same result ID, focus handle and geometry on every repaint.
    for query_text in ["DEST_NEXT", "dest_next"] {
        studio.update_in(cx, |_, w, c| {
            query.update(c, |field, c| {
                let len = field.value().encode_utf16().count();
                field.replace_text_in_range(Some(0..len), query_text, w, c);
            });
        });
        draw(cx);
        verify_live_result(cx, query_text);
    }
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
    });
    draw(cx);
    assert_eq!(
        selected(cx).as_str(),
        "dest_current",
        "retired Map destination query must not stage"
    );
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, selector);
    assert_eq!(
        selected(cx).as_str(),
        "dest_next",
        "fresh click stages the currently eligible writable DataTable"
    );
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["table"] = json!("dest_next");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
    let authored = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&authored).unwrap() else {
        panic!("directed Map v1 still reopens");
    };
    assert_eq!(reopened.to_bytes().unwrap(), authored);
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    let mut original = before.0;
    original["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (original, before.1));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}
