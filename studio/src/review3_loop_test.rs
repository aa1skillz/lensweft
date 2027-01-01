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
        // The guide that repairs a step opens one field at a time.
        crate::studio::step_shown::one_field_at_a_time::turn_on();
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
            assert!(s.document.editable().unwrap().view == View::Flowchart);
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
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("expected the saved destination form");
        };
        let offered: Vec<_> = form.test_destinations().map(Id::as_str).collect();
        assert!(offered.contains(&"two"), "{offered:?}");
        assert!(!offered.contains(&"part"), "{offered:?}");
    });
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
fn review3_insertion_gaps_of_nested_loop_bodies_have_distinct_names(app: &mut TestAppContext) {
    for (locale, scope) in [(Locale::En, "Loop body"), (Locale::Vi, "Thân vòng lặp")] {
        let (_studio, cx) = mount(app, &nested(), locale, SIZES[0], View::Steps);
        let repeated: Vec<_> = repeated_buttons(&tree(cx))
            .into_iter()
            .filter(|name| name.contains(scope))
            .collect();
        assert!(repeated.is_empty(), "same accessible name: {repeated:?}");
    }
}

/// Twenty lists that share one name, and a loop over the last of them.
fn many_lists() -> Vec<u8> {
    let ids: Vec<_> = (0..20).map(|n| format!("list_{n:02}")).collect();
    let mut variables: Vec<_> = ids.iter().map(|id| list(id, "Parts")).collect();
    variables.push(text("part", "Part"));
    let mut steps: Vec<_> = ids
        .iter()
        .map(|id| split(&format!("make_{id}"), id, "a,b"))
        .collect();
    steps.push(each("loop", "list_19", "part", json!([])));
    wire(json!(variables), json!(steps))
}

fn open_list_choice(
    app: &mut TestAppContext,
    locale: Locale,
) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = mount(app, &many_lists(), locale, SIZES[2], View::Steps);
    // The guide that repairs a step opens one field at a time.
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    studio.update_in(cx, |s, w, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("loop").unwrap());
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
        c.notify();
    });
    draw(cx);
    tab_to(&studio, cx, "List", |s, _| Some(s.loop_focus[0].clone()));
    keys(cx, "enter");
    (studio, cx)
}

fn in_view(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let window = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(SIZES[2].0), px(SIZES[2].1)),
    };
    let field = cx.debug_bounds("field-inline-0").expect("field-inline-0");
    let at = cx.debug_bounds(selector).expect(selector);
    window.contains(&at.origin)
        && window.contains(&at.bottom_right())
        && field.contains(&at.center())
}

fn list_focus(row: usize) -> impl Fn(&Studio, &App) -> Option<FocusHandle> {
    move |s, c| match &s.picker.as_ref()?.phase {
        Phase::Loop(form) => form.controls(c).get(row).cloned(),
        _ => None,
    }
}

#[gpui::test]
fn review3_opening_the_list_choice_shows_the_focused_current_list(app: &mut TestAppContext) {
    let (studio, cx) = open_list_choice(app, Locale::En);
    let focused = cx
        .update(|w, c| list_focus(19)(studio.read(c), c).is_some_and(|focus| focus.is_focused(w)));
    assert!(focused, "the current list has focus");
    let at = cx.debug_bounds("field-inline-choice-0-19");
    assert!(
        in_view(cx, "field-inline-choice-0-19"),
        "the current list has focus but is scrolled out of view: {at:?}"
    );
}

#[gpui::test]
fn review3_a_long_list_choice_is_usable_by_keyboard_in_a_small_window(app: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = open_list_choice(app, locale);
        let options: Vec<_> = repeated_buttons(&tree(cx))
            .into_iter()
            .filter(|name| name.starts_with("Parts"))
            .collect();
        assert!(options.is_empty(), "same accessible name: {options:?}");
        keys(cx, "up");
        assert!(in_view(cx, "field-inline-choice-0-18"));
        keys(cx, "home");
        assert!(in_view(cx, "field-inline-choice-0-0"));
        keys(cx, "enter");
        assert_eq!(body(&studio, cx)[20]["items"], "list_00");
        assert_eq!(undo_depth(&studio, cx), 1);
    }
}

