use super::*;

const ACTIONS: [&str; 2] = ["text.trim", "text.replace"];
/// Inputs of the workflow, then every earlier text result: the values a step
/// makes for itself are among them.
const COMMON_SOURCES: &[&str] = &["input_text", "other_input", "prior_output", "local_text"];

fn literal(value: &str) -> Value {
    json!({"kind": "literal", "value": {"type": "Text", "value": value}})
}

fn text_step(id: &str, action: &str, destination: &str) -> Value {
    let mut step = json!({
        "kind": "action", "id": id, "action": action, "version": 1,
        "inputs": {"text": literal("  before  ")},
        "outputs": {"text": destination},
    });
    if action == "text.replace" {
        step["inputs"]["from"] = literal("before");
        step["inputs"]["to"] = literal("after");
    }
    step
}

fn parity_wire(action: &str) -> Value {
    json!({
        "schema_version": 1,
        "workflow_id": "text_parity",
        "name": "Text parity",
        "revision": 7,
        "resources": [],
        "subflows": [],
        "layout": {"positions": {}},
        "variables": [
            {"id":"input_text","name":"Shared text","type":"Text","scope":"input"},
            {"id":"other_input","name":"Other input","type":"Text","scope":"input"},
            {"id":"prior_output","name":"Shared text","type":"Text","scope":"output"},
            {"id":"own_output","name":"A destination","type":"Text","scope":"output"},
            {"id":"between_output","name":"Between","type":"Text","scope":"output"},
            {"id":"future_output","name":"Future","type":"Text","scope":"output"},
            {"id":"unwritten_output","name":"Unwritten","type":"Text","scope":"output"},
            {"id":"local_text","name":"Produced Local","type":"Text","scope":"local"},
            {"id":"wrong_output","name":"Length","type":"Integer","scope":"output"},
            {"id":"result","name":"Result","type":"Text","scope":"local"}
        ],
        "body": [
            text_step("producer", "text.trim", "prior_output"),
            text_step("local_producer", "text.trim", "local_text"),
            {"kind":"action","id":"length","action":"text.length","version":1,
             "inputs":{"text":literal("before"),"unit":literal("unicode_scalar")},
             "outputs":{"length":"wrong_output"}},
            text_step("before_first", "text.trim", "own_output"),
            text_step("first", action, "own_output"),
            text_step("between", "text.trim", "between_output"),
            text_step("second", action, "result"),
            text_step("future", "text.trim", "future_output")
        ]
    })
}

fn mount_parity(studio: &Entity<Studio>, cx: &mut VisualTestContext, action: &str) {
    mount_parity_wire(studio, cx, &parity_wire(action));
}

fn mount_parity_wire(studio: &Entity<Studio>, cx: &mut VisualTestContext, wire: &Value) {
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(wire).unwrap()).unwrap()
    else {
        panic!("synthetic text parity fixture")
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(workflow);
        draft.select_view(View::Steps);
        s.replace_document(Document::Editable(Box::new(draft)), "Text parity", w, c);
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("properties-scroll").is_some());
}

fn click_selector(cx: &mut VisualTestContext, key: &'static str, control: bool) {
    let hit = cx.debug_bounds(key).unwrap_or_else(|| panic!("{key}"));
    cx.simulate_click(
        hit.center(),
        gpui::Modifiers {
            control,
            ..Default::default()
        },
    );
    cx.run_until_parked();
}

fn assert_text_sources(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    action: &str,
    expected: &[&str],
) {
    studio.read_with(cx, |s, _| {
        let form = dv21_form(s);
        assert_eq!((form.entry.id, form.entry.version), (action, 1));
        let row = &form.rows[0];
        assert_eq!(
            (&row.field.role, row.field.key),
            (&FieldRole::Input, "text")
        );
        let offered: Vec<_> = row.choices.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(offered, expected, "{action} Text source choices");
    });
}

fn stage_prior_output(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    dv21_click(cx, "ea-text-mode-0");
    // The two workflow Inputs precede the first earlier result.
    let prior = COMMON_SOURCES.iter().position(|id| *id == "prior_output");
    for _ in 0..=prior.unwrap() {
        dv21_click(cx, "ea-text-variable-0");
    }
    assert_prior_selected(studio, cx);
}

