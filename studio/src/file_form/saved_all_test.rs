use super::*;
use crate::studio::bind_keys;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value, json};

fn lit(ty: &str, value: impl Into<Value>) -> Value {
    json!({"kind":"literal","value":{"type":ty,"value":value.into()}})
}

fn from(id: &str) -> Value {
    json!({"kind":"variable","id":id})
}

struct Case {
    action: &'static str,
    version: u32,
    inputs: Value,
    outputs: Value,
    /// Row to retype, its new text, and the binding it must become.
    typed: Option<(usize, &'static str, &'static str, Value)>,
    /// Output row, its key and the other writable declaration.
    output: Option<(usize, &'static str, &'static str)>,
}

const OPAQUE: &str = "  Nội dung\t {x} \n ";

fn cases() -> Vec<Case> {
    let case = |action, version, inputs, outputs, typed, output| Case {
        action,
        version,
        inputs,
        outputs,
        typed,
        output,
    };
    vec![
        case(
            "date.add",
            1,
            json!({"value":lit("Date","2024-02-28"),"amount":lit("Integer",3),"unit":lit("Text","day")}),
            json!({"date":"date_a"}),
            Some((1, "-4", "amount", lit("Integer", -4))),
            Some((3, "date", "date_b")),
        ),
        case(
            "date.format",
            1,
            json!({"value":lit("Date","2024-02-28"),"format":lit("Text"," YYYY "),"locale":lit("Text","")}),
            json!({"text":"text_a"}),
            Some((0, "2025-01-31", "value", lit("Date", "2025-01-31"))),
            Some((3, "text", "text_b")),
        ),
        case(
            "date.parse",
            1,
            json!({"text":from("text_in"),"format":lit("Text"," YYYY ")}),
            json!({"date":"date_a"}),
            Some((1, "DD/MM", "format", lit("Text", "DD/MM"))),
            Some((3, "date", "date_b")),
        ),
        case(
            "text.format",
            1,
            json!({"template":lit("Text",OPAQUE),"values":from("record_in")}),
            json!({"text":"text_a"}),
            Some((0, "{total}", "template", lit("Text", "{total}"))),
            Some((2, "text", "text_b")),
        ),
        case(
            "text.regex",
            1,
            json!({"text":from("text_in"),"pattern":lit("Text","[open ")}),
            json!({"matches":"list_a"}),
            Some((1, "[0-9]+", "pattern", lit("Text", "[0-9]+"))),
            Some((2, "matches", "list_b")),
        ),
        case(
            "var.set",
            1,
            json!({"value":lit("Text",OPAQUE)}),
            json!({"value":"text_a"}),
            Some((0, "plain", "value", lit("Text", "plain"))),
            Some((1, "value", "text_b")),
        ),
        case(
            "data.map_columns",
            1,
            json!({"table":from("table_in"),"mapping":from("record_in")}),
            json!({"table":"table_a"}),
            None,
            Some((2, "table", "table_b")),
        ),
        case(
            "data.parse_json",
            1,
            json!({"text":lit("Text"," {\"a\": 1.0 ")}),
            json!({"value":"json_a"}),
            Some((0, "[1.00]", "text", lit("Text", "[1.00]"))),
            Some((1, "value", "json_b")),
        ),
        case(
            "data.extract_json",
            1,
            json!({"value":lit("JSON",json!({"n":[1,"é",null]})),"path":lit("Text"," $.n ")}),
            json!({"value":"json_a"}),
            Some((1, "$.m", "path", lit("Text", "$.m"))),
            Some((2, "value", "json_b")),
        ),
        case(
            "file.write_text",
            1,
            json!({"path":lit("FilePath","  opaque/A\n "),"text":lit("Text",OPAQUE),
                "collision":lit("Text","fail_if_exists"),"encoding":lit("Text","utf-8")}),
            json!({"file":"file_a"}),
            Some((1, "", "text", lit("Text", ""))),
            Some((4, "file", "file_b")),
        ),
        case(
            "file.info",
            1,
            json!({"path":lit("FilePath"," opaque/A ")}),
            json!({"info":"record_a"}),
            Some((0, "other/B", "path", lit("FilePath", "other/B"))),
            Some((1, "info", "record_b")),
        ),
        case(
            "queue.raise_business",
            1,
            json!({"code":lit("Text"," E-7 "),"message":from("text_in")}),
            json!({}),
            Some((0, "E-8", "code", lit("Text", "E-8"))),
            None,
        ),
        case(
            "system.environment",
            1,
            json!({"name":lit("Text"," SYNTHETIC ")}),
            json!({"value":"text_a"}),
            Some((0, "OTHER", "name", lit("Text", "OTHER"))),
            Some((1, "value", "text_b")),
        ),
        case(
            "system.notify",
            1,
            json!({"title":lit("Text"," Title "),"message":lit("Text",OPAQUE)}),
            json!({}),
            Some((1, "Shorter", "message", lit("Text", "Shorter"))),
            None,
        ),
        case(
            "clipboard.read",
            1,
            json!({}),
            json!({"text":"text_a"}),
            None,
            Some((0, "text", "text_b")),
        ),
        case(
            "clipboard.write",
            1,
            json!({"text":lit("Text",OPAQUE)}),
            json!({}),
            Some((0, "copy", "text", lit("Text", "copy"))),
            None,
        ),
        case(
            "system.wait",
            2,
            json!({"duration":lit("Duration",1500)}),
            json!({}),
            Some((0, "2000", "duration", lit("Duration", 2000))),
            None,
        ),
    ]
}

fn workflow(action: &str, version: u32, inputs: &Value, outputs: &Value) -> Value {
    let mut variables = vec![
        json!({"id":"text_in","name":"Source","type":"Text","scope":"input"}),
        json!({"id":"record_in","name":"Fields","type":"Record","scope":"input"}),
        json!({"id":"table_in","name":"Rows","type":"DataTable","scope":"input"}),
        json!({"id":"path_in","name":"Path","type":"FilePath","scope":"input"}),
    ];
    for (kind, ty) in [
        ("text", "Text"),
        ("date", "Date"),
        ("list", "List"),
        ("table", "DataTable"),
        ("json", "JSON"),
        ("file", "FilePath"),
        ("record", "Record"),
    ] {
        for (side, scope) in [("a", "local"), ("b", "output")] {
            variables.push(json!({"id":format!("{kind}_{side}"),
                "name":format!("{ty} {side}"),"type":ty,"scope":scope}));
        }
    }
    json!({
        "schema_version":1,"workflow_id":"saved_all","name":"Synthetic","revision":4,
        "resources":[],"subflows":[],"layout":{"positions":{}},"variables":variables,
        "body":[{"id":"step","kind":"action","action":action,"version":version,
            "inputs":inputs,"outputs":outputs}]
    })
}

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
            w.simulate_next_frame(app);
        });
    }
}