#[gpui::test]
fn review3_shrinking_the_window_closes_the_condition_editor_without_losing_keys(
    app: &mut TestAppContext,
) {
    let mut raw: Value = serde_json::from_slice(&typed_if()).unwrap();
    raw["variables"]
        .as_array_mut()
        .unwrap()
        .push(list("parts", "Parts"));
    let raw = serde_json::to_vec(&raw).unwrap();
    let (studio, cx) = mount(app, &raw, Locale::En, SIZES[0], View::Steps);
    // The guide that repairs a step opens one field at a time.
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    let before = bytes(&studio, cx);
    tab_to_canvas(&studio, cx, "node-check");
    keys(cx, "enter");
    tab_to(&studio, cx, "condition", |s, _| {
        Some(s.condition_focus.clone())
    });
    keys(cx, "enter tab enter");
    assert!(studio.read_with(cx, |s, _| s.typed_condition_editor.is_some()));
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    assert_eq!(bytes(&studio, cx), before, "a staged value is not an edit");
    assert!(
        focus_is_painted(cx),
        "focus is on a control that is no longer on screen"
    );
    keys(cx, "alt-1");
    studio.read_with(cx, |s, _| {
        assert!(s.document.editable().unwrap().view == View::Flowchart);
    });
}

#[gpui::test]
fn review3_cancelled_loop_edits_change_nothing_and_return_focus(app: &mut TestAppContext) {
    for (locale, extent) in [(Locale::En, SIZES[0]), (Locale::Vi, SIZES[2])] {
        let (studio, cx) = mount(app, &nested(), locale, extent, View::Steps);
        // The guide that repairs a step opens one field at a time.
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        let before = bytes(&studio, cx);
        tab_to_canvas(&studio, cx, "node-inner");
        keys(cx, "enter");
        for row in [0, 1] {
            let focus = move |s: &Studio, _: &App| Some(s.loop_focus[row].clone());
            tab_to(&studio, cx, "loop property", focus);
            keys(cx, "enter");
            assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
            keys(cx, "escape");
            assert!(studio.read_with(cx, |s, _| s.no_open_form()));
            assert!(
                cx.update(|w, c| studio.read(c).loop_focus[row].is_focused(w)),
                "Escape returns to the property that opened the form"
            );
        }
        assert_eq!(bytes(&studio, cx), before);
        assert_eq!(undo_depth(&studio, cx), 0);
    }
}

/// The form that a chosen loop shows, with its list and its name together.
fn loop_form_of(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Option<String>, String) {
    studio.read_with(cx, |s, c| {
        assert!(s.shows_step_form(), "the loop shows its form");
        let Phase::Loop(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("the form of a loop")
        };
        let mut answers = form.answers(c);
        let name = answers.pop().unwrap();
        (answers.pop(), name)
    })
}

/// Two lists, and a loop over the first one.
fn two_lists(item: &str) -> Vec<u8> {
    wire(
        json!([
            list("parts", "Parts"),
            list("more", "More"),
            text("part", item),
            text("one", "One")
        ]),
        json!([
            split("make", "parts", "a,b"),
            split("make_more", "more", "c,d"),
            each(
                "loop",
                "parts",
                "part",
                json!([trim("clean", "part", "one")])
            )
        ]),
    )
}

/// Choose the other list and type another name, by key.
fn change_both(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    draw(cx);
    let list = cx.debug_bounds("loop-list-1").expect("the other list");
    cx.simulate_click(list.center(), Default::default());
    draw(cx);
    tab_to(studio, cx, "the name", |s, c| {
        let Phase::Loop(form) = &s.picker.as_ref()?.phase else {
            return None;
        };
        form.controls(c).pop()
    });
    keys(cx, "ctrl-a");
    cx.simulate_input(name);
    draw(cx);
    let typed = loop_form_of(studio, cx);
    assert_eq!((typed.0.as_deref(), &*typed.1), (Some("more"), name));
}

