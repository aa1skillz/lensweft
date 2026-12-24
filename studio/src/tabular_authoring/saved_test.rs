//! Mounted producer journeys through the actual Properties and Picker controls.
use super::*;
use crate::studio::table_form::presses;

fn properties(cx: &mut VisualTestContext) {
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-alt-b");
        settle(cx);
    }
    click(cx, "saved-table-edit");
}

fn insert(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    id: &str,
) -> (&'static str, &'static str) {
    picker(cx);
    cx.simulate_input(id);
    settle(cx);
    match id {
        "data.sort" => {
            click(cx, "picker-sort-authorized");
            click(cx, "sort-picker-column");
            click(cx, "sort-picker-direction");
            click(cx, "sort-picker-add-key");
            click(cx, "sort-picker-column");
            click(cx, "sort-picker-add-key");
            click(cx, "sort-picker-destination");
            ("sort-picker-submit", "sort-picker-remove-key")
        }
        "data.group" | "data.deduplicate" => {
            let group = id == "data.group";
            click(
                cx,
                if group {
                    "picker-group-authorized"
                } else {
                    "picker-deduplicate-authorized"
                },
            );
            click(cx, "native-grouping-column");
            click(cx, "native-grouping-add-key");
            click(cx, "native-grouping-result");
            if group {
                let bounds = cx.debug_bounds("native-grouping-alias").unwrap();
                cx.simulate_click(
                    point(bounds.center().x, bounds.bottom() - px(10.)),
                    Modifiers::default(),
                );
                cx.simulate_input("Count");
                settle(cx);
                ("native-grouping-submit", "native-grouping-result")
            } else {
                click(cx, "native-grouping-column");
                click(cx, "native-grouping-add-key");
                click(cx, "native-grouping-duplicates");
                ("native-grouping-submit", "native-grouping-remove-key")
            }
        }
        _ => {
            click(cx, offer(VALIDATE));
            click(cx, "native-predicate-column");
            add_rule(studio, cx, FIRST_TEXT);
            click(cx, "native-predicate-column");
            add_rule(studio, cx, SECOND_TEXT);
            click(cx, "native-predicate-destination");
            click(cx, "native-predicate-errors");
            (SUBMIT, "native-predicate-remove-rule")
        }
    }
}

// Replace the real issued schema while Apply is pressed. Keep the same
// captions and IDs in a different order, invalidating the revision only.
fn reject_stale(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    submit: &'static str,
    table: &str,
) {
    use lensweft_editor::workflow::column_identity::authoring_provider::{
        ColumnChange, SchemaChange,
    };
    let before = studio.read_with(cx, |s, _| snapshot(s));
    let point = cx.debug_bounds(submit).unwrap().center();
    cx.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
    studio.update(cx, |s, c| {
        let d = s.document.editable().unwrap().document();
        let table = Id::new(table).unwrap();
        let owner = &mut s.tabular_metadata.as_mut().unwrap().attachment;
        let schema = owner
            .describe_schema(d, &s.document_session, &table)
            .unwrap();
        let change = SchemaChange::Replace {
            expected: schema.revision().clone(),
            columns: schema
                .columns()
                .iter()
                .rev()
                .map(|col| ColumnChange::Keep {
                    id: col.id().clone(),
                    spec: col.spec().clone(),
                })
                .collect(),
        };
        owner
            .change_described_schema(d, &s.document_session, &table, change)
            .unwrap();
        c.notify();
    });
    cx.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(snapshot(s), before);
        let picker = s.picker.as_ref().expect("keep the form open");
        assert_eq!(
            presses::refused(s).or(picker.error),
            Some(s.locale.label(tabular_authoring::saved::STALE))
        );
        if let Some(p) = &picker.predicate {
            assert_eq!(p.draft_choices_for_test().1, 1);
        }
    });
    assert!(cx.debug_bounds(submit).is_some());
    exit(cx);
}