fn mount(studio: &Entity<Studio>, cx: &mut VisualTestContext, wire: &Value, locale: Locale) {
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(wire).unwrap())
        .unwrap_or_else(|error| panic!("{}: {error:?}", wire["body"][0]["action"]))
    else {
        panic!("editable step: {}", wire["body"][0]);
    };
    let mut draft = Draft::new(flow);
    draft.selected = Some(Id::new("step").unwrap());
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(Document::Editable(Box::new(draft)), "Synthetic", w, c);
        w.activate_window();
        w.focus(&s.search_trigger, c);
        c.notify();
    });
    frame(cx);
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        frame(cx);
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        frame(cx);
    }
}

fn snapshot(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Value, usize) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            serde_json::from_slice(&draft.workflow_bytes()).unwrap(),
            draft.editor().undo_depth(),
        )
    })
}

fn form(studio: &Studio) -> &BindingForm {
    let Some(Picker {
        phase: Phase::Bindings(form),
        ..
    }) = &studio.picker
    else {
        panic!("Edit All did not open");
    };
    form
}

/// Open from the keyboard, the way the Properties control is reached.
fn open(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, c| s.focus_all_fields(w, c));
    frame(cx);
    cx.simulate_keystrokes("enter");
    frame(cx);
}

fn focus(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    pick: impl Fn(&BindingForm, &App) -> FocusHandle,
) {
    studio.update_in(cx, |s, w, c| {
        let form = form(s);
        w.focus(&pick(form, c), c);
        form.reveal_focus(w, c);
        c.notify();
    });
    frame(cx);
}

fn commit(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    let button = cx.debug_bounds("commit-insert").expect("Apply");
    cx.simulate_click(button.center(), Default::default());
    frame(cx);
    studio.read_with(cx, |s, _| {
        assert!(
            s.no_open_form(),
            "{name}: Apply refused: {:?}",
            s.picker.as_ref().and_then(|picker| picker.error)
        );
    });
}

fn journey(app: &mut TestAppContext, locale: Locale, viewport: gpui::Size<Pixels>) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(viewport);
    let all = cases();
    assert_eq!(
        all.iter()
            .map(|case| (case.action, case.version))
            .collect::<std::collections::BTreeSet<_>>(),
        ACTIONS.into_iter().collect()
    );
    for case in all {
        let name = case.action;
        let wire = workflow(name, case.version, &case.inputs, &case.outputs);
        mount(&studio, cx, &wire, locale);
        let before = snapshot(&studio, cx);
        assert!(
            studio.read_with(cx, |s, _| {
                s.properties_menu_bounds.get().is_some()
                    && editable(s.document.editable().unwrap()).is_some()
            }),
            "{name}: Properties must offer Edit All"
        );

        // Untouched: nothing is marked, and Apply is not an edit.
        open(&studio, cx);
        studio.read_with(cx, |s, c| {
            let form = form(s);
            assert!(form.saved_all(), "{name}");
            assert_eq!(form.rows.len(), form.entry.fields().count(), "{name}");
            assert!(
                (0..form.rows.len()).all(|row| form.reset_focus(row, c).is_none()),
                "{name}"
            );
        });
        commit(&studio, cx, name);
        assert_eq!(snapshot(&studio, cx), before, "{name}: unchanged Apply");

        // Every staged change lands in one edit; the other fields stay exact.
        open(&studio, cx);
        let mut expected = before.0.clone();
        if let Some((row, text, key, value)) = &case.typed {
            focus(&studio, cx, |form, c| {
                form.rows[*row].literal().unwrap().focus_handle(c)
            });
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.simulate_input(text);
            expected["body"][0]["inputs"][*key] = value.clone();
        }
        if let Some((row, key, id)) = case.output {
            focus(&studio, cx, |form, _| form.rows[row].focus.clone());
            for _ in 0..4 {
                let chosen = studio.read_with(cx, |s, _| {
                    form(s).rows[row]
                        .selected()
                        .is_some_and(|(choice, _)| choice.as_str() == id)
                });
                if chosen {
                    break;
                }
                // These choices stage on release.
                cx.simulate_keystrokes("enter");
                cx.simulate_event(gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                });
                frame(cx);
            }
            expected["body"][0]["outputs"][key] = json!(id);
        }
        assert_eq!(snapshot(&studio, cx), before, "{name}: staged only");
        commit(&studio, cx, name);
        let (edited, depth) = snapshot(&studio, cx);
        assert_eq!(depth, before.1 + 1, "{name}: one Undo");
        expected["revision"] = edited["revision"].clone();
        assert_eq!(edited["body"], expected["body"], "{name}");
        assert_eq!(edited, expected, "{name}");

        // The saved bytes reopen, and the reopened step is editable again.
        mount(&studio, cx, &edited, locale);
        assert!(studio.read_with(cx, |s, _| {
            editable(s.document.editable().unwrap()).is_some()
        }));

        // One Undo restores the whole step.
        if let Some((row, text, ..)) = &case.typed {
            mount(&studio, cx, &wire, locale);
            open(&studio, cx);
            focus(&studio, cx, |form, c| {
                form.rows[*row].literal().unwrap().focus_handle(c)
            });
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.simulate_input(text);
            commit(&studio, cx, name);
            cx.simulate_keystrokes("ctrl-z");
            frame(cx);
            let (undone, _) = snapshot(&studio, cx);
            let mut expected = before.0.clone();
            expected["revision"] = undone["revision"].clone();
            assert_eq!(undone, expected, "{name}: Undo");
        }
    }
}

#[gpui::test]
fn every_listed_action_edits_its_saved_step_as_one_undo_en_wide(app: &mut TestAppContext) {
    journey(app, Locale::En, size(px(1320.), px(820.)));
}

#[gpui::test]
fn every_listed_action_edits_its_saved_step_as_one_undo_vi_compact(app: &mut TestAppContext) {
    journey(app, Locale::Vi, size(px(420.), px(620.)));
}

