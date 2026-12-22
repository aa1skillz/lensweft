use super::*;

fn fixture(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
    view: View,
    full: bool,
) {
    let mut wire = dv21_trim_fixture(studio, cx);
    let mut body = Vec::new();
    for id in ["first", "second", "third"] {
        let mut step = wire["body"][0].clone();
        step["id"] = json!(id);
        step["inputs"]["text"]["value"]["value"] = json!(id);
        body.push(step);
    }
    wire["body"] = json!(body);
    let open = |value: &Value| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(value).unwrap()).unwrap()
        else {
            panic!("synthetic workflow")
        };
        workflow
    };
    if full {
        wire["layout"]["groups"] = json!([{"id":"padding","name":"p","members":[]}]);
        let compact: Value = serde_json::from_slice(&open(&wire).to_bytes().unwrap()).unwrap();
        let size = serde_json::to_vec(&compact).unwrap().len();
        wire["layout"]["groups"][0]["name"] =
            json!("p".repeat(lensweft_editor::workflow::MAX_WORKFLOW_BYTES - size - 1));
    }
    let mut draft = Draft::new(open(&wire));
    draft.select_view(view);
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(Document::Editable(Box::new(draft)), "Shared", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    cx.run_until_parked();
}

fn select(cx: &mut VisualTestContext, key: &'static str, control: bool, shift: bool) {
    let hit = cx.debug_bounds(key).unwrap_or_else(|| panic!("{key}"));
    cx.simulate_click(
        hit.center(),
        gpui::Modifiers {
            control,
            shift,
            ..Default::default()
        },
    );
    cx.run_until_parked();
}

fn count(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        d.additional_steps.len() + usize::from(d.selected.is_some())
    })
}

fn properties(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, c| {
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
    });
    cx.run_until_parked();
    dv21_click(cx, "shared-field-0");
    assert!(cx.debug_bounds("shared-preview-1").is_some());
}

#[gpui::test]
fn r4_shared_mouse_and_keyboard_selection(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for view in [View::Steps, View::Flowchart] {
        fixture(&studio, cx, Locale::En, view, false);
        let before = snapshot(&studio, cx);
        let [first, second, third] = if view == View::Steps {
            [
                "steps-title-first",
                "steps-title-second",
                "steps-title-third",
            ]
        } else {
            [
                "flowchart-title-first",
                "flowchart-title-second",
                "flowchart-title-third",
            ]
        };
        select(cx, first, false, false);
        select(cx, third, true, false);
        assert_eq!(count(&studio, cx), 2);
        select(cx, third, true, false);
        assert_eq!(count(&studio, cx), 1);
        select(cx, third, false, true);
        assert_eq!(count(&studio, cx), 3);
        cx.simulate_keystrokes("escape");
        assert_eq!(count(&studio, cx), 1);
        select(cx, second, false, true);
        select(cx, first, false, false);
        assert_eq!(count(&studio, cx), 1);
        if view == View::Steps {
            studio.update_in(cx, |s, w, c| {
                w.focus(&s.canvas_controls.borrow()["node-first"].focus, c)
            });
            cx.simulate_keystrokes("shift-down shift-down");
            assert_eq!(count(&studio, cx), 3);
            cx.simulate_keystrokes("shift-up ctrl-space");
            assert_eq!(count(&studio, cx), 1);
        }
        let after = snapshot(&studio, cx);
        assert_eq!((before.0, before.1), (after.0, after.1));
    }
}

#[gpui::test]
fn r4_shared_mixed_preview_apply_reopen_and_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for locale in [Locale::En, Locale::Vi] {
        fixture(&studio, cx, locale, View::Steps, false);
        select(cx, "steps-title-first", false, false);
        select(cx, "steps-title-third", false, true);
        let before = snapshot(&studio, cx);
        cx.simulate_resize(size(px(640.), px(430.)));
        properties(&studio, cx);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                dv21_form(s).batch_label(locale, false).unwrap(),
                if locale == Locale::En {
                    "Apply to 3 steps"
                } else {
                    "Áp dụng cho 3 bước"
                }
            )
        });
        cx.simulate_keystrokes("ctrl-enter");
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("new");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("ctrl-enter");
        cx.run_until_parked();
        let after = snapshot(&studio, cx);
        assert_eq!(after.1, before.1 + 1);
        let OpenedWorkflow::Editable(reopened) = decode(&after.0).unwrap() else {
            panic!()
        };
        for node in reopened.editor().document().body() {
            let Node::Action {
                action: Action::Catalog(a),
                ..
            } = node
            else {
                panic!()
            };
            assert_eq!(a.bindings().inputs["text"], Input::Text("new".into()));
        }
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let undone = snapshot(&studio, cx);
        assert_eq!(undone.1, before.1);
        let body = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap()["body"].clone();
        assert_eq!(body(&undone.0), body(&before.0));
        cx.simulate_resize(size(px(1320.), px(820.)));
    }
}

