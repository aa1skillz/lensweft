//! The passive Inspector receives actual saved/editor-admitted draft data,
//! never execution output. The separate mounted case edits existing literal Text only.
use super::*;
use gpui::TestAppContext;
use lensweft_editor::{Binding, Change, Id, Input};
use portable_json_draft::{Assessment, Root};

const WIRE: &[u8] = br#"{
  "schema_version": 1, "workflow_id": "inspect_json", "name": "JSON inspection",
  "revision": 3, "variables": [
    {"id":"data","name":"JSON output","type":"JSON","scope":"local"}
  ],
  "resources": [], "subflows": [], "layout": {"positions": {}},
  "body": [{
    "id":"parse","kind":"action","action":"data.parse_json","version":1,
    "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"{\"amount\":12345.67}"}}},
    "outputs":{"value":"data"}
  }]
}"#;

fn status(studio: &Studio) -> Assessment {
    let draft = studio.document.editable().expect("saved v1 draft");
    portable_json_draft::assess(
        draft.selected_node().expect("selected Parse JSON"),
        draft.document().variables(),
    )
    .unwrap()
}

#[cfg(debug_assertions)]
#[gpui::test]
fn json_properties_reports_original_grapheme_location_and_opens_editor_there(
    cx: &mut TestAppContext,
) {
    use gpui::VisualTestContext;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(|app| {
        super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let malformed = "{\n  \"tên\": @\n}";
    let draft_from_text = |text: &str| {
        let mut wire: serde_json::Value = serde_json::from_slice(WIRE).unwrap();
        wire["body"][0]["inputs"]["text"]["value"]["value"] = serde_json::json!(text);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("source Text is still authorable")
        };
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("parse").unwrap());
        draft
    };
    for (locale, dark, viewport) in [
        (Locale::Vi, true, size(px(352.), px(320.))),
        (Locale::En, false, size(px(1320.), px(820.))),
    ] {
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(viewport);
        cx.simulate_accessibility_activation();
        let (before, history, pin) = studio.update_in(cx, |s, w, c| {
            let draft = draft_from_text(malformed);
            let snapshot = (draft.workflow_bytes(), draft.editor().history_state());
            s.document = Document::Editable(Box::new(draft));
            s.locale = locale;
            s.apply_theme(dark, c);
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            w.activate_window();
            c.notify();
            (snapshot.0, snapshot.1, DraftPin::current(s).unwrap())
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        draw(cx);
        let position = locale.format(Pattern::JsonError {
            line: 2,
            column: 10,
        });
        assert!(cx.debug_bounds("json-literal-syntax").is_some());
        assert!(
            cx.debug_bounds("json-literal-position").is_some(),
            "precise original JSON position"
        );
        let focus = cx.update(|w, c| {
            let editor_id = format!("{:?}", ElementId::from("edit-json-text"));
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            assert!(
                nodes
                    .values()
                    .any(|n| n["aria"]["role"] == "Label" && n["aria"]["label"] == position)
            );
            assert_eq!(
                nodes
                    .values()
                    .filter(|n| n["element_id"].as_str() == Some(editor_id.as_str()))
                    .count(),
                1
            );
            assert!(
                // The header names the Action as id@version; the value is `: @`.
                !tree.to_string().contains(": @"),
                "no committed source value in passive AX"
            );
            let focus = studio.read(c).message_focus.clone();
            assert!(focus.is_rendered(w));
            w.focus(&focus, c);
            focus
        });
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(cx.debug_bounds("json-literal-position").is_none());
        cx.update(|w, c| {
            let edit = studio.read(c).property.as_ref().unwrap();
            assert!(edit.json.is_some() && edit.input.focus_handle(c).is_focused(w));
            assert_eq!(edit.input.read(c).value(), malformed);
        });
        cx.simulate_input("9");
        draw(cx);
        studio.read_with(cx, |s, c| {
            assert_eq!(
                s.property.as_ref().unwrap().input.read(c).value(),
                "{\n  \"tên\": 9@\n}",
                "first staged input lands at the original error without splitting UTF-8"
            );
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.property.is_none() && focus.is_focused(w) && pin.matches(s));
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().history_state(), history);
        });
        assert!(cx.debug_bounds("json-literal-position").is_some());

        // Strict duplicate keys remain invalid, but a lenient parser's lack
        // of a reliable syntax position must not manufacture one.
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(draft_from_text(r#"{"same":1,"same":2}"#)));
            s.document_session = Rc::new(());
            c.notify();
        });
        draw(cx);
        assert!(cx.debug_bounds("json-literal-syntax").is_some());
        assert!(cx.debug_bounds("json-literal-position").is_none());
        assert_eq!(
            studio.read_with(cx, |s, _| status(s)),
            Assessment::DuplicateObjectKey
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn staged_json_syntax_changes_without_committing_and_cancel_restores_passive_status(
    cx: &mut TestAppContext,
) {
    use gpui::VisualTestContext;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(|app| {
        super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, dark, viewport) in [
        (Locale::Vi, true, size(px(352.), px(320.))),
        (Locale::En, false, size(px(1320.), px(820.))),
    ] {
        let OpenedWorkflow::Editable(workflow) = decode(WIRE).unwrap() else {
            panic!("exact admitted authoring fixture");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(viewport);
        cx.simulate_accessibility_activation();
        let (before, history, pin) = studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("parse").unwrap());
            s.document = Document::Editable(Box::new(draft));
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            c.notify();
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                DraftPin::current(s).unwrap(),
            )
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        let assert_status = |cx: &mut VisualTestContext, text: &str, location: Option<&str>| {
            let heading = locale.label(Msg::Source("Staged JSON syntax", "Cú pháp JSON đang sửa"));
            let label = format!("{heading} · {text}");
            cx.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let entries = tree["nodes"].as_object().unwrap();
                assert!(
                    entries.values().any(|n| n["aria"]["role"] == "Status"
                        && n["aria"]["label"].as_str() == Some(label.as_str())),
                    "current staged JSON advisory was not rendered"
                );
                if let Some(location) = location {
                    assert!(entries.values().any(|n| n["aria"]["role"] == "Label"
                        && n["aria"]["label"].as_str() == Some(location)));
                }
            });
        };
        draw(cx);
        assert!(cx.debug_bounds("json-literal-syntax").is_some());
        assert!(cx.debug_bounds("json-staged-syntax").is_none());
        cx.update(|w, c| {
            let source = studio.read(c).message_focus.clone();
            assert!(source.is_rendered(w));
            w.focus(&source, c);
        });
        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let input = &s.property.as_ref().expect("actual editor").input;
            assert!(input.focus_handle(c).is_focused(w));
        });
        assert!(cx.debug_bounds("json-literal-syntax").is_none());
        assert_status(cx, locale.label(Msg::JsonLiteralObject), None);
        let malformed = r#"{"name": @}"#;
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(malformed);
        // No manual draw here: the entity notification must invalidate the
        // enclosing Studio editor/status through its actual subscription.
        cx.run_until_parked();
        let position = locale.format(Pattern::JsonError {
            line: 1,
            column: 10,
        });
        assert_status(cx, locale.label(Msg::JsonLiteralInvalid), Some(&position));
        assert!(cx.debug_bounds("json-literal-position").is_none());
        assert!(cx.debug_bounds("json-staged-position").is_some());

        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("[]");
        cx.run_until_parked();
        assert_status(cx, locale.label(Msg::JsonLiteralArray), None);
        assert!(cx.debug_bounds("json-staged-position").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            let edit = s.property.as_ref().unwrap();
            assert_eq!(edit.input.read(c).value(), "[]");
            assert!(edit.input.focus_handle(c).is_focused(w) && pin.matches(s));
            assert_eq!(status(s), Assessment::Valid(Root::Object));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().history_state(), history);
        });
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds("json-staged-syntax").is_none());
        assert!(cx.debug_bounds("json-literal-syntax").is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.property.is_none() && s.message_focus.is_focused(w) && pin.matches(s));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().history_state(), history);
        });
    }
}