/// The same bytes opened again are another document, even with equal IDs and
/// revision: a form left over from the first never writes into the second.
#[gpui::test]
fn a_form_never_applies_to_an_equal_document_opened_later(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    for case in cases() {
        let Some((row, text, ..)) = &case.typed else {
            continue;
        };
        let wire = workflow(case.action, case.version, &case.inputs, &case.outputs);
        mount(&studio, cx, &wire, Locale::En);
        open(&studio, cx);
        focus(&studio, cx, |form, c| {
            form.rows[*row].literal().unwrap().focus_handle(c)
        });
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input(text);
        studio.update_in(cx, |s, w, c| {
            let OpenedWorkflow::Editable(flow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                unreachable!()
            };
            let mut other = Draft::new(flow);
            other.selected = Some(Id::new("step").unwrap());
            let before = other.workflow_bytes();
            let Some(Picker {
                phase: Phase::Bindings(form),
                target,
                ..
            }) = &s.picker
            else {
                panic!("open form");
            };
            assert_eq!(
                form.apply(&mut other, target, &Rc::new(()), Locale::En, w, c),
                Err(Locale::En.label(Msg::FormStale)),
                "{}",
                case.action
            );
            assert_eq!(other.workflow_bytes(), before);
            s.close_picker(w, c);
        });
    }
}

/// Cancel, a refused Apply and a stale form leave the saved step alone.
#[gpui::test]
fn cancel_refusal_and_stale_form_never_change_the_saved_step(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    let wire = workflow(
        "date.add",
        1,
        &json!({"value":lit("Date","9999-12-30"),"amount":lit("Integer",1),"unit":lit("Text","day")}),
        &json!({"date":"date_a"}),
    );
    mount(&studio, cx, &wire, Locale::En);
    let before = snapshot(&studio, cx);
    let retype = |cx: &mut VisualTestContext, text: &str| {
        focus(&studio, cx, |form, c| {
            form.rows[1].literal().unwrap().focus_handle(c)
        });
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input(text);
        frame(cx);
    };

    open(&studio, cx);
    retype(cx, "5");
    let apply = cx.debug_bounds("commit-insert").unwrap();
    cx.simulate_click(apply.center(), Default::default());
    frame(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::En.label(typed_editors::DATE_ADD_RANGE))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    cx.update(|w, c| {
        let input = form(studio.read(c)).rows[1].literal().unwrap();
        assert!(input.focus_handle(c).is_focused(w));
    });

    let cancel = cx.debug_bounds("cancel-insert").unwrap();
    cx.simulate_click(cancel.center(), Default::default());
    frame(cx);
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    assert_eq!(snapshot(&studio, cx), before);
    cx.update(|w, c| assert!(studio.read(c).properties_menu.is_focused(w)));

    // An edit behind the open form makes it stale.
    open(&studio, cx);
    retype(cx, "0");
    studio.update_in(cx, |s, w, c| {
        let draft = s.document.editable_mut().unwrap();
        let target = draft.binding_target().unwrap();
        draft
            .set_binding(
                &target,
                Binding::Field {
                    action: "date.add".into(),
                    version: 1,
                    change: Change::Output {
                        key: "date".into(),
                        value: Some(Id::new("date_b").unwrap()),
                    },
                },
            )
            .unwrap();
        let changed = draft.workflow_bytes();
        let session = Rc::clone(&s.document_session);
        let Some(Picker {
            phase: Phase::Bindings(form),
            target,
            ..
        }) = &s.picker
        else {
            panic!("open form");
        };
        let draft = s.document.editable_mut().unwrap();
        assert_eq!(
            form.apply(draft, target, &session, Locale::En, w, c),
            Err(Locale::En.label(Msg::FormStale))
        );
        assert_eq!(draft.workflow_bytes(), changed);
    });
}