fn assert_prior_selected(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.read_with(cx, |s, _| {
        assert_eq!(
            dv21_form(s).rows[0].selected().unwrap().0.as_str(),
            "prior_output"
        );
    });
}

fn assert_applied(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    before: &(Vec<u8>, usize, Option<Id>),
    expected_body: &Value,
) {
    let after = snapshot(studio, cx);
    assert_eq!(after.1, before.1 + 1);
    let OpenedWorkflow::Editable(reopened) = decode(&after.0).unwrap() else {
        panic!("the applied workflow must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), after.0);
    let original: Value = serde_json::from_slice(&before.0).unwrap();
    let mut expected = original.clone();
    let applied: Value = serde_json::from_slice(&after.0).unwrap();
    expected["revision"] = applied["revision"].clone();
    expected["body"] = expected_body.clone();
    assert_eq!(applied, expected);

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let undone = snapshot(studio, cx);
    let mut restored: Value = serde_json::from_slice(&undone.0).unwrap();
    restored["revision"] = original["revision"].clone();
    assert_eq!(undone.1, before.1);
    assert_eq!(restored, original);
}

#[gpui::test]
fn trim_replace_text_sources_match_add_and_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for action in ACTIONS {
        mount_parity(&studio, cx, action);
        click_selector(cx, "steps-title-before_first", false);
        cx.simulate_keystrokes("a");
        cx.simulate_input(action);
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_text_sources(
            &studio,
            cx,
            action,
            &[
                "input_text",
                "other_input",
                "prior_output",
                "own_output",
                "local_text",
            ],
        );
        stage_prior_output(&studio, cx);
        if action == "text.replace" {
            for (index, value) in [(1, "before"), (2, "after")] {
                cx.update(|w, app| {
                    let form = dv21_form(studio.read(app));
                    let focus = form.rows[index].literal().unwrap().focus_handle(app);
                    w.focus(&focus, app);
                    dv21_form(studio.read(app)).reveal_focus(w, app);
                });
                cx.simulate_input(value);
                cx.run_until_parked();
            }
        }
        cx.update(|w, app| {
            let focus = dv21_form(studio.read(app))
                .rows
                .last()
                .unwrap()
                .focus
                .clone();
            w.focus(&focus, app);
            dv21_form(studio.read(app)).reveal_focus(w, app);
        });
        cx.run_until_parked();
        // Choose an existing destination different from the source.
        let destinations = studio.read_with(cx, |s, _| {
            dv21_form(s)
                .rows
                .last()
                .unwrap()
                .choices
                .iter()
                .position(|(id, _)| id.as_str() == "result")
                .unwrap()
                + 1
        });
        let before = snapshot(&studio, cx);
        let keys = "space ".repeat(destinations);
        add_after_live_insert_destination(&studio, cx, action, keys.trim_end(), "result");
        cx.run_until_parked();
        let after: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
        let mut body = parity_wire(action)["body"].clone();
        let mut inserted = text_step(after["body"][4]["id"].as_str().unwrap(), action, "result");
        inserted["inputs"]["text"] = json!({"kind":"variable","id":"prior_output"});
        body.as_array_mut().unwrap().insert(4, inserted);
        assert_applied(&studio, cx, &before, &body);
    }
}

#[gpui::test]
fn trim_replace_text_sources_match_edit_all_and_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for action in ACTIONS {
        mount_parity(&studio, cx, action);
        click_selector(cx, "steps-title-first", false);
        let before = snapshot(&studio, cx);
        assert_eq!(before.2.as_ref().unwrap().as_str(), "first");
        crate::studio::step_menu::test_presses::choose(cx, "step.all-fields");
        assert_text_sources(&studio, cx, action, COMMON_SOURCES);
        dv21_click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        crate::studio::step_menu::test_presses::choose(cx, "step.all-fields");
        stage_prior_output(&studio, cx);
        dv21_click(cx, "commit-insert");
        crate::studio::step_menu::test_presses::choose(cx, "step.all-fields");
        assert_prior_selected(&studio, cx);
        let applied = snapshot(&studio, cx);
        dv21_click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), applied, "unchanged Apply is a no-op");

        let mut body = parity_wire(action)["body"].clone();
        body[4]["inputs"]["text"] = json!({"kind":"variable","id":"prior_output"});
        assert_applied(&studio, cx, &before, &body);
    }
}