#[gpui::test]
fn review3_escape_on_the_form_of_a_loop_changes_nothing(app: &mut TestAppContext) {
    for (locale, extent) in [(Locale::En, SIZES[0]), (Locale::Vi, SIZES[2])] {
        let (studio, cx) = mount(app, &two_lists("Part"), locale, extent, View::Steps);
        let before = bytes(&studio, cx);
        tab_to_canvas(&studio, cx, "node-loop");
        keys(cx, "enter");
        if !studio.read_with(cx, |s, _| s.shows_step_form()) {
            keys(cx, "ctrl-alt-b");
        }
        let opened = loop_form_of(&studio, cx);
        assert_eq!(opened, (Some("parts".into()), "Part".into()));
        change_both(&studio, cx, "Customer");
        keys(cx, "escape");
        assert_eq!(bytes(&studio, cx), before);
        assert_eq!(undo_depth(&studio, cx), 0);
        assert_eq!(selected(&studio, cx), "loop");
        // The first Escape takes back what was typed and stays at the field.
        // The next one goes back to the steps.
        let inside = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
            studio.update_in(cx, |s, w, c| s.step_form_has_keys(w, c))
        };
        assert!(inside(&studio, cx));
        assert_eq!(loop_form_of(&studio, cx), opened);
        keys(cx, "escape");
        assert!(!inside(&studio, cx), "the keyboard is with the steps again");
        assert!(focus_is_painted(cx));
        assert_eq!(bytes(&studio, cx), before);
        if !studio.read_with(cx, |s, _| s.shows_step_form()) {
            keys(cx, "ctrl-alt-b");
        }
        assert_eq!(loop_form_of(&studio, cx), opened);
    }
}

#[gpui::test]
fn review3_one_apply_on_a_loop_is_one_undo_or_no_change(app: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = mount(app, &two_lists("Part"), locale, SIZES[0], View::Steps);
        let saved = (body(&studio, cx), names(&studio, cx));
        select(&studio, cx, "loop");
        // The name of a list that is there already cannot be.
        change_both(&studio, cx, "More");
        keys(cx, "enter");
        assert_eq!(undo_depth(&studio, cx), 0, "neither of the two");
        assert_eq!((body(&studio, cx), names(&studio, cx)), saved);
        studio.read_with(cx, |s, _| {
            assert!(s.picker.as_ref().unwrap().error.is_some(), "it says why");
        });
        // The form still fits the workflow, so a better name is enough.
        keys(cx, "ctrl-a");
        cx.simulate_input("Customer");
        keys(cx, "enter");
        assert_eq!(undo_depth(&studio, cx), 1, "one Apply");
        assert_eq!(body(&studio, cx)[2]["items"], "more");
        assert!(names(&studio, cx).contains(&"Customer".to_owned()));
        keys(cx, "ctrl-z");
        assert_eq!((body(&studio, cx), names(&studio, cx)), saved, "one Undo");
    }
}

#[gpui::test]
fn review3_another_list_leaves_an_imported_name_as_it_is(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, &two_lists("Part "), Locale::En, SIZES[0], View::Steps);
    select(&studio, cx, "loop");
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    draw(cx);
    let list = cx.debug_bounds("loop-list-1").expect("the other list");
    cx.simulate_click(list.center(), Default::default());
    draw(cx);
    // It is kept when somebody goes on, as every plain form.
    assert!(studio.update_in(cx, |s, w, c| s.leave_inline(w, c)));
    assert_eq!(body(&studio, cx)[2]["items"], "more");
    assert!(names(&studio, cx).contains(&"Part ".to_owned()));
}

#[gpui::test]
fn catalog_destinations_exclude_items_in_outer_and_inner_bodies(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, &nested(), Locale::En, SIZES[0], View::Steps);
    for (step, depth) in [("trim_file", 1), ("trim_line", 2)] {
        let mut offered = 0;
        for entry in crate::catalog::ENTRIES.iter().filter(|entry| {
            entry.can_insert()
                && entry
                    .fields()
                    .any(|field| field.role == lensweft_catalog::Role::Output)
        }) {
            studio.update_in(cx, |s, w, c| {
                let draft = s.document.editable_mut().unwrap();
                draft.selected = Some(Id::new(step).unwrap());
                let target = draft.target_after_selection();
                assert_eq!(target.slot.scope.len(), depth);
                s.stage_entry(entry, target, w, c);
                if let Some(Phase::Bindings(form)) = s.picker.as_ref().map(|p| &p.phase) {
                    for destination in form.test_destinations() {
                        offered += 1;
                        assert!(
                            !matches!(destination.as_str(), "file" | "line"),
                            "{}@{} offered {destination:?}",
                            entry.id,
                            entry.version
                        );
                    }
                }
                s.cancel_picker(w, c);
            });
        }
        assert!(offered > 0);
    }
}