/// A step this form cannot hold in full is never offered, and an Action the
/// Editor admits only for insertion stays that way.
#[gpui::test]
fn only_a_step_the_form_can_hold_in_full_offers_edit_all(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    let path = || lit("FilePath", "opaque/A");
    for (action, inputs, outputs, offered) in [
        (
            "data.parse_json",
            json!({"text":from("text_in")}),
            json!({"value":"json_a"}),
            true,
        ),
        (
            "file.copy",
            json!({"source":path(),"destination":lit("FilePath","opaque/B"),"collision":lit("Text","fail")}),
            json!({"file":"file_a"}),
            false,
        ),
        (
            "file.checksum",
            json!({"path":path()}),
            json!({"sha256":"text_a"}),
            true,
        ),
        (
            "file.exists",
            json!({"path":from("path_in")}),
            json!({"exists":"flag"}),
            true,
        ),
        (
            "file.read_text",
            json!({"path":path()}),
            json!({"text":"text_a"}),
            true,
        ),
        (
            "csv.read",
            json!({"path":path()}),
            json!({"table":"table_a"}),
            // It has a form of its own.
            false,
        ),
    ] {
        let mut wire = workflow(action, 1, &inputs, &outputs);
        wire["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"flag","name":"Flag","type":"Boolean","scope":"local"}));
        mount(&studio, cx, &wire, Locale::En);
        assert_eq!(
            crate::studio::step_menu::test_presses::offers_all_fields(cx),
            offered,
            "{action} {inputs}"
        );
        if offered {
            let before = snapshot(&studio, cx);
            open(&studio, cx);
            if action == "data.parse_json" {
                focus(&studio, cx, |form, _| form.rows[0].focus.clone());
                cx.simulate_keystrokes("space");
                studio.read_with(cx, |s, _| {
                    let parse = form(s);
                    let source = parse
                        .rows
                        .iter()
                        .find(|row| row.field.key == "text")
                        .expect("saved Parse JSON source row");
                    assert_eq!(source.selected().unwrap().0.as_str(), "text_in");
                    assert_eq!(source.choices.len(), 1);
                    assert!(
                        source
                            .choices
                            .iter()
                            .all(|(id, label)| { label.contains(id.as_str()) })
                    );
                });
            }
            commit(&studio, cx, action);
            assert_eq!(snapshot(&studio, cx), before, "{action}");
        }
    }
}

#[gpui::test]
fn saved_parse_json_reference_edit_all_rebinds_both_rows_once(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.simulate_accessibility_activation();
    let mut wire = workflow(
        "data.parse_json",
        1,
        &json!({"text":from("text_in")}),
        &json!({"value":"json_a"}),
    );
    let variables = wire["variables"].as_array_mut().unwrap();
    variables.push(json!({"id":"text_alt","name":"Same","type":"Text","scope":"input"}));
    variables.push(json!({"id":"json_c","name":"Same · json_a","type":"JSON","scope":"local"}));
    for variable in variables {
        if matches!(
            variable["id"].as_str(),
            Some("text_in" | "text_b" | "record_in")
        ) {
            variable["name"] = json!("Same");
        }
        if matches!(variable["id"].as_str(), Some("json_a" | "json_b")) {
            variable["name"] = json!("Same");
        }
    }
    mount(&studio, cx, &wire, Locale::En);
    let before = snapshot(&studio, cx);
    open(&studio, cx);
    let fields = cx.debug_bounds("r4-config-fields-aperture").unwrap();
    for selector in ["r4-config-field-row-0", "r4-config-field-row-1"] {
        let row = cx.debug_bounds(selector).unwrap();
        assert!(row.top() >= fields.top() && row.bottom() <= fields.bottom());
    }
    let tree: Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let nodes = tree["nodes"].as_object().unwrap();
    for id in ["text_in", "json_a"] {
        assert!(nodes.values().any(|node| {
            let aria = &node["aria"];
            aria["role"] == "Button"
                && aria["label"]
                    .as_str()
                    .is_some_and(|label| label.contains(id))
        }));
    }
    studio.read_with(cx, |s, _| {
        let [source, output] = form(s).rows.as_slice() else {
            panic!("saved Parse JSON has source and destination rows");
        };
        assert_eq!(source.field.key, "text");
        assert_eq!(output.field.key, "value");
        assert!(source.literal().is_none());
        assert_eq!(source.selected().unwrap().0.as_str(), "text_in");
        assert!(
            source
                .choices
                .iter()
                .any(|(id, _)| id.as_str() == "text_alt")
        );
        assert!(
            !source
                .choices
                .iter()
                .any(|(id, _)| matches!(id.as_str(), "text_b" | "record_in"))
        );
        assert!(
            source
                .choices
                .iter()
                .all(|(id, label)| label.contains(id.as_str()))
        );
        assert_eq!(output.selected().unwrap().0.as_str(), "json_a");
        assert_eq!(output.choices.len(), 3);
        assert_eq!(
            output
                .choices
                .iter()
                .map(|(_, label)| label.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            3,
            "a destination name may imitate a disambiguated label"
        );
    });
    focus(&studio, cx, |form, _| form.rows[0].focus.clone());
    for id in ["text_alt", "text_in", "text_alt"] {
        cx.simulate_keystrokes("space");
        studio.read_with(cx, |s, _| {
            assert_eq!(form(s).rows[0].selected().unwrap().0.as_str(), id);
        });
    }
    cx.simulate_keystrokes("tab space");
    assert_eq!(snapshot(&studio, cx), before);
    commit(&studio, cx, "data.parse_json");
    let changed = snapshot(&studio, cx);
    assert_eq!(changed.1, before.1 + 1);
    assert_eq!(changed.0["body"][0]["inputs"]["text"], from("text_alt"));
    assert_eq!(changed.0["body"][0]["outputs"]["value"], "json_b");
    cx.simulate_keystrokes("ctrl-z");
    let undone = snapshot(&studio, cx);
    assert_eq!(undone.1, before.1);
    assert_eq!(undone.0["body"][0], before.0["body"][0]);

    open(&studio, cx);
    focus(&studio, cx, |form, _| form.rows[0].focus.clone());
    cx.simulate_keystrokes("space");
    studio.read_with(cx, |s, _| {
        assert_eq!(form(s).rows[0].selected().unwrap().0.as_str(), "text_alt");
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), undone);
}

/// A step without a field control of its own shows every field in the shared
/// Properties; each one opens Edit All on itself and gets the focus back.
#[gpui::test]
fn a_listed_field_opens_edit_all_on_itself(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    let mut listed = Vec::new();
    for (locale, viewport) in [
        (Locale::En, size(px(1320.), px(820.))),
        (Locale::Vi, size(px(420.), px(620.))),
    ] {
        cx.simulate_resize(viewport);
        for case in cases() {
            let name = case.action;
            let wire = workflow(name, case.version, &case.inputs, &case.outputs);
            mount(&studio, cx, &wire, locale);
            if cx.debug_bounds("saved-step-properties").is_none() {
                continue;
            }
            listed.push(name);
            let before = snapshot(&studio, cx);
            let fields = studio.read_with(cx, |s, _| {
                editable(s.document.editable().unwrap())
                    .unwrap()
                    .fields()
                    .count()
            });
            for i in 0..fields {
                studio.update_in(cx, |s, w, c| {
                    w.focus(&s.file_focus[i].clone(), c);
                    s.reveal_binding(w, c);
                });
                frame(cx);
                cx.simulate_keystrokes("enter");
                frame(cx);
                cx.update(|w, c| {
                    let form = form(studio.read(c));
                    assert!(form.saved_all(), "{name} {i}");
                    let field = form.entry.fields().nth(i).unwrap();
                    let row = form
                        .rows
                        .iter()
                        .find(|row| std::ptr::eq(row.field, field))
                        .unwrap();
                    assert!(
                        row.literal()
                            .is_some_and(|input| input.focus_handle(c).is_focused(w))
                            || row.variable_focus().unwrap_or(&row.focus).is_focused(w),
                        "{name} {i}"
                    );
                });
                cx.simulate_keystrokes("escape");
                frame(cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert!(s.no_open_form(), "{name} {i}");
                    assert!(s.at_field(i, w, c), "{name} {i}");
                });
            }
            assert_eq!(snapshot(&studio, cx), before, "{name}");
        }
    }
    for name in [NOTIFY_ID, BUSINESS_ID, ENVIRONMENT_ID] {
        assert_eq!(listed.iter().filter(|item| **item == name).count(), 2);
    }
}

/// A step the Editor does not let anyone edit still says what it is bound to:
/// every field, no control, no literal and no name behind a file path.
#[gpui::test]
fn a_step_without_an_editor_shows_its_fields_read_only(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    for locale in [Locale::En, Locale::Vi] {
        // Copy has a saved single-field editor. Zip has the same four roles
        // but is insertion-only, so its saved step uses the passive field list.
        let wire = workflow(
            "file.zip",
            1,
            &json!({
                "files":lit("List",json!([{"type":"FilePath","value":"opaque/A"}])),
                "destination":lit("FilePath","opaque/B"),"collision":lit("Text","fail")
            }),
            &json!({"file":"file_a"}),
        );
        mount(&studio, cx, &wire, locale);
        let before = snapshot(&studio, cx);
        assert!(!crate::studio::step_menu::test_presses::offers_all_fields(
            cx
        ));
        for heading in [
            "r4-property-field-heading-0",
            "r4-property-field-heading-1",
            "r4-property-field-heading-2",
            "r4-property-field-heading-3",
        ] {
            assert!(cx.debug_bounds(heading).is_some(), "{heading}");
        }
        let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        assert!(tree.contains("FilePath a · file_a"));
        assert!(
            !tree.contains("opaque/A") && !tree.contains("opaque/B") && !tree.contains("{Path}")
        );
        assert_eq!(snapshot(&studio, cx), before);
    }
}

fn read_text_path_fixture(path: Option<Value>) -> Value {
    let mut wire = workflow(
        "file.read_text",
        1,
        &json!({"path":path.as_ref().unwrap_or(&from("path_in"))}),
        &json!({"text":"text_b"}),
    );
    let variables = wire["variables"].as_array_mut().unwrap();
    variables.extend([
        json!({"id":"later","name":"Later","type":"Text","scope":"local"}),
        json!({"id":"path_local","name":"Undeclared path","type":"FilePath","scope":"local"}),
    ]);
    for variable in variables {
        if matches!(
            variable["id"].as_str(),
            Some("text_a" | "text_b" | "path_in")
        ) {
            variable["name"] = json!("Report");
        }
    }
    let trim = |id: &str, output: &str| {
        json!({"id":id,"kind":"action","action":"text.trim","version":1,
            "inputs":{"text":lit("Text"," report.txt ")},"outputs":{"text":output}})
    };
    let body = wire["body"].as_array_mut().unwrap();
    if path.is_some() {
        body.insert(0, trim("second", "text_b"));
        body.insert(0, trim("first", "text_a"));
    } else {
        *body = vec![trim("first", "text_a"), trim("step", "text_b")];
    }
    body.push(trim("too_late", "later"));
    wire
}

fn open_read_text_add(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
    cx.simulate_keystrokes("a");
    frame(cx);
    cx.simulate_input("file.read_text");
    frame(cx);
    assert!(cx.debug_bounds("picker-file.read_text").is_some());
    cx.simulate_keystrokes("enter");
    frame(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(form(s).entry.id, "file.read_text");
        assert!(!form(s).editing());
    });
}