#[gpui::test]
fn replace_edit_all_preserves_prior_text_operands_without_workflow_inputs(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut wire = parity_wire("text.replace");
    wire["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|variable| variable["scope"] != "input");
    wire["body"][4]["inputs"]["text"] = json!({"kind":"variable","id":"prior_output"});
    wire["body"][4]["inputs"]["to"] = json!({"kind":"variable","id":"local_text"});
    mount_parity_wire(&studio, cx, &wire);
    click_selector(cx, "steps-title-first", false);
    let before = snapshot(&studio, cx);

    let open = |cx: &mut VisualTestContext| {
        crate::studio::step_menu::test_presses::choose(cx, "step.all-fields");
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "prior_output");
            assert_eq!(form.rows[2].selected().unwrap().0.as_str(), "local_text");
        });
    };
    open(cx);
    dv21_click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before, "unchanged Apply is a no-op");

    open(cx);
    studio.update_in(cx, |s, w, app| {
        let form = dv21_form(s);
        let find = form.rows[1].literal().unwrap().focus_handle(app);
        w.focus(&find, app);
        form.reveal_focus(w, app);
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("different");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), before);
    dv21_click(cx, "commit-insert");
    wire["body"][4]["inputs"]["from"] = literal("different");
    assert_applied(&studio, cx, &before, &wire["body"]);
}

#[gpui::test]
fn trim_replace_edit_all_cycles_sources_against_the_staged_destination(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for action in ACTIONS {
        mount_parity(&studio, cx, action);
        click_selector(cx, "steps-title-first", false);
        let before = snapshot(&studio, cx);
        crate::studio::step_menu::test_presses::choose(cx, "step.all-fields");
        stage_prior_output(&studio, cx);

        let destination = |cx: &mut VisualTestContext, target: &str| {
            let presses = studio.update_in(cx, |s, w, app| {
                let form = dv21_form(s);
                let output = form.rows.last().unwrap();
                let to = output
                    .choices
                    .iter()
                    .position(|(id, _)| id.as_str() == target)
                    .unwrap()
                    + 1;
                let positions = output.choices.len() + 1;
                w.focus(&output.focus, app);
                form.reveal_focus(w, app);
                (to + positions - output.index) % positions
            });
            for _ in 0..presses {
                cx.simulate_keystrokes("space");
                cx.run_until_parked();
            }
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    dv21_form(s)
                        .rows
                        .last()
                        .unwrap()
                        .selected()
                        .unwrap()
                        .0
                        .as_str(),
                    target
                );
            });
        };
        destination(cx, "prior_output");
        assert!(cx.debug_bounds("r4-prior-text-conflict").is_some());
        dv21_click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(s.locale.label(prior_text_picker::CHANGED))
            );
        });

        for source in ["local_text", "input_text", "other_input", "local_text"] {
            dv21_click(cx, "ea-text-variable-0");
            studio.read_with(cx, |s, _| {
                assert_eq!(dv21_form(s).rows[0].selected().unwrap().0.as_str(), source);
            });
        }
        destination(cx, "own_output");
        for _ in 0..3 {
            dv21_click(cx, "ea-text-variable-0");
        }
        assert_prior_selected(&studio, cx);
        assert!(cx.debug_bounds("r4-prior-text-conflict").is_none());
        assert_eq!(snapshot(&studio, cx), before);
        dv21_click(cx, "commit-insert");
        let mut body = parity_wire(action)["body"].clone();
        body[4]["inputs"]["text"] = json!({"kind":"variable","id":"prior_output"});
        assert_applied(&studio, cx, &before, &body);
    }
}

