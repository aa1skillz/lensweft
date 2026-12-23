//! Independent review: loops with a multi-selection, imported names, and the
//! typed If condition editor when the draft changes under it.
use super::*;

fn focus_is_painted(cx: &mut VisualTestContext) -> bool {
    cx.update(|w, c| w.focused(c).is_some_and(|focus| focus.is_rendered(w)))
}

#[gpui::test]
fn review3_deleting_a_loop_leaves_no_deleted_step_selected(app: &mut TestAppContext) {
    for (locale, extent) in [(Locale::En, SIZES[0]), (Locale::Vi, SIZES[2])] {
        let (studio, cx) = mount(app, &nested(), locale, extent, View::Steps);
        let original = body(&studio, cx);
        select(&studio, cx, "outer");
        // Ctrl+Space adds a step of the loop's own body to the selection.
        tab_to_canvas(&studio, cx, "node-trim_file");
        keys(cx, "ctrl-space");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected, Some(Id::new("outer").unwrap()));
            assert_eq!(draft.additional_steps.len(), 1);
        });
        tab_to_canvas(&studio, cx, "node-outer");
        keys(cx, "delete");
        assert_eq!(
            body(&studio, cx).as_array().unwrap().len(),
            3,
            "loop deleted"
        );
        assert_eq!(undo_depth(&studio, cx), 1);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            for id in draft.selected.iter().chain(&draft.additional_steps) {
                assert!(
                    draft.node(id).is_some(),
                    "step {} is selected but was deleted with its loop",
                    id.as_str()
                );
            }
        });
        keys(cx, "ctrl-z");
        assert_eq!(body(&studio, cx), original);
    }
}

#[gpui::test]
fn review3_loop_with_a_padded_imported_item_name_can_be_duplicated(app: &mut TestAppContext) {
    let raw = wire(
        json!([
            list("parts", "Parts"),
            text("part", "Part "),
            text("one", "One")
        ]),
        json!([
            split("make", "parts", "a,b"),
            each(
                "loop",
                "parts",
                "part",
                json!([trim("clean", "part", "one")])
            )
        ]),
    );
    let (studio, cx) = mount(app, &raw, Locale::En, SIZES[0], View::Steps);
    select(&studio, cx, "loop");
    tab_to_canvas(&studio, cx, "node-loop");
    keys(cx, "ctrl-d");
    assert_eq!(
        body(&studio, cx).as_array().unwrap().len(),
        3,
        "Duplicate refused a valid loop because its item name ends in a space"
    );
    assert_eq!(undo_depth(&studio, cx), 1);
}

fn typed_if() -> Vec<u8> {
    wire(
        json!([{"id":"flag","name":"Flag","type":"Boolean","scope":"input"}]),
        json!([
            {"kind":"if","version":2,"id":"check","then":[],"else":[],
             "condition":{"kind":"literal","value":{"type":"Boolean","value":false}}},
            split("tail_a", "parts", "a"),
            split("tail_b", "parts", "b")
        ]),
    )
}

#[gpui::test]
fn review3_undo_with_the_condition_editor_open_keeps_the_keyboard_working(
    app: &mut TestAppContext,
) {
    for (locale, extent) in [(Locale::En, SIZES[0]), (Locale::Vi, SIZES[2])] {
        let mut raw: Value = serde_json::from_slice(&typed_if()).unwrap();
        raw["variables"]
            .as_array_mut()
            .unwrap()
            .push(list("parts", "Parts"));
        let raw = serde_json::to_vec(&raw).unwrap();
        let (studio, cx) = mount(app, &raw, locale, extent, View::Steps);
        select(&studio, cx, "tail_a");
        keys(cx, "alt-down");
        assert_eq!(undo_depth(&studio, cx), 1);
        tab_to_canvas(&studio, cx, "node-check");
        keys(cx, "enter");
        tab_to(&studio, cx, "condition", |s, _| {
            Some(s.condition_focus.clone())
        });
        keys(cx, "enter");
        assert!(studio.read_with(cx, |s, _| s.typed_condition_editor.is_some()));
        assert!(focus_is_painted(cx));
        keys(cx, "ctrl-z");
        assert_eq!(undo_depth(&studio, cx), 0, "Undo ran");
        assert!(studio.read_with(cx, |s, _| s.typed_condition_editor.is_none()));
        assert!(
            focus_is_painted(cx),
            "focus is on a control of the closed condition editor"
        );
        // The next shortcut still reaches Studio.
        keys(cx, "alt-1");
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.editable().unwrap().view, View::Flowchart);
        });
    }
}