fn read_text_row<'a>(form: &'a BindingForm, key: &str) -> &'a Row {
    form.rows.iter().find(|row| row.field.key == key).unwrap()
}

fn read_text_selected(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    key: &str,
) -> Option<String> {
    studio.read_with(cx, |s, _| {
        read_text_row(form(s), key)
            .selected()
            .map(|(id, _)| id.as_str().to_owned())
    })
}

fn choose_read_text(studio: &Entity<Studio>, cx: &mut VisualTestContext, key: &str) {
    focus(studio, cx, |form, _| read_text_row(form, key).focus.clone());
    cx.simulate_keystrokes("enter");
    frame(cx);
}

fn read_text_window(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(640.), px(480.)));
    cx.simulate_accessibility_activation();
    (studio, cx)
}

#[gpui::test]
fn read_text_path_add_offers_earlier_text_with_stable_ids(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    mount(&studio, cx, &read_text_path_fixture(None), Locale::En);
    open_read_text_add(&studio, cx);
    studio.read_with(cx, |s, _| {
        let choices = &read_text_row(form(s), "path").choices;
        assert_eq!(
            choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["path_in", "text_a", "text_b"],
        );
        assert!(
            choices
                .iter()
                .all(|(id, caption)| caption.contains(id.as_str()))
        );
    });
}

#[gpui::test]
fn read_text_path_edit_all_preserves_computed_source_and_properties(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    mount(
        &studio,
        cx,
        &read_text_path_fixture(Some(from("text_a"))),
        Locale::Vi,
    );
    let tree: Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let origin = Locale::Vi.format(Pattern::StepPosition { row: 1 });
    assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
        let aria = &node["aria"];
        aria["role"] == "Button"
            && aria["label"]
                .as_str()
                .is_some_and(|label| label.contains("Report · text_a") && label.contains(&origin))
    }));
    let property = cx.debug_bounds("file-edit-0").expect("saved Path control");
    cx.simulate_click(property.center(), Default::default());
    frame(cx);
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    cx.simulate_keystrokes("escape");
    frame(cx);
    open(&studio, cx);
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    let before = snapshot(&studio, cx);
    commit(&studio, cx, "Read Text no-op");
    assert_eq!(snapshot(&studio, cx), before);
}

#[gpui::test]
fn read_text_path_cannot_be_its_own_destination(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    mount(&studio, cx, &read_text_path_fixture(None), Locale::En);
    let before = snapshot(&studio, cx);
    open_read_text_add(&studio, cx);
    focus(&studio, cx, |form, c| {
        read_text_row(form, "path")
            .literal()
            .unwrap()
            .focus_handle(c)
    });
    cx.simulate_input("  opaque/draft.txt  ");
    frame(cx);
    choose_read_text(&studio, cx, "text");
    assert_eq!(
        read_text_selected(&studio, cx, "text").as_deref(),
        Some("text_a")
    );
    choose_read_text(&studio, cx, "path");
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("path_in")
    );
    choose_read_text(&studio, cx, "path");
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_b")
    );
    choose_read_text(&studio, cx, "text");
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_b")
    );
    assert_eq!(
        read_text_selected(&studio, cx, "text").as_deref(),
        Some("later")
    );
    choose_read_text(&studio, cx, "path");
    studio.read_with(cx, |s, c| {
        let path = read_text_row(form(s), "path");
        assert_eq!(
            path.literal().unwrap().read(c).value(),
            "  opaque/draft.txt  "
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    for _ in 0..3 {
        choose_read_text(&studio, cx, "path");
    }
    commit(&studio, cx, "Add Read Text");
    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    assert_eq!(inserted["body"][2]["inputs"]["path"], from("text_b"));
    assert_eq!(inserted["body"][2]["outputs"]["text"], "later");
    assert!(!cx.did_prompt_for_paths());
}

#[gpui::test]
fn read_text_path_edit_all_can_swap_staged_source_and_destination(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    mount(
        &studio,
        cx,
        &read_text_path_fixture(Some(from("text_a"))),
        Locale::En,
    );
    let before = snapshot(&studio, cx);
    open(&studio, cx);
    choose_read_text(&studio, cx, "path");
    assert_eq!(read_text_selected(&studio, cx, "path"), None);
    choose_read_text(&studio, cx, "path");
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("path_in")
    );
    choose_read_text(&studio, cx, "path");
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    choose_read_text(&studio, cx, "text");
    assert_eq!(
        read_text_selected(&studio, cx, "text").as_deref(),
        Some("later")
    );
    choose_read_text(&studio, cx, "path");
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_b")
    );
    choose_read_text(&studio, cx, "text");
    assert_eq!(
        read_text_selected(&studio, cx, "text").as_deref(),
        Some("text_a")
    );
    assert_eq!(snapshot(&studio, cx), before);
    commit(&studio, cx, "Edit Read Text");
    let (changed, depth) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    assert_eq!(changed["body"][2]["inputs"]["path"], from("text_b"));
    assert_eq!(changed["body"][2]["outputs"]["text"], "text_a");

    cx.simulate_keystrokes("ctrl-z");
    frame(cx);
    let (undone, depth) = snapshot(&studio, cx);
    assert_eq!(depth, before.1);
    assert_eq!(undone["body"], before.0["body"]);
    mount(&studio, cx, &changed, Locale::En);
    open(&studio, cx);
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_b")
    );
    assert_eq!(
        read_text_selected(&studio, cx, "text").as_deref(),
        Some("text_a")
    );
}