#[gpui::test]
fn trim_replace_text_sources_match_batch_and_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for action in ACTIONS {
        mount_parity(&studio, cx, action);
        // Both between_output and own_output are valid for the primary
        // consumer alone. The other consumer has neither as a valid source.
        click_selector(cx, "steps-title-second", false);
        click_selector(cx, "steps-title-first", true);
        let before = snapshot(&studio, cx);
        assert_eq!(before.2.as_ref().unwrap().as_str(), "second");
        dv21_click(cx, "shared-field-0");
        assert!(cx.debug_bounds("shared-preview-1").is_some());
        assert_text_sources(&studio, cx, action, COMMON_SOURCES);
        dv21_click(cx, "ea-text-mode-0");
        cx.simulate_keystrokes("tab tab");
        dv21_check_focus(&studio, cx, |s, app| {
            let filter = dv21_form(s).destination_filter.as_ref().unwrap();
            assert!(filter.has_earlier_outputs);
            filter.input.focus_handle(app)
        });
        cx.simulate_input("between_output");
        cx.run_until_parked();
        assert!(cx.debug_bounds("binding-source-filter-empty").is_some());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("prior_output");
        cx.run_until_parked();
        dv21_click(cx, "binding-source-match-prior_output");
        assert_prior_selected(&studio, cx);
        assert_eq!(snapshot(&studio, cx), before, "preview is non-mutating");
        dv21_click(cx, "commit-insert");

        let mut body = parity_wire(action)["body"].clone();
        for index in [4, 6] {
            body[index]["inputs"]["text"] = json!({"kind":"variable","id":"prior_output"});
        }
        assert_applied(&studio, cx, &before, &body);
    }
}