#[gpui::test]
fn review3_set_variable_destination_never_offers_a_loop_item(app: &mut TestAppContext) {
    let raw = wire(
        json!([
            list("parts", "Parts"),
            text("part", "Part"),
            text("one", "One"),
            text("two", "Two")
        ]),
        json!([
            split("make", "parts", "a,b"),
            each(
                "loop",
                "parts",
                "part",
                json!([
                    {"kind":"action","id":"set","action":lensweft_editor::SET_VARIABLE_ID,"version":1,
                     "inputs":{"value":{"kind":"literal","value":{"type":"Text","value":"x"}}},
                     "outputs":{"value":"one"}}
                ])
            )
        ]),
    );
    let (studio, cx) = mount(app, &raw, Locale::En, SIZES[0], View::Steps);
    select(&studio, cx, "set");
    let mut offered = None;
    for _ in 0..80 {
        keys(cx, "tab");
        let in_field = cx.update(|w, c| {
            studio
                .read(c)
                .file_focus
                .iter()
                .any(|focus| focus.is_focused(w))
        });
        if !in_field {
            continue;
        }
        keys(cx, "enter");
        offered = studio.read_with(cx, |s, _| match &s.picker.as_ref()?.phase {
            Phase::Bindings(form) => Some(form.test_choices(0)).filter(|rows| !rows.is_empty()),
            _ => None,
        });
        if offered.is_some() {
            break;
        }
        keys(cx, "escape");
    }
    let offered = offered.expect("the saved destination form");
    assert!(
        offered.iter().any(|row| row.starts_with("Two")),
        "{offered:?}"
    );
    assert!(
        !offered
            .iter()
            .any(|row| row.starts_with("Part ") || row == "Part"),
        "the loop writes its item, but Set variable offers it: {offered:?}"
    );
}

/// Buttons of one screen that share an accessible name.
fn repeated_buttons(tree: &str) -> Vec<String> {
    fn walk(value: &Value, seen: &mut std::collections::BTreeMap<String, usize>) {
        match value {
            Value::Object(map) => {
                let role = map.get("role").map(Value::to_string).unwrap_or_default();
                if role.contains("Button") || role.contains("Option") {
                    let name = map.get("label").or_else(|| map.get("name"));
                    if let Some(name) = name.and_then(Value::as_str) {
                        *seen.entry(name.to_owned()).or_default() += 1;
                    }
                }
                map.values().for_each(|value| walk(value, seen));
            }
            Value::Array(rows) => rows.iter().for_each(|value| walk(value, seen)),
            _ => {}
        }
    }
    let mut seen = Default::default();
    walk(&serde_json::from_str(tree).unwrap(), &mut seen);
    assert!(!seen.is_empty(), "no buttons found in the tree");
    seen.into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(name, count)| format!("{name} x{count}"))
        .collect()
}

#[gpui::test]
fn review3_nested_loop_controls_have_distinct_names(app: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = mount(app, &nested(), locale, SIZES[0], View::Steps);
        select(&studio, cx, "outer");
        let repeated = repeated_buttons(&tree(cx));
        assert!(repeated.is_empty(), "same accessible name: {repeated:?}");
        let focus = |s: &Studio, _: &App| Some(s.loop_focus[0].clone());
        tab_to(&studio, cx, "List", focus);
        keys(cx, "enter");
        let repeated = repeated_buttons(&tree(cx));
        assert!(repeated.is_empty(), "same accessible name: {repeated:?}");
    }
}

#[gpui::test]
fn review3_cancelled_loop_edits_change_nothing_and_return_focus(app: &mut TestAppContext) {
    for (locale, extent) in [(Locale::En, SIZES[0]), (Locale::Vi, SIZES[2])] {
        let (studio, cx) = mount(app, &nested(), locale, extent, View::Steps);
        let before = bytes(&studio, cx);
        tab_to_canvas(&studio, cx, "node-inner");
        keys(cx, "enter");
        for row in [0, 1] {
            let focus = move |s: &Studio, _: &App| Some(s.loop_focus[row].clone());
            tab_to(&studio, cx, "loop property", focus);
            keys(cx, "enter");
            assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
            keys(cx, "escape");
            assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
            assert!(
                cx.update(|w, c| studio.read(c).loop_focus[row].is_focused(w)),
                "Escape returns to the property that opened the form"
            );
        }
        assert_eq!(bytes(&studio, cx), before);
        assert_eq!(undo_depth(&studio, cx), 0);
    }
}