fn read_text_path_paste_journey(app: &mut TestAppContext, saved: bool) {
    let (studio, cx) = read_text_window(app);
    let original = saved.then(|| lit("FilePath", "old.txt"));
    let locale = if saved { Locale::Vi } else { Locale::En };
    mount(&studio, cx, &read_text_path_fixture(original), locale);
    let before = snapshot(&studio, cx);
    if saved {
        open(&studio, cx);
    } else {
        open_read_text_add(&studio, cx);
        choose_read_text(&studio, cx, "text");
    }
    focus(&studio, cx, |form, c| {
        read_text_row(form, "path")
            .literal()
            .unwrap()
            .focus_handle(c)
    });
    let pasted = "a\tb.txt";
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(pasted.to_owned()));
    cx.simulate_keystrokes("ctrl-a ctrl-v shift-enter home");
    frame(cx);
    studio.read_with(cx, |s, c| {
        let path = read_text_row(form(s), "path").literal().unwrap().read(c);
        assert_eq!(path.value(), pasted);
        assert_eq!(path.insertion_range(), 0..0);
    });
    cx.simulate_keystrokes("end");
    frame(cx);
    studio.read_with(cx, |s, c| {
        let path = read_text_row(form(s), "path").literal().unwrap().read(c);
        assert_eq!(path.insertion_range(), pasted.len()..pasted.len());
    });
    let path_focus = studio.read_with(cx, |s, c| {
        read_text_row(form(s), "path")
            .literal()
            .unwrap()
            .focus_handle(c)
    });
    cx.simulate_keystrokes("tab");
    frame(cx);
    cx.update(|w, _| assert!(!path_focus.is_focused(w)));
    cx.simulate_keystrokes("shift-tab");
    frame(cx);
    cx.update(|w, _| assert!(path_focus.is_focused(w)));

    assert_eq!(snapshot(&studio, cx), before);
    commit(&studio, cx, "Read Text pasted path");
    let (changed, depth) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    let step = changed["body"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["action"] == "file.read_text")
        .unwrap();
    assert_eq!(step["inputs"]["path"], lit("FilePath", pasted));
    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());

    mount(&studio, cx, &changed, locale);
    studio.update_in(cx, |s, _, c| {
        s.document.editable_mut().unwrap().selected =
            Some(Id::new(step["id"].as_str().unwrap()).unwrap());
        c.notify();
    });
    frame(cx);
    open(&studio, cx);
    studio.read_with(cx, |s, c| {
        let path = read_text_row(form(s), "path").literal().unwrap().read(c);
        assert_eq!(path.value(), pasted);
    });
}

#[gpui::test]
fn read_text_path_paste_add_round_trips_tabs(app: &mut TestAppContext) {
    read_text_path_paste_journey(app, false);
}

#[gpui::test]
fn read_text_path_paste_edit_all_round_trips_tabs(app: &mut TestAppContext) {
    read_text_path_paste_journey(app, true);
}

#[gpui::test]
fn read_text_edit_all_compact_shows_result_and_reveals_it_at_tiny_size(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    let compact = size(px(640.), px(480.));
    let assert_visible = |cx: &mut VisualTestContext, selector| {
        let aperture = cx.debug_bounds("r4-config-fields-aperture").unwrap();
        let field = cx.debug_bounds(selector).unwrap();
        assert!(
            field.top() >= aperture.top()
                && field.bottom() <= aperture.bottom()
                && field.left() >= aperture.left()
                && field.right() <= aperture.right(),
            "{selector} is clipped: field={field:?}, aperture={aperture:?}"
        );
    };
    for locale in [Locale::En, Locale::Vi] {
        for path in [from("text_a"), lit("FilePath", "report.txt")] {
            cx.simulate_resize(compact);
            let mut wire = read_text_path_fixture(Some(path));
            wire["body"][2]["inputs"]["encoding"] = lit("Text", "utf-8");
            mount(&studio, cx, &wire, locale);
            let before = snapshot(&studio, cx);
            open(&studio, cx);

            for selector in ["r4-config-field-row-0", "r4-config-field-row-1"] {
                assert_visible(cx, selector);
            }
            // The result begins there, and the wheel or Tab brings the rest.
            let result = cx.debug_bounds("r4-config-field-row-2").unwrap();
            let fields = cx.debug_bounds("r4-config-fields-aperture").unwrap();
            assert!(result.top() + px(32.) <= fields.bottom());
            // The names of the groups come only where they push no field out.
            for heading in [
                "configuration-role-heading-0",
                "configuration-role-heading-2",
            ] {
                if cx.debug_bounds(heading).is_some() {
                    assert_visible(cx, heading);
                }
            }
            // This step runs here, so nothing is said about that.
            assert!(cx.debug_bounds("r4-config-support-notice").is_none());

            cx.simulate_resize(size(px(352.), px(320.)));
            focus(&studio, cx, |form, _| {
                read_text_row(form, "path").focus.clone()
            });
            cx.simulate_keystrokes("alt-pagedown");
            frame(cx);
            assert_visible(cx, "r4-field-heading-2");
            assert_visible(cx, "read-text-destination-choice");
            cx.update(|w, app| {
                let form = form(studio.read(app));
                assert!(read_text_row(form, "text").focus.is_focused(w));
            });
            let fields = cx.debug_bounds("r4-config-fields-aperture").unwrap();
            let result = cx.debug_bounds("read-text-destination-choice").unwrap();
            let ring_outset = px(4.);
            assert!(
                result.top() - ring_outset >= fields.top()
                    && result.bottom() + ring_outset <= fields.bottom()
                    && result.left() - ring_outset >= fields.left()
                    && result.right() + ring_outset <= fields.right(),
                "Result focus ring is clipped: control={result:?}, aperture={fields:?}"
            );
            let dialog = cx.debug_bounds("insert-picker").unwrap();
            for button in ["cancel-insert", "commit-insert"] {
                let bounds = cx.debug_bounds(button).unwrap();
                assert!(fields.bottom() <= bounds.top() && dialog.contains(&bounds.center()));
            }
            cx.simulate_keystrokes("alt-pageup");
            frame(cx);
            assert_visible(cx, "read-text-path-choice");
            cx.update(|w, app| {
                let form = form(studio.read(app));
                assert!(BindingForm::row_has_focus(
                    read_text_row(form, "path"),
                    w,
                    app
                ));
            });
            cx.simulate_keystrokes("escape");
            frame(cx);
            cx.update(|w, app| {
                assert!(studio.read(app).picker.is_none());
                assert!(w.focused(app).is_some_and(|focus| focus.is_rendered(w)));
            });
            assert_eq!(snapshot(&studio, cx), before);
        }
    }
}