#[gpui::test]
fn r4_shared_refusal_retains_input_and_stale_revision(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    fixture(&studio, cx, Locale::En, View::Steps, true);
    select(cx, "steps-title-first", false, false);
    select(cx, "steps-title-third", true, false);
    properties(&studio, cx);
    let before = snapshot(&studio, cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("larger than available space");
    cx.simulate_keystrokes("ctrl-enter");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, c| {
        assert!(
            s.picker
                .as_ref()
                .unwrap()
                .error
                .unwrap()
                .contains("size limit")
        );
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(c).value(),
            "larger than available space"
        );
    });
    studio.update_in(cx, |s, _, _| {
        let d = s.document.editable_mut().unwrap();
        let target = d.binding_target().unwrap();
        d.set_binding(
            &target,
            Binding::Field {
                action: "text.trim".into(),
                version: 1,
                change: Change::Input {
                    key: "text".into(),
                    value: Some(Input::Text("a".into())),
                },
            },
        )
        .unwrap();
    });
    let stale = snapshot(&studio, cx);
    cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(snapshot(&studio, cx), stale);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        )
    });
}

#[gpui::test]
fn r4_shared_variable_is_one_directed_input(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    fixture(&studio, cx, Locale::Vi, View::Steps, false);
    select(cx, "steps-title-first", false, false);
    select(cx, "steps-title-second", true, false);
    properties(&studio, cx);
    cx.simulate_keystrokes("tab space tab space");
    cx.run_until_parked();
    let id = studio.read_with(cx, |s, _| {
        dv21_form(s).rows[0].selected().unwrap().0.clone()
    });
    dv21_click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.editor().undo_depth(), 1);
        for (i, node) in d.document().body().iter().enumerate() {
            let Node::Action {
                action: Action::Catalog(a),
                ..
            } = node
            else {
                panic!()
            };
            assert_eq!(
                a.bindings().inputs["text"],
                if i == 2 {
                    Input::Text("third".into())
                } else {
                    Input::Variable(id.clone())
                }
            );
            assert_eq!(a.bindings().outputs["text"].as_str(), "trimmed");
        }
    });
}

#[gpui::test]
fn r4_shared_exact_action_and_prune_selection(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    fixture(&studio, cx, Locale::En, View::Steps, false);
    select(cx, "steps-title-first", false, false);
    select(cx, "steps-title-third", false, true);
    studio.update_in(cx, |s, _, c| {
        let d = s.document.editable_mut().unwrap();
        d.delete_action(&d.action_target().unwrap()).unwrap();
        assert!(!d.step_selected(&Id::new("first").unwrap()));
        c.notify();
    });
    assert_eq!(count(&studio, cx), 2);
    let mut wire = dv21_trim_fixture(&studio, cx);
    let mut other = wire["body"][0].clone();
    other["id"] = json!("replace");
    other["action"] = json!("text.replace");
    other["inputs"]["from"] = json!({"kind":"literal","value":{"type":"Text","value":"x"}});
    other["inputs"]["to"] = json!({"kind":"literal","value":{"type":"Text","value":"y"}});
    wire["body"].as_array_mut().unwrap().push(other);
    mount_wire(&studio, cx, &wire);
    assert_eq!(count(&studio, cx), 0);
    select(cx, "steps-title-trim", false, false);
    select(cx, "steps-title-replace", true, false);
    assert!(cx.debug_bounds("shared-none").is_some());
    assert!(cx.debug_bounds("shared-field-0").is_none());
}

fn mount_wire(studio: &Entity<Studio>, cx: &mut VisualTestContext, wire: &Value) {
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(wire).unwrap()).unwrap()
    else {
        panic!()
    };
    let mut d = Draft::new(workflow);
    d.select_view(View::Steps);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(d)), "Shared", w, c);
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
        w.activate_window();
        c.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn r4_shared_remove_only_proven_conflict(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut wire = dv21_trim_fixture(&studio, cx);
    wire["variables"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"other","name":"Other","scope":"output","type":"Text"}));
    let mut second = wire["body"][0].clone();
    second["id"] = json!("second");
    let mut third = second.clone();
    third["id"] = json!("third");
    third["inputs"]["text"] = json!({"kind":"variable","id":"trimmed"});
    third["outputs"]["text"] = json!("other");
    wire["body"].as_array_mut().unwrap().extend([second, third]);
    mount_wire(&studio, cx, &wire);
    select(cx, "steps-title-trim", false, false);
    select(cx, "steps-title-third", false, true);
    let before = snapshot(&studio, cx);
    dv21_click(cx, "shared-field-1");
    dv21_click(cx, "shared-resolve");
    dv21_click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        assert!(
            s.picker
                .as_ref()
                .unwrap()
                .error
                .unwrap()
                .contains("own destination")
        )
    });
    dv21_click(cx, "shared-resolve");
    assert_eq!(count(&studio, cx), 2);
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        assert!(
            !s.document
                .editable()
                .unwrap()
                .step_selected(&Id::new("third").unwrap())
        )
    });
}