fn journey(app: &mut TestAppContext, id: &str) {
    for (locale, dark, width, height) in [
        (Locale::En, false, 1440., 900.),
        (Locale::Vi, true, 1024., 768.),
        (Locale::En, true, 640., 430.),
        (Locale::Vi, false, 640., 430.),
    ] {
        let (studio, cx) = fixture(app, locale);
        cx.simulate_resize(size(px(1024.), px(768.)));
        studio.update(cx, |s, c| s.apply_theme(dark, c));
        settle(cx);
        click(cx, "define-columns-source");
        for _ in 0..2 {
            click(cx, "schema-add");
            cx.simulate_input("Same");
            settle(cx);
        }
        click(cx, "schema-apply");
        let second = studio.read_with(cx, |s, _| {
            saved_token(
                &s.begin_define_columns(&Id::new("source").unwrap())
                    .unwrap()
                    .columns[1],
            )
        });
        exit(cx);
        let (submit, change) = insert(&studio, cx, id);
        click(cx, submit);
        click(cx, submit);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!(before.2, 1, "insert {id}");
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        properties(cx);
        cx.simulate_keystrokes("tab shift-tab");
        settle(cx);
        click(cx, change);
        exit(cx);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        properties(cx);
        click(cx, change);
        click(cx, submit);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        click(cx, submit);
        let after = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!(after.2, 2, "one saved {id} edit at {width}");
        assert_eq!(before.3, after.3);
        let wire: Value = serde_json::from_slice(&after.0).unwrap();
        let node = &wire["body"][0];
        assert_eq!(node["action"], id);
        let inputs = &node["inputs"];
        let key = match id {
            "data.validate" => {
                let rules = inputs["schema"]["value"]["value"]["all"]
                    .as_array()
                    .unwrap();
                assert_eq!(rules.len(), 1);
                assert_eq!(rules[0]["text"], FIRST_TEXT);
                &rules[0]["column"]["column_id"]
            }
            "data.sort" => {
                let keys = inputs["columns"]["value"]["value"].as_array().unwrap();
                assert_eq!(keys.len(), 1);
                assert_eq!(keys[0]["value"]["direction"]["value"], "desc");
                &keys[0]["value"]["column"]["value"]["column_id"]["value"]
            }
            _ => {
                if id == "data.group" {
                    assert_eq!(node["outputs"]["table"], "errors");
                    assert_eq!(inputs["aggregations"]["value"]["value"]["alias"], "Count");
                }
                let keys = inputs["keys"]["value"]["value"].as_array().unwrap();
                assert_eq!(keys.len(), 1);
                &keys[0]["value"]["column_id"]["value"]
            }
        };
        assert_eq!(key, second.as_str());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        settle(cx);
        let reopened = Document::open(path).unwrap();
        assert_eq!(reopened.editable().unwrap().workflow_bytes(), after.0);
        if width == 1440. {
            properties(cx);
            click(cx, submit);
            reject_stale(&studio, cx, submit, "source");
        }
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        let restored = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!((restored.1, restored.2), (before.1, before.2));
        let body = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap()["body"].clone();
        assert_eq!(body(&restored.0), body(&before.0));
    }
}

#[gpui::test]
fn validate(app: &mut TestAppContext) {
    journey(app, "data.validate");
}
#[gpui::test]
fn sort(app: &mut TestAppContext) {
    journey(app, "data.sort");
}
#[gpui::test]
fn group(app: &mut TestAppContext) {
    journey(app, "data.group");
}
#[gpui::test]
fn deduplicate(app: &mut TestAppContext) {
    journey(app, "data.deduplicate");
}

fn join_wire() -> Value {
    let mut wire: Value = serde_json::from_slice(INPUT).unwrap();
    wire["variables"].as_array_mut().unwrap().insert(
        1,
        json!({"id":"right","name":"Input rows","type":"DataTable","scope":"input"}),
    );
    let column = |table: &str| {
        let text = |value: &str| json!({"type":"Text","value":value});
        json!({"type":"Record","value":{"table_id":text(table),"provider_id":text("prior"),"schema_id":text(table),"schema_revision":text("old"),"column_id":text("old_column")}})
    };
    let pair = json!({"type":"Record","value":{"left":column("source"),"right":column("right")}});
    let literal =
        |kind: &str, value: Value| json!({"kind":"literal","value":{"type":kind,"value":value}});
    wire["body"] = json!([{"kind":"action","id":"saved","action":"data.join","version":1,
        "inputs":{"left":{"kind":"variable","id":"source"},"right":{"kind":"variable","id":"right"},
        "keys":literal("List",json!([pair])),"mode":literal("Text",json!("inner")),"cardinality":literal("Text",json!("one_to_one"))},
        "outputs":{"table":"valid","unmatched":"errors"}}]);
    wire
}