fn file_path_parity_fixture(action: &str, path: Option<Value>) -> Value {
    let mut wire = read_text_path_fixture(path.clone());
    wire["name"] = json!("Monthly report");
    wire["variables"].as_array_mut().unwrap().extend([
        json!({"id":"exists_a","name":"Report found","type":"Boolean","scope":"output"}),
        json!({"id":"exists_b","name":"Report present","type":"Boolean","scope":"local"}),
    ]);
    for variable in wire["variables"].as_array_mut().unwrap() {
        match variable["id"].as_str() {
            Some("path_in") => variable["name"] = json!("Input file"),
            Some("text_a") => variable["name"] = json!("Report path"),
            Some("text_b") => {
                variable["name"] = json!("Published path");
                variable["scope"] = json!("output");
            }
            _ => {}
        }
    }
    if path.is_some() {
        let step = &mut wire["body"][2];
        step["action"] = json!(action);
        step["outputs"] = if action == "file.info" {
            json!({"info":"record_a"})
        } else {
            json!({"exists":"exists_a"})
        };
    }
    wire
}

fn open_file_path_add(studio: &Entity<Studio>, cx: &mut VisualTestContext, action: &str) {
    studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
    cx.simulate_keystrokes("a");
    frame(cx);
    cx.simulate_input(action);
    frame(cx);
    let selector = match action {
        "file.exists" => "picker-file.exists",
        "file.info" => "picker-file.info",
        _ => unreachable!(),
    };
    assert!(cx.debug_bounds(selector).is_some());
    cx.simulate_keystrokes("enter");
    frame(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(form(s).entry.id, action);
        assert!(!form(s).editing());
    });
}

fn assert_file_path_choices(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.read_with(cx, |s, _| {
        let paths = &read_text_row(form(s), "path").choices;
        assert_eq!(
            paths.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            ["path_in", "text_a", "text_b"]
        );
    });
}