fn replace_to_without_workflow_inputs(app: &mut TestAppContext, batch: bool) {
    let (studio, cx) = setup(app);
    let mut wire = parity_wire("text.replace");
    wire["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|variable| variable["scope"] != "input");
    for index in [4, 6] {
        wire["body"][index]["inputs"]["to"] = json!({"kind":"variable","id":"prior_output"});
    }
    mount_parity_wire(&studio, cx, &wire);
    click_selector(cx, "steps-title-first", false);
    if batch {
        click_selector(cx, "steps-title-second", true);
    }
    let before = snapshot(&studio, cx);
    let edit = if batch {
        "shared-field-2"
    } else {
        "file-edit-2"
    };
    dv21_click(cx, edit);
    dv21_click(cx, "commit-insert");
    assert!(
        snapshot(&studio, cx) == before,
        "unchanged Apply must preserve Replace.to, selection and undo depth"
    );
    assert!(cx.debug_bounds("commit-insert").is_none());

    dv21_click(cx, edit);
    assert_prior_selected(&studio, cx);
    dv21_click(cx, "ea-text-mode-0");
    dv21_click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    dv21_click(cx, edit);
    assert_prior_selected(&studio, cx);
    dv21_click(cx, "ea-text-mode-0");
    dv21_click(cx, "commit-insert");
    wire["body"][4]["inputs"]["to"] = literal("");
    if batch {
        wire["body"][6]["inputs"]["to"] = literal("");
    }
    assert_applied(&studio, cx, &before, &wire["body"]);
}

#[gpui::test]
fn single_replace_to_without_workflow_inputs(app: &mut TestAppContext) {
    replace_to_without_workflow_inputs(app, false);
}

#[gpui::test]
fn batch_replace_to_without_workflow_inputs(app: &mut TestAppContext) {
    replace_to_without_workflow_inputs(app, true);
}

#[gpui::test]
fn batch_replace_to_keeps_mixed_references_in_either_order(app: &mut TestAppContext) {
    let (studio, cx) = setup(app);
    let mut fixture = parity_wire("text.replace");
    fixture["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|variable| variable["scope"] != "input");
    fixture["body"][4]["inputs"]["to"] = json!({"kind":"variable","id":"prior_output"});
    fixture["body"][6]["inputs"]["to"] = json!({"kind":"variable","id":"between_output"});

    // If the second consumer writes prior_output, neither incumbent can be
    // applied to both steps. Switching to an explicit Value must still work.
    for common_reference in [true, false] {
        let mut wire = fixture.clone();
        if !common_reference {
            wire["body"][6]["outputs"]["text"] = json!("prior_output");
        }
        for (primary, extra) in [
            ("steps-title-first", "steps-title-second"),
            ("steps-title-second", "steps-title-first"),
        ] {
            mount_parity_wire(&studio, cx, &wire);
            click_selector(cx, primary, false);
            click_selector(cx, extra, true);
            let before = snapshot(&studio, cx);
            for id in ["shared-field-2", "commit-insert"] {
                click_selector(cx, id, false);
            }
            assert!(cx.debug_bounds("shared-preview-0").is_some());
            assert!(cx.debug_bounds("shared-preview-1").is_some());
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.picker.as_ref().unwrap().error,
                    Some("Keep each step's value")
                );
                let [row] = dv21_form(s).rows.as_slice() else {
                    panic!("one directed field");
                };
                assert_eq!(row.field.key, "to");
                assert!(row.selected().is_none());
                let offered: Vec<_> = row.choices.iter().map(|(id, _)| id.as_str()).collect();
                let expected: &[_] = if common_reference {
                    &["prior_output"]
                } else {
                    &[]
                };
                assert_eq!(offered, expected);
            });
            assert_eq!(snapshot(&studio, cx), before);

            if common_reference {
                click_selector(cx, "ea-text-variable-0", false);
                assert_prior_selected(&studio, cx);
                assert_eq!(snapshot(&studio, cx), before);
            }
            click_selector(cx, "ea-text-mode-0", false);
            click_selector(cx, "cancel-insert", false);
            assert_eq!(snapshot(&studio, cx), before);

            click_selector(cx, "shared-field-2", false);
            assert!(cx.debug_bounds("shared-preview-1").is_some());
            click_selector(cx, "ea-text-mode-0", false);
            assert_eq!(snapshot(&studio, cx), before);
            click_selector(cx, "commit-insert", false);
            let mut body = wire["body"].clone();
            for index in [4, 6] {
                body[index]["inputs"]["to"] = literal("");
            }
            assert_applied(&studio, cx, &before, &body);
        }
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn shared_text_picker_direct_tab_reveals_outer_result_at_640x320(app: &mut TestAppContext) {
    let (studio, cx) = setup(app);
    cx.simulate_accessibility_activation();
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
    };
    let bounds = |cx: &mut VisualTestContext, selector| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector}"))
    };
    for action in ACTIONS {
        cx.simulate_resize(size(px(1440.), px(900.)));
        let mut wire = parity_wire(action);
        wire["body"]
            .as_array_mut()
            .unwrap()
            .retain(|node| matches!(node["id"].as_str(), Some("producer" | "first" | "second")));
        for (index, label) in [
            "Customer label",
            "Customer label from international orders",
            "Clean label",
        ]
        .into_iter()
        .enumerate()
        {
            wire["variables"][index]["name"] = json!(label);
        }
        mount_parity_wire(&studio, cx, &wire);
        click_selector(cx, "steps-title-second", false);
        click_selector(cx, "steps-title-first", true);
        let before = snapshot(&studio, cx);
        click_selector(cx, "shared-field-0", false);
        click_selector(cx, "ea-text-mode-0", false);
        cx.simulate_keystrokes("tab tab");
        settle(cx);
        cx.simulate_resize(size(px(640.), px(320.)));
        settle(cx);
        cx.simulate_input("label");
        settle(cx);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("clean");
        settle(cx);

        let aperture = bounds(cx, "r4-config-fields-aperture");
        let apply = bounds(cx, "commit-insert");
        let cancel = bounds(cx, "cancel-insert");
        let search = bounds(cx, "shared-text-search");
        let result_selector = "binding-source-match-prior_output";
        assert!(search.top() >= aperture.top() && search.bottom() <= aperture.bottom());
        assert!(bounds(cx, result_selector).bottom() > aperture.bottom());
        dv21_check_focus(&studio, cx, |s, c| {
            dv21_form(s)
                .destination_filter
                .as_ref()
                .unwrap()
                .input
                .focus_handle(c)
        });

        for key in ["tab", "enter"] {
            cx.simulate_keystrokes(key);
            settle(cx);
            dv21_check_focus(&studio, cx, |s, _| {
                let form = dv21_form(s);
                let index = form.rows[0]
                    .choices
                    .iter()
                    .position(|(id, _)| id.as_str() == "prior_output")
                    .unwrap();
                form.destination_filter.as_ref().unwrap().result_focus[index].clone()
            });
            let result = bounds(cx, result_selector);
            assert!(
                result.top() >= aperture.top() && result.bottom() <= aperture.bottom(),
                "{action} after {key}: result {result:?}, aperture {aperture:?}"
            );
            assert_eq!(bounds(cx, "commit-insert"), apply);
            assert_eq!(bounds(cx, "cancel-insert"), cancel);
        }
        assert_prior_selected(&studio, cx);
        assert_eq!(snapshot(&studio, cx), before);
        click_selector(cx, "cancel-insert", false);
        assert_eq!(snapshot(&studio, cx), before);
    }
}