#[gpui::test]
fn join(app: &mut TestAppContext) {
    for (locale, dark, width, height) in [
        (Locale::En, false, 1440., 900.),
        (Locale::Vi, true, 1024., 768.),
        (Locale::En, true, 640., 430.),
        (Locale::Vi, false, 640., 430.),
    ] {
        let (studio, cx) = fixture(app, locale);
        exit(cx);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("join.lwflow");
        std::fs::write(&path, serde_json::to_vec(&join_wire()).unwrap()).unwrap();
        let mut doc = Document::open(path.clone()).unwrap();
        doc.editable_mut().unwrap().selected = Some(Id::new("saved").unwrap());
        cx.simulate_resize(size(px(1024.), px(768.)));
        studio.update_in(cx, |s, w, c| {
            s.replace_document(doc, "Join", w, c);
            s.apply_theme(dark, c);
            s.open_variables(w, c);
        });
        settle(cx);
        cx.simulate_keystrokes("alt-i");
        settle(cx);
        for (selector, names) in [
            ("define-columns-source", ["A", "B"]),
            ("define-columns-right", ["C", "D"]),
        ] {
            click(cx, selector);
            for name in names {
                click(cx, "schema-add");
                cx.simulate_input(name);
                settle(cx);
            }
            click(cx, "schema-apply");
        }
        let ids = studio.read_with(cx, |s, _| {
            [("source", 1), ("right", 0)].map(|(table, index)| {
                saved_token(
                    &s.begin_define_columns(&Id::new(table).unwrap())
                        .unwrap()
                        .columns[index],
                )
            })
        });
        exit(cx);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        // The pair of the step has a column that is gone. It is chosen again.
        let fill = |cx: &mut VisualTestContext| {
            properties(cx);
            assert!(
                cx.debug_bounds("join-older").is_some(),
                "it says what changes"
            );
            for (side, column) in [1, 0].into_iter().enumerate() {
                let part = table_form::PairPart::Column(side);
                presses::choose(&studio, cx, table_form::Open::Pair(0, part), column);
            }
        };
        fill(cx);
        exit(cx);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        fill(cx);
        assert_eq!(presses::apply(&studio, cx), None);
        let after = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!(after.2, 1);
        let wire: Value = serde_json::from_slice(&after.0).unwrap();
        let pair = &wire["body"][0]["inputs"]["options"]["value"]["value"]["pairs"][0];
        for (side, id) in ["left", "right"].into_iter().zip(ids) {
            assert_eq!(pair[side]["column_id"], id.as_str());
        }
        assert_eq!(wire["body"][0]["id"], "saved");
        cx.simulate_keystrokes("ctrl-s");
        settle(cx);
        assert_eq!(
            Document::open(path)
                .unwrap()
                .editable()
                .unwrap()
                .workflow_bytes(),
            after.0
        );
        if width == 1440. {
            properties(cx);
            assert!(cx.debug_bounds("join-older").is_none(), "version 2 now");
            reject_stale(&studio, cx, "table-form-apply", "right");
        }
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        let restored = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!((restored.1, restored.2), (before.1, before.2));
        assert_eq!(
            serde_json::from_slice::<Value>(&restored.0).unwrap()["body"],
            join_wire()["body"]
        );
    }
}

#[gpui::test]
fn cold_saved_steps_use_the_bound_input_even_when_its_namesake_was_defined_first(
    app: &mut TestAppContext,
) {
    for filter in [true, false] {
        let mut wire = join_wire();
        let right =
            wire["body"][0]["inputs"]["keys"]["value"]["value"][0]["value"]["right"].clone();
        let table = json!({"kind":"variable","id":"right"});
        wire["body"][0] = if filter {
            let rule = json!({"column":{"table_id":"right","provider_id":"prior","schema_id":"right",
                "schema_revision":"old","column_id":"old_column"},"op":"eq","text":"old"});
            json!({"kind":"action","id":"saved","action":"data.filter","version":1,
                "inputs":{"table":table,"condition":{"kind":"literal","value":{"type":"JSON","value":{"all":[rule]}}}},
                "outputs":{"table":"valid"}})
        } else {
            json!({"kind":"action","id":"saved","action":"data.deduplicate","version":1,
                "inputs":{"table":table,"keys":{"kind":"literal","value":{"type":"List","value":[right]}},
                "policy":{"kind":"literal","value":{"type":"Text","value":"keep_first"}}},
                "outputs":{"table":"valid","duplicates":"errors"}})
        };
        let (studio, cx) = fixture(app, Locale::En);
        exit(cx);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secondary.lwflow");
        std::fs::write(&path, serde_json::to_vec(&wire).unwrap()).unwrap();
        let mut doc = Document::open(path).unwrap();
        doc.editable_mut().unwrap().selected = Some(Id::new("saved").unwrap());
        studio.update_in(cx, |s, w, c| {
            s.replace_document(doc, "Secondary input", w, c);
            s.open_variables(w, c);
        });
        settle(cx);
        cx.simulate_keystrokes("alt-i");
        settle(cx);
        for selector in ["define-columns-source", "define-columns-right"] {
            click(cx, selector);
            click(cx, "schema-add");
            cx.simulate_input("Same");
            settle(cx);
            click(cx, "schema-apply");
        }
        let expected = studio.read_with(cx, |s, _| {
            saved_token(
                &s.begin_define_columns(&Id::new("right").unwrap())
                    .unwrap()
                    .columns[0],
            )
        });
        exit(cx);
        properties(cx);
        if filter {
            // The form names the old column and offers those of this table.
            assert_eq!(presses::columns(&studio, cx), ["Unresolved column"]);
            assert_eq!(presses::apply(&studio, cx), Some("Choose a column"));
            presses::first_rule(&studio, cx, (0, 0), FIRST_TEXT);
            assert_eq!(presses::apply(&studio, cx), None);
        } else {
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.picker.as_ref().unwrap().error,
                    Some(s.locale.label(tabular_authoring::saved::RESELECT))
                )
            });
            click(cx, "native-grouping-remove-key");
            click(cx, "native-grouping-add-key");
            click(cx, "native-grouping-submit");
            click(cx, "native-grouping-submit");
        }
        let after = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!(after.2, 1);
        let updated: Value = serde_json::from_slice(&after.0).unwrap();
        let inputs = &updated["body"][0]["inputs"];
        assert_eq!(inputs["table"]["id"], "right");
        let id = if filter {
            &inputs["condition"]["value"]["value"]["rules"][0]["column"]["column_id"]
        } else {
            &inputs["keys"]["value"]["value"][0]["value"]["column_id"]["value"]
        };
        assert_eq!(id, expected.as_str());
    }
}