#[gpui::test]
fn json_properties_assesses_saved_literal_without_changing_save_or_undo(cx: &mut TestAppContext) {
    cx.update(|app| {
        super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inspect.lwflow");
    std::fs::write(&path, WIRE).unwrap();
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.load_fixture(path.clone(), w, c);
        s.document.editable_mut().unwrap().selected = Some(Id::new("parse").unwrap());
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
        w.focus(&s.focus, c);
        c.notify();
    });
    studio.read_with(cx, |s, _| {
        assert_eq!(status(s), Assessment::Valid(Root::Object));
        assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
    });
    #[cfg(debug_assertions)]
    {
        let pane = cx.debug_bounds("properties-scroll").unwrap();
        let message = cx.debug_bounds("json-literal-syntax").unwrap();
        assert!(message.left() >= pane.left() && message.right() <= pane.right());
    }
    assert_eq!(std::fs::read(&path).unwrap(), WIRE);

    // Exercise the real existing typed edit seam; Parse JSON has no action
    // picker/edit modal in this carry. Diagnostic remains non-mutating.
    let refused = r#"{"same":1,"same":2}"#;
    studio.update_in(cx, |s, _, c| {
        let draft = s.document.editable_mut().unwrap();
        let target = draft.binding_target().unwrap();
        assert!(
            draft
                .set_binding(
                    &target,
                    Binding::Field {
                        action: "data.parse_json".into(),
                        version: 1,
                        change: Change::Input {
                            key: "text".into(),
                            value: Some(Input::Text(refused.into()))
                        },
                    }
                )
                .unwrap()
        );
        assert_eq!(status(s), Assessment::DuplicateObjectKey);
        c.notify();
    });
    cx.simulate_keystrokes("ctrl-s");
    {
        let saved = Document::open(path.clone()).unwrap();
        let draft = saved.editable().unwrap();
        let [
            Node::Action {
                action: Action::Catalog(step),
                ..
            },
        ] = draft.document().body()
        else {
            panic!("expected saved Parse JSON")
        };
        assert_eq!(step.bindings().inputs["text"], Input::Text(refused.into()));
    }
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        assert_eq!(status(s), Assessment::Valid(Root::Object));
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft.is_dirty());
    });
    cx.simulate_keystrokes("ctrl-s");
    let bytes = std::fs::read(&path).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.load_fixture(path.clone(), w, c);
        s.document.editable_mut().unwrap().selected = Some(Id::new("parse").unwrap());
        c.notify();
    });
    studio.read_with(cx, |s, _| {
        assert_eq!(status(s), Assessment::Valid(Root::Object));
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(!draft.is_dirty());
    });
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn parse_json_literal_stages_through_real_properties_without_enabling_execution(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("parse_source.lwflow");
    let saved_path = dir.path().join("saved_parse.lwflow");
    let other = dir.path().join("same_ids_distinct_open.lwflow");
    let variable_path = dir.path().join("imported_variable_input.lwflow");
    std::fs::write(&path, WIRE).unwrap();
    let mut variable_wire: serde_json::Value = serde_json::from_slice(WIRE).unwrap();
    variable_wire["variables"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "source", "name": "JSON source", "type": "Text", "scope": "input"
        }));
    variable_wire["body"][0]["inputs"]["text"] = serde_json::json!({
        "kind": "variable", "id": "source"
    });
    let variable_bytes = serde_json::to_vec(&variable_wire).unwrap();
    std::fs::write(&variable_path, &variable_bytes).unwrap();
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        c.notify();
    });
    let select_parse = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_keystrokes("alt-3 home");
        cx.run_until_parked();
        if cx.debug_bounds("properties-scroll").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        assert!(cx.debug_bounds("properties-scroll").is_some());
    };
    let open = |cx: &mut gpui::VisualTestContext, from: &std::path::Path| {
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths(), "public Studio Open command");
        cx.simulate_path_prompt_response(|_| Some(vec![from.to_owned()]));
        cx.run_until_parked();
        select_parse(cx);
    };
    open(cx, &path);
    let snap = |cx: &mut gpui::VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let Node::Action {
                action: Action::Catalog(step),
                ..
            } = draft.selected_node().unwrap()
            else {
                panic!("exact imported Parse JSON")
            };
            assert_eq!(step.bindings().outputs["value"].as_str(), "data");
            (
                step.bindings().inputs["text"].clone(),
                draft.document().revision(),
                draft.editor().undo_depth(),
                status(s),
            )
        })
    };
    let before = snap(cx);
    let enter = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        let bounds = cx
            .debug_bounds("edit-json-text")
            .expect("actual properties edit button");
        cx.simulate_click(bounds.center(), Default::default());
    };
    // Intentionally invalid JSON remains a lossless staged Text value.
    let invalid = " 0007 ";
    enter(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(invalid);
    assert_eq!(snap(cx), before, "typing cannot commit");
    cx.simulate_keystrokes("ctrl-o");
    assert!(
        !cx.has_pending_prompt(),
        "staged Parse JSON must not acquire Open"
    );
    studio.read_with(cx, |s, _| {
        assert!(s.property.is_some());
        assert!(s.open_file_request.is_none() && !s.file_busy);
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snap(cx), before, "Cancel leaves wire and Undo unchanged");

    enter(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(invalid);
    cx.simulate_keystrokes("enter");
    let after = snap(cx);
    assert_eq!(after.0, Input::Text(invalid.into()));
    assert_eq!(
        (after.1, after.2, after.3),
        (before.1 + 1, before.2 + 1, Assessment::Invalid)
    );
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(
        cx.did_prompt_for_new_path(),
        "public Studio Save As command"
    );
    cx.simulate_new_path_selection(|_| Some(saved_path.clone()));
    cx.run_until_parked();
    let disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&saved_path).unwrap()).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), WIRE);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(
            draft.path(),
            Some(saved_path.canonicalize().unwrap().as_path())
        );
    });
    assert_eq!(disk["body"][0]["inputs"]["text"]["value"]["value"], invalid);
    assert_eq!(disk["body"][0]["outputs"]["value"], "data");
    cx.simulate_keystrokes("ctrl-z");
    let undone = snap(cx);
    assert_eq!(
        (undone.0, undone.2, undone.3),
        (before.0.clone(), before.2, before.3)
    );
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();

    // Save the changed Text again, then open that exact file through the real
    // Studio command with a simulated file dialog.
    enter(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(invalid);
    cx.simulate_keystrokes("enter ctrl-s");
    cx.run_until_parked();
    let saved = snap(cx);
    let saved_bytes = std::fs::read(&saved_path).unwrap();
    std::fs::write(&other, &saved_bytes).unwrap();
    open(cx, &path);
    assert_eq!(snap(cx), before, "opened independent original fixture");
    open(cx, &saved_path);
    let reopened = snap(cx);
    assert_eq!(reopened, (saved.0, saved.1, 0, Assessment::Invalid));
    assert_eq!(std::fs::read(&saved_path).unwrap(), saved_bytes);

    // Byte-identical saved workflow identity, revision and node ID, but a new
    // document session cannot inherit pending Text from the old document.
    enter(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("\"0007\"");
    studio.update_in(cx, |s, w, c| {
        assert!(s.property.is_some(), "pending editor before replacement");
        s.load_fixture(other.clone(), w, c);
        s.document.editable_mut().unwrap().selected = Some(Id::new("parse").unwrap());
        assert!(s.property.is_none());
        s.finish_message(true, w, c);
    });
    assert_eq!(snap(cx), reopened);
    assert_eq!(std::fs::read(&other).unwrap(), saved_bytes);

    // Imported Variable remains a declaration/reference only: no edit button,
    // direct activation also refuses, and binding and saved bytes are unchanged.
    open(cx, &variable_path);
    studio.update_in(cx, |s, w, c| {
        s.edit_message(w, c);
        assert!(s.property.is_none());
        c.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("edit-json-text").is_none());
    let variable = snap(cx);
    assert_eq!(
        (variable.0, variable.2, variable.3),
        (
            Input::Variable(Id::new("source").unwrap()),
            0,
            Assessment::NotCheckedVariable,
        )
    );
    assert_eq!(std::fs::read(&variable_path).unwrap(), variable_bytes);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn staged_json_error_action_returns_to_current_grapheme_without_applying(cx: &mut TestAppContext) {
    use gpui::{EntityInputHandler, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(|app| {
        super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, dark, geometry) in [
        (Locale::Vi, true, size(px(352.), px(320.))),
        (Locale::En, false, size(px(1320.), px(820.))),
    ] {
        let OpenedWorkflow::Editable(workflow) = decode(WIRE).unwrap() else {
            panic!("eligible authored Parse JSON");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(geometry);
        cx.simulate_accessibility_activation();
        let (before, history, pin) = studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("parse").unwrap());
            s.document = Document::Editable(Box::new(draft));
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            w.focus(&s.message_focus, c);
            c.notify();
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                DraftPin::current(s).unwrap(),
            )
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        draw(cx);
        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.simulate_keystrokes("ctrl-a");
        let invalid = r#"{"name": @}"#;
        cx.simulate_input(invalid);
        draw(cx);
        assert!(cx.debug_bounds("json-staged-position").is_some());
        assert!(
            cx.debug_bounds("json-staged-go-to-error").is_some(),
            "current staged syntax location needs an explicit Go to error"
        );
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        // TestApp has no platform frame loop: deliver the ScrollAnchor reveal.
        cx.update(|w, c| w.simulate_next_frame(c));
        draw(cx);
        let b = cx.debug_bounds("json-staged-go-to-error").unwrap();
        let view = cx.debug_bounds("properties-scroll").unwrap();
        assert!(
            view.contains(&b.center()),
            "keyboard focus reveals the actual action"
        );
        let enter = |cx: &mut VisualTestContext| {
            let stroke = gpui::Keystroke::parse("enter").unwrap();
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: stroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke: stroke });
            draw(cx);
        };
        enter(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let edit = s.property.as_ref().expect("jump is not Apply");
            assert!(edit.input.focus_handle(c).is_focused(w));
            assert_eq!(edit.input.read(c).value(), invalid);
            assert!(pin.matches(s));
        });
        cx.simulate_input("9");
        draw(cx);
        studio.read_with(cx, |s, c| {
            let draft = s.document.editable().unwrap();
            assert_eq!(
                s.property.as_ref().unwrap().input.read(c).value(),
                r#"{"name": 9@}"#
            );
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().history_state(), history);
        });
        // No made-up caret or action when a strict duplicate-key result has
        // no coordinate in the presentation parser.
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(r#"{"duplicate":1,"duplicate":2}"#);
        draw(cx);
        assert!(cx.debug_bounds("json-staged-position").is_none());
        assert!(cx.debug_bounds("json-staged-go-to-error").is_none());
        // A real pointer-down on the former paint cannot acquire the
        // new generation even when the edited bytes and location match.
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(invalid);
        draw(cx);
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        // TestApp has no platform frame loop: deliver the ScrollAnchor reveal.
        cx.update(|w, c| w.simulate_next_frame(c));
        draw(cx);
        let at = cx.debug_bounds("json-staged-go-to-error").unwrap().center();
        assert!(cx.debug_bounds("properties-scroll").unwrap().contains(&at));
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
        studio.update_in(cx, |s, w, c| {
            let input = s.property.as_ref().unwrap().input.clone();
            input.update(c, |field, c| {
                field.replace_text_in_range(Some(0..invalid.len()), invalid, w, c);
            });
        });
        draw(cx);
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Default::default(),
            click_count: 1,
        });
        draw(cx);
        studio.update_in(cx, |s, w, c| {
            s.property.as_ref().unwrap().input.update(c, |field, c| {
                assert_eq!(
                    field.selected_text_range(false, w, c).unwrap().range,
                    invalid.len()..invalid.len(),
                    "retired paint must not move the caret"
                );
            });
        });
        cx.simulate_keystrokes("escape");
        draw(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.property.is_none() && pin.matches(s));
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().history_state(), history);
        });
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn parse_json_duplicate_keys_get_actionable_localized_advice_without_an_invented_caret(
    cx: &mut TestAppContext,
) {
    use gpui::VisualTestContext;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    const NAME: &str = "fixture_secret_key";
    const REPEATED: &str = r#"{"nested":[{"fixture_secret_key":1,"fixture_secret_\u006bey":2}]}"#;
    const REPAIRED: &str = r#"  {"nested":[{"first":1,"second":2}]}  "#;

    cx.update(|app| {
        super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    };
    for (locale, dark, size, feedback) in [
        (
            Locale::En,
            false,
            size(px(1320.), px(820.)),
            "A JSON object has a repeated key. Rename or remove one occurrence.",
        ),
        (
            Locale::Vi,
            true,
            size(px(352.), px(320.)),
            "Một đối tượng JSON có khóa bị trùng. Hãy đổi tên hoặc xóa một khóa.",
        ),
    ] {
        let mut wire: serde_json::Value = serde_json::from_slice(WIRE).unwrap();
        wire["body"][0]["inputs"]["text"]["value"]["value"] = serde_json::json!(REPEATED);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("Parse JSON source is an already-supported opaque Text");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(size);
        cx.simulate_accessibility_activation();
        let before = studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("parse").unwrap());
            let snap = (draft.workflow_bytes(), draft.editor().history_state());
            s.document = Document::Editable(Box::new(draft));
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            c.notify();
            snap
        });
        draw(cx);
        assert!(cx.debug_bounds("json-literal-syntax").is_some());
        assert!(cx.debug_bounds("json-literal-position").is_none());
        let staged_label = |cx: &mut VisualTestContext, summary: &str| {
            let heading = locale.label(Msg::Source("Staged JSON syntax", "Cú pháp JSON đang sửa"));
            let expected = format!("{heading} · {summary}");
            cx.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(
                    tree["nodes"].as_object().unwrap().values().any(|node| {
                        node["aria"]["role"] == "Status" && node["aria"]["label"] == expected
                    }),
                    "staged Properties shows actionable duplicate-key advice, not generic invalid JSON"
                );
            });
        };

        cx.update(|w, c| {
            let focus = studio.read(c).message_focus.clone();
            assert!(focus.is_rendered(w));
            w.focus(&focus, c);
        });
        cx.simulate_keystrokes("enter");
        draw(cx);
        staged_label(cx, feedback);
        assert!(cx.debug_bounds("json-staged-position").is_none());
        assert!(cx.debug_bounds("json-staged-go-to-error").is_none());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(REPAIRED);
        draw(cx);
        staged_label(cx, locale.label(Msg::JsonLiteralObject));
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds("json-staged-syntax").is_none());
        assert!(cx.debug_bounds("json-literal-syntax").is_some());
        let passive = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        assert!(!passive.contains(NAME), "do not disclose the source key");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before.0);
            assert_eq!(draft.editor().history_state(), before.1);
            assert_eq!(draft.editor().undo_depth(), 0);
            assert_eq!(s.locale.label(status(s).message()), feedback);
        });
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_repairs_one_logical_line_and_redecodes_exact_text_in_memory(
    cx: &mut TestAppContext,
) {
    use gpui::{EntityInputHandler, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    const MALFORMED: &str = "{\r\n  \"tên\": \"Đ🧪 e\u{301}\",\r\n  \"amount\": @\r\n}\r\n";
    let damaged = MALFORMED.find('@').unwrap();
    let line_start = MALFORMED[..damaged].rfind('\n').unwrap() + 1;
    let caret_units = |byte: usize| MALFORMED[..byte].encode_utf16().count();
    let repaired = MALFORMED.replacen('@', "7", 1);

    cx.update(|app| {
        super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    };
    for (locale, dark, viewport) in [
        (Locale::En, false, size(px(1320.), px(820.))),
        (Locale::Vi, true, size(px(352.), px(320.))),
    ] {
        let mut wire: serde_json::Value = serde_json::from_slice(WIRE).unwrap();
        wire["body"][0]["inputs"]["text"]["value"]["value"] = serde_json::json!(MALFORMED);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("the exact Parse JSON input is authored opaque Text");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(viewport);
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("parse").unwrap());
            s.document = Document::Editable(Box::new(draft));
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            c.notify();
        });
        draw(cx);

        let snap = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    serde_json::from_slice::<serde_json::Value>(&draft.workflow_bytes()).unwrap(),
                    draft.editor().undo_depth(),
                    draft.editor().history_state(),
                )
            })
        };
        let before = snap(cx);
        let open_literal = |cx: &mut VisualTestContext| {
            assert!(cx.debug_bounds("json-literal-position").is_some());
            cx.update(|w, c| {
                let edit = studio.read(c).message_focus.clone();
                assert!(edit.is_rendered(w));
                w.focus(&edit, c);
            });
            cx.simulate_keystrokes("enter");
            draw(cx);
        };
        let caret = |cx: &mut VisualTestContext| {
            studio.update_in(cx, |s, w, c| {
                let input = s
                    .property
                    .as_ref()
                    .expect("real Parse JSON editor")
                    .input
                    .clone();
                assert!(input.focus_handle(c).is_focused(w));
                input.update(c, |input, c| {
                    input.selected_text_range(false, w, c).unwrap().range
                })
            })
        };
        let stage_repair = |cx: &mut VisualTestContext| {
            assert_eq!(caret(cx), caret_units(damaged)..caret_units(damaged));
            cx.simulate_keystrokes("home");
            assert_eq!(
                caret(cx),
                caret_units(line_start)..caret_units(line_start),
                "Home from the original diagnostic must stay on its logical line"
            );
            cx.simulate_keystrokes("end");
            let logical_end = caret_units(damaged + 1);
            assert_eq!(
                caret(cx),
                logical_end..logical_end,
                "End stops before the line's CRLF"
            );
            cx.simulate_keystrokes("backspace");
            cx.simulate_input("7");
            draw(cx);
            studio.read_with(cx, |s, c| {
                let edit = s.property.as_ref().unwrap();
                assert_eq!(edit.input.read(c).value(), repaired);
            });
            assert_eq!(
                snap(cx),
                before,
                "logical navigation and repair only stage the Text"
            );
        };

        open_literal(cx);
        stage_repair(cx);
        cx.simulate_keystrokes("ctrl-home");
        assert_eq!(caret(cx), 0..0);
        cx.simulate_keystrokes("ctrl-end");
        let document_end = MALFORMED.encode_utf16().count();
        assert_eq!(caret(cx), document_end..document_end);
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(
            snap(cx),
            before,
            "Cancel retains the original CRLF bytes and history"
        );

        open_literal(cx);
        stage_repair(cx);
        cx.simulate_keystrokes("enter");
        draw(cx);
        let authored = snap(cx);
        let mut expected = before.0.clone();
        expected["revision"] = serde_json::json!(before.0["revision"].as_u64().unwrap() + 1);
        expected["body"][0]["inputs"]["text"]["value"]["value"] = serde_json::json!(repaired);
        assert_eq!(authored.0, expected);
        assert_eq!(authored.1, before.1 + 1);
        assert_eq!(
            studio.read_with(cx, |s, _| status(s)),
            Assessment::Valid(Root::Object)
        );

        let committed =
            studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&committed).unwrap() else {
            panic!("the exact authored text must re-decode without filesystem access");
        };
        assert_eq!(reopened.to_bytes().unwrap(), committed);

        cx.simulate_keystrokes("ctrl-z");
        draw(cx);
        let undone = snap(cx);
        let mut original = before.0.clone();
        original["revision"] = undone.0["revision"].clone();
        assert_eq!(
            (undone.0, undone.1, undone.2),
            (original, before.1, before.2)
        );

        studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(reopened);
            draft.selected = Some(Id::new("parse").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "Memory replay", w, c);
        });
        draw(cx);
        let reopened = snap(cx);
        assert_eq!((reopened.0, reopened.1), (expected, 0));
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), committed);
            assert_eq!(status(s), Assessment::Valid(Root::Object));
        });
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(debug_assertions)]
fn saved_parse_json_text_in_memory_cap_and_opaque_retry(cx: &mut TestAppContext, locale: Locale) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};
    use serde_json::{Value, json};

    const ORIGINAL: &str = "seed00";
    const OVER: &str = " 08000 invalid opaque Text ";
    const FIT: &str = " 0007  ";

    let mut seed: Value = serde_json::from_slice(WIRE).unwrap();
    seed["layout"]["groups"] = json!([{"id":"pad","name":"","members":[]}]);
    seed["body"][0]["inputs"]["text"]["value"]["value"] = json!(ORIGINAL);
    let OpenedWorkflow::Editable(seed) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("the saved Parse fixture must be editable");
    };
    let mut wire: Value = serde_json::from_slice(&seed.to_bytes().unwrap()).unwrap();
    let compact_frame = serde_json::to_vec(&wire).unwrap().len();
    wire["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - compact_frame - 1));
    let fixture_bytes = serde_json::to_vec(&wire).unwrap();
    let OpenedWorkflow::Editable(checked) = decode(&fixture_bytes).unwrap() else {
        panic!("the near-limit Parse incumbent must reopen");
    };
    let baseline = checked.to_bytes().unwrap();
    assert_eq!(fixture_bytes.len(), MAX_WORKFLOW_BYTES - 1);
    assert_eq!(baseline.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(baseline.strip_suffix(b"\n"), Some(fixture_bytes.as_slice()));
    let projected_size = |text: &str| {
        let mut candidate = wire.clone();
        candidate["revision"] = json!(4);
        candidate["body"][0]["inputs"]["text"]["value"]["value"] = json!(text);
        serde_json::to_vec(&candidate).unwrap().len()
    };
    assert!(projected_size(OVER) > MAX_WORKFLOW_BYTES);
    assert_eq!(projected_size(FIT), MAX_WORKFLOW_BYTES);

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let inspect = |d: &Draft| {
        let [
            Node::Action {
                action: Action::Catalog(step),
                ..
            },
        ] = d.document().body()
        else {
            panic!("expected one exact Parse JSON step");
        };
        (
            step.bindings().inputs["text"].clone(),
            step.bindings().outputs["value"].clone(),
            d.document().revision(),
            d.editor().undo_depth(),
            d.editor().history_state(),
        )
    };

    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        let draft = Draft::new(checked);
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(draft)),
            "Synthetic Parse Text",
            w,
            c,
        );
        s.document.editable_mut().unwrap().selected = Some(Id::new("parse").unwrap());
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
        w.activate_window();
        c.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("properties-scroll").is_some());
    let before = studio.read_with(cx, |s, _| inspect(s.document.editable().unwrap()));
    assert_eq!(before.0, Input::Text(ORIGINAL.into()));
    assert_eq!(before.1.as_str(), "data");
    assert_eq!((before.2, before.3), (3, 0));
    let edit = cx
        .debug_bounds("edit-json-text")
        .expect("real Parse Properties edit button");
    cx.simulate_click(edit.center(), Default::default());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(OVER);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert_eq!(inspect(d), before);
        assert!(
            d.workflow_bytes() == baseline,
            "overflow must not change the wire"
        );
        let edit = s
            .property
            .as_ref()
            .expect("refusal must retain the staged editor");
        assert_eq!(edit.input.read(c).value(), OVER, "retain exact opaque Text");
        assert!(edit.input.focus_handle(c).is_focused(w));
        assert_eq!(
            edit.error,
            Some(locale.label(Msg::Source(
                "This edit would exceed the workflow size limit. Remove some content and try again.",
                "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
            ))),
            "{locale:?}: real aggregate overflow must not look like a missing message"
        );
    });
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );

    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(FIT);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert!(s.property.is_none());
        let d = s.document.editable().unwrap();
        let after = inspect(d);
        assert_eq!(after.0, Input::Text(FIT.into()));
        assert_eq!((&after.1, after.2, after.3), (&before.1, 4, 1));
        assert_eq!(d.workflow_bytes().len(), MAX_WORKFLOW_BYTES);
        assert_eq!(status(s), Assessment::Invalid, "syntax remains advisory");
    });

    let stored = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(saved) = decode(&stored).unwrap() else {
        panic!("exact-limit workflow must reopen from its canonical bytes");
    };
    assert!(
        saved.to_bytes().unwrap() == stored && stored.len() == MAX_WORKFLOW_BYTES,
        "canonical encoded retry wire is stable across in-memory reopen"
    );
    let saved = inspect(&Draft::new(saved));
    assert_eq!(
        (saved.0, saved.1, saved.2, saved.3),
        (Input::Text(FIT.into()), before.1.clone(), 4, 0)
    );
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let undone = inspect(s.document.editable().unwrap());
        assert_eq!(
            (undone.0, undone.1, undone.3, undone.4),
            (before.0.clone(), before.1.clone(), before.3, before.4)
        );
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_literal_cap_retains_opaque_retry_en(cx: &mut TestAppContext) {
    saved_parse_json_text_in_memory_cap_and_opaque_retry(cx, Locale::En);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_literal_cap_retains_opaque_retry_vi(cx: &mut TestAppContext) {
    saved_parse_json_text_in_memory_cap_and_opaque_retry(cx, Locale::Vi);
}