#[gpui::test]
fn file_path_parity_exists_offers_prior_local_at_add(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    mount(
        &studio,
        cx,
        &file_path_parity_fixture("file.exists", None),
        Locale::En,
    );
    open_file_path_add(&studio, cx, "file.exists");
    assert_file_path_choices(&studio, cx);
    for _ in 0..2 {
        choose_read_text(&studio, cx, "path");
    }
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    choose_read_text(&studio, cx, "exists");
    assert_eq!(
        read_text_selected(&studio, cx, "exists").as_deref(),
        Some("exists_a")
    );
    commit(&studio, cx, "File Exists prior local");
    let (wire, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(wire["body"][2]["inputs"]["path"], from("text_a"));
}

#[gpui::test]
fn file_path_parity_info_offers_prior_local_at_add(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    mount(
        &studio,
        cx,
        &file_path_parity_fixture("file.info", None),
        Locale::En,
    );
    open_file_path_add(&studio, cx, "file.info");
    assert_file_path_choices(&studio, cx);
    for _ in 0..2 {
        choose_read_text(&studio, cx, "path");
    }
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    click_file_path_control(cx, "file-info-insert-destination");
    commit(&studio, cx, "File Info prior local");
    let (wire, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(wire["body"][2]["inputs"]["path"], from("text_a"));
}

#[gpui::test]
fn file_path_parity_info_applies_offered_prior_output(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    mount(
        &studio,
        cx,
        &file_path_parity_fixture("file.info", None),
        Locale::En,
    );
    open_file_path_add(&studio, cx, "file.info");
    for _ in 0..3 {
        choose_read_text(&studio, cx, "path");
        if read_text_selected(&studio, cx, "path").as_deref() == Some("text_b") {
            break;
        }
    }
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_b")
    );
    click_file_path_control(cx, "file-info-insert-destination");
    assert_eq!(
        read_text_selected(&studio, cx, "info").as_deref(),
        Some("record_a")
    );
    commit(&studio, cx, "File Info prior output");
    let (wire, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(wire["body"][2]["inputs"]["path"], from("text_b"));
}

fn click_file_path_control(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    frame(cx);
}

fn assert_file_path_undo(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    before: &(Value, usize),
) {
    cx.simulate_keystrokes("ctrl-z");
    frame(cx);
    let (mut undone, depth) = snapshot(studio, cx);
    undone["revision"] = before.0["revision"].clone();
    assert_eq!((undone, depth), before.clone());
}

#[gpui::test]
fn file_path_parity_saved_info_opens_properties_and_all(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    let wire = file_path_parity_fixture("file.info", Some(from("text_a")));
    mount(&studio, cx, &wire, Locale::Vi);
    let before = snapshot(&studio, cx);
    assert!(cx.debug_bounds("file-info-path-source").is_some());
    click_file_path_control(cx, "edit-file-info-path");
    assert!(cx.debug_bounds("file-info-path-variable").is_some());
    cx.simulate_keystrokes("down escape");
    frame(cx);
    assert_eq!(snapshot(&studio, cx), before);
    cx.update(|w, c| assert!(studio.read(c).message_focus.is_focused(w)));

    click_file_path_control(cx, "edit-file-info-path");
    cx.simulate_keystrokes("down");
    frame(cx);
    click_file_path_control(cx, "apply-message");
    let (rebound, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(rebound["body"][2]["inputs"]["path"], from("text_b"));
    assert_eq!(
        rebound["body"][2]["outputs"],
        before.0["body"][2]["outputs"]
    );
    assert_file_path_undo(&studio, cx, &before);

    mount(&studio, cx, &rebound, Locale::Vi);
    open(&studio, cx);
    assert_file_path_choices(&studio, cx);
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_b")
    );
    let before = snapshot(&studio, cx);
    commit(&studio, cx, "File Info Edit All no-op");
    assert_eq!(snapshot(&studio, cx), before);
    open(&studio, cx);
    for _ in 0..3 {
        choose_read_text(&studio, cx, "path");
    }
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    commit(&studio, cx, "File Info Edit All");
    let (edited, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(edited["body"][2]["inputs"]["path"], from("text_a"));
    assert_file_path_undo(&studio, cx, &before);
}

#[gpui::test]
fn file_path_parity_saved_exists_opens_path_and_all(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    let wire = file_path_parity_fixture("file.exists", Some(from("text_a")));
    mount(&studio, cx, &wire, Locale::En);
    let before = snapshot(&studio, cx);
    click_file_path_control(cx, "file-edit-0");
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    choose_read_text(&studio, cx, "path");
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert_eq!(snapshot(&studio, cx), before);

    click_file_path_control(cx, "file-edit-0");
    choose_read_text(&studio, cx, "path");
    commit(&studio, cx, "File Exists Edit Path");
    let (rebound, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(rebound["body"][2]["inputs"]["path"], from("text_b"));
    assert_eq!(
        rebound["body"][2]["outputs"],
        before.0["body"][2]["outputs"]
    );
    assert_file_path_undo(&studio, cx, &before);

    mount(&studio, cx, &rebound, Locale::En);
    open(&studio, cx);
    assert_file_path_choices(&studio, cx);
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_b")
    );
    let before = snapshot(&studio, cx);
    commit(&studio, cx, "File Exists Edit All no-op");
    assert_eq!(snapshot(&studio, cx), before);
    open(&studio, cx);
    for _ in 0..3 {
        choose_read_text(&studio, cx, "path");
    }
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    commit(&studio, cx, "File Exists Edit All");
    let (edited, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(edited["body"][2]["inputs"]["path"], from("text_a"));
    assert_file_path_undo(&studio, cx, &before);
}

#[gpui::test]
fn file_path_parity_shared_edit_offers_only_sources_available_to_all(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    let mut wire = file_path_parity_fixture("file.exists", Some(from("text_b")));
    wire["body"].as_array_mut().unwrap().insert(
        1,
        json!({"id":"early","kind":"action","action":"file.exists","version":1,
            "inputs":{"path":from("path_in")},"outputs":{"exists":"exists_b"}}),
    );
    mount(&studio, cx, &wire, Locale::En);
    studio.update(cx, |s, c| {
        s.document
            .editable_mut()
            .unwrap()
            .additional_steps
            .insert(Id::new("early").unwrap());
        c.notify();
    });
    frame(cx);
    let before = snapshot(&studio, cx);
    click_file_path_control(cx, "shared-field-0");
    studio.read_with(cx, |s, _| {
        let form = form(s);
        assert!(form.batch.is_some());
        let path = read_text_row(form, "path");
        assert_eq!(
            path.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["path_in", "text_a"]
        );
    });
    assert_eq!(read_text_selected(&studio, cx, "path"), None);
    for _ in 0..2 {
        choose_read_text(&studio, cx, "path");
    }
    assert_eq!(
        read_text_selected(&studio, cx, "path").as_deref(),
        Some("text_a")
    );
    cx.simulate_keystrokes("ctrl-enter");
    frame(cx);
    let (edited, depth) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    assert_eq!(edited["body"][1]["inputs"]["path"], from("text_a"));
    assert_eq!(edited["body"][3]["inputs"]["path"], from("text_a"));
    assert_file_path_undo(&studio, cx, &before);
}

#[gpui::test]
fn file_path_parity_loop_item_depends_on_exact_add_position(app: &mut TestAppContext) {
    let (studio, cx) = read_text_window(app);
    for action in ["file.exists", "file.info"] {
        let mut wire = file_path_parity_fixture(action, None);
        wire["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"item_path","name":"Current file","type":"Text","scope":"local"}));
        let body = wire["body"].as_array_mut().unwrap();
        let anchor = body.remove(1);
        body.insert(
            1,
            json!({"id":"split","kind":"action","action":"text.split","version":1,
            "inputs":{"text":lit("Text","one.txt,two.txt"),"delimiter":lit("Text",",")},
            "outputs":{"parts":"list_a"}}),
        );
        body.insert(
            2,
            json!({"id":"each","kind":"for_each","items":"list_a","item":"item_path",
            "body":[anchor]}),
        );
        mount(&studio, cx, &wire, Locale::En);
        open_file_path_add(&studio, cx, action);
        studio.read_with(cx, |s, _| {
            let choices = &read_text_row(form(s), "path").choices;
            assert_eq!(
                choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["path_in", "text_a", "text_b", "item_path"]
            );
            assert!(choices[3].1.contains("Loop item"));
        });
        for _ in 0..4 {
            choose_read_text(&studio, cx, "path");
        }
        assert_eq!(
            read_text_selected(&studio, cx, "path").as_deref(),
            Some("item_path")
        );
        let key = if action == "file.info" {
            click_file_path_control(cx, "file-info-insert-destination");
            "info"
        } else {
            choose_read_text(&studio, cx, "exists");
            "exists"
        };
        assert!(read_text_selected(&studio, cx, key).is_some());
        let before = snapshot(&studio, cx);
        commit(&studio, cx, action);
        let (inserted, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        assert_eq!(
            inserted["body"][2]["body"][1]["inputs"]["path"],
            from("item_path")
        );
        assert_file_path_undo(&studio, cx, &before);

        // Move the anchor after the loop. The declaration is still in the
        // document, but the item only exists inside the loop body.
        let body = wire["body"].as_array_mut().unwrap();
        body[2]["body"] = json!([]);
        body.insert(3, anchor);
        mount(&studio, cx, &wire, Locale::En);
        open_file_path_add(&studio, cx, action);
        assert_file_path_choices(&studio, cx);
        cx.simulate_keystrokes("escape");
        frame(cx);
    }
}
