//! Mounted producer journeys through the actual Properties and Picker controls.
use super::*;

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
            let op = if id == "data.filter" {
                FILTER
            } else {
                VALIDATE
            };
            click(cx, offer(op));
            click(cx, "native-predicate-column");
            add_rule(studio, cx, FIRST_TEXT);
            click(cx, "native-predicate-column");
            add_rule(studio, cx, SECOND_TEXT);
            click(cx, "native-predicate-destination");
            if op == VALIDATE {
                click(cx, "native-predicate-errors");
            }
            (SUBMIT, "native-predicate-remove-rule")
        }
    }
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
            s.begin_define_columns(&Id::new("source").unwrap())
                .unwrap()
                .columns[1]
                .0
                .clone()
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
            "data.filter" | "data.validate" => {
                let input = if id == "data.filter" {
                    "condition"
                } else {
                    "schema"
                };
                let rules = inputs[input]["value"]["value"]["all"].as_array().unwrap();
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
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        let restored = studio.read_with(cx, |s, _| snapshot(s));
        assert_eq!((restored.1, restored.2), (before.1, before.2));
        let body = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap()["body"].clone();
        assert_eq!(body(&restored.0), body(&before.0));
    }
}

#[gpui::test]
fn filter(app: &mut TestAppContext) {
    journey(app, "data.filter");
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
