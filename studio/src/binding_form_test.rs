use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_runtime::simulation::{Plan, Problem};
use serde_json::{Value, json};

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|cx| {
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1320.), px(820.)));
    (studio, cx)
}

fn snapshot(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<u8>, usize, Option<Id>) {
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        (
            d.workflow_bytes(),
            d.editor().undo_depth(),
            d.selected.clone(),
        )
    })
}

#[gpui::test]
fn required_path_and_destination_reveal_the_actionable_control(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    let before = snapshot(&studio, cx);
    cx.simulate_keystrokes("a c s v enter shift-tab enter");
    let assert_row = |cx: &mut VisualTestContext, index: usize, expected: &str| {
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("expected a binding form");
            };
            assert_eq!(picker.error, Some(expected));
            assert!(form.controls(app)[index].is_focused(w), "field {index}");
            let row = form.scroll.bounds_for_item(index + 2).unwrap();
            let offset = form.scroll.offset().y;
            assert!(row.top() + offset >= form.scroll.bounds().top());
            assert!(row.bottom() + offset <= form.scroll.bounds().bottom());
        });
        assert_eq!(snapshot(&studio, cx), before);
    };
    assert_row(cx, 0, "Enter a file path.");
    cx.simulate_keystrokes("x enter");
    assert_row(cx, 3, "Choose a DataTable destination.");
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("expected the existing CSV destination selector");
        };
        assert_eq!(form.rows[3].choices.len(), 1);
        assert_eq!(form.rows[3].choices[0].0.as_str(), "csv_rows");
        assert!(form.rows[3].new_local.is_none());
    });
    cx.simulate_keystrokes("space tab tab enter");
    let (wire, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    let document: Value = serde_json::from_slice(&wire).unwrap();
    let step = document["body"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["action"] == "csv.read")
        .unwrap();
    assert_eq!(step["inputs"]["path"]["value"]["value"], "x");
    assert_eq!(step["outputs"]["table"], "csv_rows");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(snapshot(&studio, cx).1, 0);
}

#[gpui::test]
fn unavailable_destination_keeps_focus_on_a_rendered_control(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut doc: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    doc["variables"] = json!([]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!("expected editable workflow");
    };
    studio.update(cx, |s, cx| {
        s.locale = Locale::Vi;
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        cx.notify();
    });
    let before = snapshot(&studio, cx);
    // File Checksum and Read Text still require an existing writable Text
    // destination. Preserve the pre-existing focus-and-Cancel negative.
    for id in ["file.checksum", "file.read_text"] {
        cx.simulate_keystrokes("a");
        cx.simulate_input(id);
        cx.simulate_keystrokes("enter x enter");
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("expected File bindings for {id}");
            };
            assert_eq!(form.entry.id, id);
            assert!(form.rows.last().unwrap().new_local.is_none());
            assert_eq!(picker.error, Some("Thiếu biến Text có thể ghi"));
            let input = picker.phase.focus_handle(app);
            assert!(input.is_rendered(w) && input.is_focused(w));
        });
        cx.simulate_keystrokes("escape");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert_eq!(snapshot(&studio, cx), before);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn compact_date_parse_reveals_unavailable_output_without_stealing_focus(cx: &mut TestAppContext) {
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, dark) in [(Locale::Vi, true), (Locale::En, false)] {
        // A Workflow Input of the exact Date type is not a writable destination.
        // Unlike CSV Insert, this form does not offer Create Local.
        let doc = WorkflowDocument::with_variables(
            Id::new("authoring_only").unwrap(),
            4,
            vec![],
            vec![Variable {
                id: Id::new("incoming_date").unwrap(),
                name: "Input date".into(),
                ty: Scalar::Date,
                scope: Scope::Input,
            }],
        )
        .unwrap();
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        let (before, history, pin, caller) = studio.update_in(cx, |s, w, c| {
            s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                "Author Date destination",
                EditorSession::new(doc),
            ))));
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                DraftPin::current(s).unwrap(),
                s.search_trigger.clone(),
            )
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        draw(cx);
        cx.simulate_keystrokes("a");
        cx.simulate_input("date.parse");
        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.simulate_input("2026-12-19");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("yyyy-MM-dd");
        cx.simulate_keystrokes("shift-tab shift-tab");
        draw(cx);
        let submit = cx.update(|w, app| {
            let s = studio.read(app);
            let picker = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("actual Date Parse binding form");
            };
            assert_eq!(form.entry.id, "date.parse");
            assert!(picker.submit.is_focused(w) && picker.submit.is_rendered(w));
            assert_eq!(form.rows.len(), 4);
            assert!(form.rows[2].literal().is_none() && form.rows[2].selected().is_none());
            assert_eq!(form.rows[3].field.key, "date");
            assert_eq!(form.rows[3].field.ty, FieldType::Date);
            assert!(!form.rows[3].has_choices() && form.rows[3].new_local.is_none());
            assert_eq!(form.rows[3].field.role, FieldRole::Output);
            assert!(!form.rows[3].focus.is_rendered(w));
            picker.submit.clone()
        });
        let mut clipped = false;
        for h in [320., 288., 268., 244., 220.] {
            cx.simulate_resize(size(px(352.), px(h)));
            draw(cx);
            // Test fixture positions the scroll only. The actual public
            // Add control, not the harness, owns validation and reveal.
            studio.update(cx, |s, app| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!("same pending form")
                };
                form.scroll.set_offset(point(px(0.), px(0.)));
                app.notify();
            });
            draw(cx);
            clipped = studio.read_with(cx, |s, _| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!("same pending form")
                };
                let output = form.scroll.bounds_for_item(5).unwrap();
                output.bottom() + form.scroll.offset().y > form.scroll.bounds().bottom()
            });
            if clipped {
                break;
            }
        }
        assert!(clipped, "setup: real destination row is vertically clipped");
        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            let picker = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("the actual blocked form must remain open");
            };
            assert_eq!(
                picker.error,
                Some(locale.label(Msg::Source(
                    "No writable Date variable",
                    "Không có biến Date có thể ghi",
                )))
            );
            assert!(submit.is_focused(w) && submit.is_rendered(w));
            assert!(!form.rows[3].focus.is_rendered(w) && !form.rows[3].focus.is_focused(w));
            let row = form.scroll.bounds_for_item(5).unwrap();
            let mask = form.scroll.bounds();
            let offset = form.scroll.offset();
            assert_eq!(offset.x, px(0.));
            assert!(
                row.top() + offset.y >= mask.top() - px(1.)
                    && row.bottom() + offset.y <= mask.bottom() + px(1.),
                "the blocked Date Output explanation must come into view"
            );
            let draft = s.document.editable().unwrap();
            assert!(pin.matches(s));
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().history_state(), history);
        });
        assert!(!cx.has_pending_prompt());
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.picker.is_none() && caller.is_focused(w) && pin.matches(s));
            let d = s.document.editable().unwrap();
            assert_eq!(d.workflow_bytes(), before);
            assert_eq!(d.editor().history_state(), history);
        });
    }
}

fn csv_without_writable_destination(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
) {
    let mut doc: Value = serde_json::from_slice(&snapshot(studio, cx).0).unwrap();
    doc["variables"] = json!([
        {"id": "input_rows", "name": "Upstream", "type": "DataTable", "scope": "input"},
        {"id": "wrong_type", "name": "Taken", "type": "Text", "scope": "local"}
    ]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!("expected editable CSV authoring fixture");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        w.focus(&s.focus, c);
        c.notify();
    });
}

fn stage_csv_create_local(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let before = snapshot(studio, cx);
    cx.simulate_keystrokes("a c s v enter x enter");
    cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("expected real CSV bindings");
        };
        assert_eq!(form.entry.id, "csv.read");
        assert_eq!(form.rows.len(), 4, "optional JSON schema stays hidden");
        let output = &form.rows[3];
        assert_eq!(output.field.key, "table");
        assert!(
            output.choices.is_empty(),
            "reject Input scope and wrong type"
        );
        assert!(output.new_local.is_some() && output.active_local().is_none());
        assert!(output.focus.is_rendered(w) && output.focus.is_focused(w));
        assert_eq!(picker.error, Some(s.locale.label(Msg::SelectTable)));
    });
    assert_eq!(snapshot(studio, cx), before);
    cx.simulate_keystrokes("space");
    cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("expected CSV bindings after choosing Create");
        };
        assert_eq!(picker.error, None);
        let local = form.rows[3].active_local().unwrap();
        assert_eq!(local.declaration.ty, Scalar::DataTable);
        assert_eq!(local.declaration.scope, Scope::Local);
        let focus = local.name.focus_handle(app);
        assert!(focus.is_rendered(w) && focus.is_focused(w));
        let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        let caption = match s.locale {
            Locale::En => "Table → · Target: local variable · DataTable",
            Locale::Vi => "Bảng → · Đích: biến cục bộ · DataTable",
        };
        assert!(
            tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button" && node["aria"]["label"] == caption
            }),
            "localized DataTable choice: {caption}"
        );
    });
    assert_eq!(snapshot(studio, cx), before);
}

#[gpui::test]
fn csv_opt_in_local_destination_is_atomic_and_reopens(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    for (locale, invalid_name) in [
        (
            Locale::En,
            "Enter a unique local variable name without control characters.",
        ),
        (
            Locale::Vi,
            "Nhập tên biến cục bộ duy nhất và không chứa ký tự điều khiển.",
        ),
    ] {
        csv_without_writable_destination(&studio, cx, locale);
        let before = snapshot(&studio, cx);
        stage_csv_create_local(&studio, cx);
        for keys in ["enter", "t a k e n enter"] {
            cx.simulate_keystrokes(keys);
            assert_eq!(
                studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
                Some(invalid_name)
            );
            assert_eq!(snapshot(&studio, cx), before);
        }
        cx.simulate_keystrokes("escape");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert_eq!(snapshot(&studio, cx), before);

        stage_csv_create_local(&studio, cx);
        cx.simulate_keystrokes("r e s u l t enter");
        let (wire, undo_depth, _) = snapshot(&studio, cx);
        assert_eq!(undo_depth, before.1 + 1);
        let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
            panic!("saved wire must reopen in Editor");
        };
        assert_eq!(reopened.to_bytes().unwrap(), wire);
        assert_eq!(reopened.editor().undo_depth(), 0);
        let document = reopened.editor().document();
        let Node::Action {
            action: Action::Catalog(node),
            ..
        } = document
            .body()
            .iter()
            .find(|node| matches!(node, Node::Action { action, .. } if action.id() == "csv.read"))
            .unwrap()
        else {
            panic!("expected saved CSV action")
        };
        assert_eq!(
            node.bindings().inputs.len(),
            1,
            "do not fill optional defaults"
        );
        assert_eq!(node.bindings().inputs["path"], Input::FilePath("x".into()));
        let id = &node.bindings().outputs["table"];
        let variable = document.variables().iter().find(|v| &v.id == id).unwrap();
        assert_eq!(
            (variable.name.as_str(), variable.ty, variable.scope),
            ("result", Scalar::DataTable, Scope::Local)
        );
        assert_eq!(document.variables().len(), 3);

        cx.simulate_keystrokes("ctrl-z");
        let (undone, depth, _) = snapshot(&studio, cx);
        assert_eq!(depth, before.1);
        let before: Value = serde_json::from_slice(&before.0).unwrap();
        let undone: Value = serde_json::from_slice(&undone).unwrap();
        assert_eq!(undone["variables"], before["variables"]);
        assert_eq!(undone["body"], before["body"]);
    }
}

#[gpui::test]
fn csv_staged_local_refuses_a_stale_insertion_without_a_declaration(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    csv_without_writable_destination(&studio, cx, Locale::En);
    stage_csv_create_local(&studio, cx);
    cx.simulate_keystrokes("r e s u l t");
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        draft
            .insert(
                &draft.target_after_selection(),
                &LOG,
                "temporarily change revision",
            )
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
        c.notify();
    });
    let before = snapshot(&studio, cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::En.label(Msg::FormStale))
    );
    cx.simulate_keystrokes("escape");
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    assert_eq!(snapshot(&studio, cx), before);
}

#[gpui::test]
fn validation_reveals_create_local_as_the_only_destination(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.simulate_accessibility_activation();
    let mut doc: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    doc["variables"] = json!([]);
    for (locale, message, choice) in [
        (
            Locale::En,
            "Choose a Text destination.",
            "Text → · No destination · activate to create one",
        ),
        (
            Locale::Vi,
            "Chọn biến đích kiểu Text.",
            "Văn bản → · Chưa có biến đích · chọn để tạo biến",
        ),
    ] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
        else {
            panic!("expected editable workflow");
        };
        studio.update(cx, |s, cx| {
            s.locale = locale;
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            cx.notify();
        });
        let before = snapshot(&studio, cx);
        cx.simulate_keystrokes("a r e p l a c e enter x tab y enter");
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("expected Replace bindings");
            };
            let output = &form.rows[3];
            assert!(output.focus.is_rendered(w) && output.focus.is_focused(w));
            assert_eq!(picker.error, Some(message));
            let bounds = form.scroll.bounds_for_item(5).unwrap();
            let offset = form.scroll.offset().y;
            assert!(bounds.top() + offset >= form.scroll.bounds().top());
            assert!(bounds.bottom() + offset <= form.scroll.bounds().bottom());
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            for (role, label) in [("Button", choice), ("Alert", message)] {
                assert!(
                    nodes.values().any(|node| {
                        node["aria"]["role"] == role && node["aria"]["label"] == label
                    }),
                    "{role}: {label}"
                );
            }
        });
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("space");
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("expected Replace bindings");
            };
            assert_eq!(picker.error, None);
            let name = form.rows[3].active_local().unwrap().name.focus_handle(app);
            assert!(name.is_rendered(w) && name.is_focused(w));
        });
        cx.simulate_keystrokes("n escape");
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.picker.is_none() && s.focus.is_focused(w));
        });
        assert_eq!(snapshot(&studio, cx), before);
    }
}

#[gpui::test]
fn missing_optional_field_noop_must_still_match_its_editor_target(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_keystrokes("a r e a d enter x tab tab space tab tab enter");
    let open_encoding = |cx: &mut VisualTestContext| {
        let focus = studio.read_with(cx, |s, _| s.file_focus[1].clone());
        cx.update(|w, app| w.focus(&focus, app));
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("expected an encoding field");
            };
            assert_eq!(form.rows[0].field.key, "encoding");
        });
    };
    let before = snapshot(&studio, cx);
    open_encoding(cx);
    cx.simulate_keystrokes("enter");
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    assert_eq!(snapshot(&studio, cx), before);
    open_encoding(cx);
    studio.update(cx, |s, _| {
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        draft
            .insert(&draft.target_after_selection(), &LOG, "temporary")
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
    });
    let changed = snapshot(&studio, cx);
    assert_ne!(changed.0, before.0);
    assert_eq!(changed.2, before.2);
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().expect("must retain the stale form");
        assert_eq!(picker.error, Some("Workflow changed. Reopen the form."));
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), changed);
}

#[gpui::test]
fn text_forms_keep_wire_identity_and_do_not_enable_simulation(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for (action, keys, output) in [
        ("text.replace", "a r e p l a c e enter", "text"),
        ("text.sanitize_filename", "a s a n i t i z e enter", "name"),
        ("text.trim", "a t r i m enter", "text"),
    ] {
        let original = snapshot(&studio, cx);
        cx.simulate_keystrokes(keys);
        cx.simulate_keystrokes("x shift-enter y enter");
        assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
        assert_eq!(snapshot(&studio, cx), original);
        if action == "text.replace" {
            cx.simulate_keystrokes("x tab tab");
        }
        // Validation already focused the missing destination on the two
        // single-input forms. Replace first needed a Find literal.
        cx.simulate_keystrokes("space tab tab enter alt-3");
        let (bytes, depth, id) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        let index = doc["body"]
            .as_array()
            .unwrap()
            .iter()
            .position(|n| n["id"] == id.as_ref().unwrap().as_str())
            .unwrap();
        let step = &doc["body"][index];
        assert_eq!(step["action"], action);
        assert_eq!(step["version"], 1);
        let literal = |s: &str| json!({"kind":"literal","value":{"type":"Text","value":s}});
        let mut inputs = json!({"text":literal("x\ny")});
        if action == "text.replace" {
            inputs["from"] = literal("x");
            inputs["to"] = literal("");
        }
        assert_eq!(step["inputs"], inputs);
        assert_eq!(step["outputs"], json!({(output):"file_result"}));
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!()
        };
        let document = reopened.editor().document();
        let Err(problems) = Plan::validate_all(document, &crate::model::SAMPLE_MESSAGES) else {
            panic!("unexpected simulation plan for {action}")
        };
        assert!(matches!(problems.as_slice(),
            [Problem::Unsupported(node, name)] if Some(node) == id.as_ref() && *name == action));
        let mut missing = inputs.clone();
        missing
            .as_object_mut()
            .unwrap()
            .remove(if action == "text.replace" {
                "to"
            } else {
                "text"
            });
        for (key, value) in [
            ("version", json!(2)),
            ("inputs", missing),
            ("outputs", json!({(output): "file_exists"})),
        ] {
            let mut invalid = doc.clone();
            invalid["body"][index][key] = value;
            let wire = serde_json::to_vec(&invalid).unwrap();
            let OpenedWorkflow::ReadOnly(view) = decode(&wire).unwrap() else {
                panic!()
            };
            assert_eq!(view.original_bytes(), wire);
        }
        let focus = studio.read_with(cx, |s, _| s.file_focus[0].clone());
        cx.update(|w, app| w.focus(&focus, app));
        cx.simulate_keystrokes("enter ctrl-a z escape");
        cx.update(|w, _| assert!(focus.is_focused(w)));
        assert_eq!(snapshot(&studio, cx), (bytes, depth, id.clone()));
        cx.simulate_keystrokes("enter ctrl-a z enter");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 2);
            assert_eq!(d.selected, id);
            let Some(Node::Action {
                action: Action::Catalog(node),
                ..
            }) = d.selected_node()
            else {
                panic!()
            };
            assert_eq!(node.bindings().inputs["text"], Input::Text("z".into()));
            assert_eq!(node.bindings().outputs[output].as_str(), "file_result");
        });
        cx.simulate_keystrokes("alt-1 ctrl-z");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.document.editable().unwrap().document().body(),
                document.body()
            )
        });
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(snapshot(&studio, cx).1, 0);
        assert!(studio.read_with(cx, |s, _| !s.document.editable().unwrap().is_dirty()));
    }
}

#[gpui::test]
fn text_form_stale_target_is_atomic_even_after_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("a r e p l a c e enter x tab y tab tab space tab tab");
    studio.update(cx, |s, _| {
        let d = s.document.editable_mut().unwrap();
        d.insert(&d.target_after_selection(), &LOG, "temporary")
            .unwrap();
        d.undo().unwrap();
    });
    let before = snapshot(&studio, cx);
    cx.simulate_keystrokes("enter");
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), before);
}

#[gpui::test]
fn text_form_keeps_input_and_output_ids_separate(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut doc: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    doc["variables"].as_array_mut().unwrap().extend([
        json!({"id":"src","name":"Result","scope":"input","type":"Text"}),
        json!({"id":"dest","name":"Result","scope":"output","type":"Text"}),
    ]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!()
    };
    studio.update(cx, |s, cx| {
        s.locale = Locale::Vi;
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        cx.notify();
    });
    cx.simulate_resize(size(px(640.), px(430.)));
    // Follow the rendered tab order to the stable Sanitize result. Newly
    // authorable action families can add earlier stops and passive rows.
    cx.simulate_keystrokes("a");
    let (sanitize, tab_limit) = studio.read_with(cx, |s, app| {
        let picker = s.picker.as_ref().unwrap();
        assert!(picker.searching());
        let rows = picker.search_results(app);
        assert!(
            rows.iter().any(|entry| {
                (entry.id, entry.version) == ("text.sanitize_filename", 1) && entry.can_insert()
            }),
            "Sanitize v1 is an actual authorable result"
        );
        (
            picker.results[&("text.sanitize_filename", 1)].clone(),
            rows.len() + 8,
        )
    });
    for _ in 0..tab_limit {
        if cx.update(|w, _| sanitize.is_focused(w)) {
            break;
        }
        cx.simulate_keystrokes("tab");
    }
    cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        assert!(sanitize.is_rendered(w) && sanitize.is_focused(w));
        let index = picker
            .search_results(app)
            .iter()
            .position(|entry| (entry.id, entry.version) == ("text.sanitize_filename", 1))
            .unwrap();
        let scroll = &picker.results_scroll;
        let row = scroll.bounds_for_item(index).unwrap();
        assert!(row.top() + scroll.offset().y >= scroll.bounds().top());
        assert!(row.bottom() + scroll.offset().y <= scroll.bounds().bottom());
    });
    cx.simulate_keystrokes("shift-tab");
    cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let replace = &picker.results[&("text.replace", 1)];
        assert!(replace.is_rendered(w) && replace.is_focused(w));
    });
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("the keyboard must enter the Replace binding form");
        };
        assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
    });
    cx.simulate_keystrokes("tab space tab space tab x tab tab tab tab space space tab tab enter");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = d.selected_node()
        else {
            panic!()
        };
        assert_eq!(
            node.bindings().inputs["text"],
            Input::Variable(Id::new("src").unwrap())
        );
        assert_eq!(node.bindings().inputs["from"], Input::Text("x".into()));
        assert_eq!(node.bindings().inputs["to"], Input::Text(String::new()));
        assert_eq!(node.bindings().outputs["text"].as_str(), "dest");
        assert_eq!(d.editor().undo_depth(), 1);
    });
}

#[gpui::test]
fn text_validation_reveals_the_exact_input_and_preserves_an_empty_replacement(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    let original = snapshot(&studio, cx);
    for keys in [
        "a s a n i t i z e enter",
        "a t r i m enter",
        "a r e p l a c e enter",
    ] {
        cx.simulate_keystrokes(keys);
        cx.simulate_input(" ");
        cx.simulate_keystrokes("enter");
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            assert_eq!(picker.error, Some(required(TextField::Source, Locale::En)));
            assert!(picker.phase.focus_handle(app).is_focused(w));
        });
        assert_eq!(snapshot(&studio, cx), original);
        cx.simulate_keystrokes("escape");
    }
    cx.simulate_keystrokes("a r e p l a c e enter x tab tab tab space tab tab enter");
    assert_eq!(snapshot(&studio, cx), original);
    cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!()
        };
        assert_eq!(picker.error, Some(required(TextField::Find, Locale::En)));
        assert!(form.controls(app)[1].is_focused(w));
    });
    cx.simulate_input(" ");
    cx.simulate_keystrokes("enter");
    let (wire, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    let doc: Value = serde_json::from_slice(&wire).unwrap();
    let step = doc["body"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["action"] == "text.replace")
        .unwrap();
    assert_eq!(step["inputs"]["from"]["value"]["value"], " ");
    assert_eq!(step["inputs"]["to"]["value"]["value"], "");
}

#[gpui::test]
fn inactive_text_repair_and_group_edit_keep_the_node_and_one_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let bytes = include_bytes!("../samples/repair-text.lwflow");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("repair.lwflow");
    std::fs::write(&path, bytes).unwrap();
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    studio.update(cx, |s, _| s.locale = Locale::Vi);
    let open_find = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("f5 down");
        // GPUI activates the focused test button on key up.
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
    };
    cx.simulate_keystrokes("alt-3");
    open_find(cx);
    let before = snapshot(&studio, cx);
    assert_eq!(before.1, 0);
    assert_eq!(before.2.as_ref().unwrap().as_str(), "clean_label");
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(required(TextField::Find, Locale::Vi))
        );
    });
    cx.simulate_keystrokes("a escape");
    assert_eq!(snapshot(&studio, cx), before);
    open_find(cx);
    cx.simulate_keystrokes("x enter");
    let single = snapshot(&studio, cx);
    assert_eq!(single.1, 1);
    let inputs = |bytes: &[u8]| {
        serde_json::from_slice::<Value>(bytes).unwrap()["body"][0]["else"][0]["inputs"].clone()
    };
    assert_eq!(inputs(&single.0)["from"]["value"]["value"], "x");
    assert_eq!(inputs(&single.0)["text"]["value"]["value"], "");
    let focus = studio.read_with(cx, |s, _| s.edit_all_focus.clone());
    cx.update(|w, app| w.focus(&focus, app));
    cx.simulate_keystrokes("enter z tab ctrl-a y tab b tab space tab tab enter");
    let (updated, depth, selected) = snapshot(&studio, cx);
    assert_eq!((depth, selected), (2, before.2));
    let values = inputs(&updated);
    for (key, value) in [("text", "z"), ("from", "y"), ("to", "b")] {
        assert_eq!(values[key]["value"]["value"], value);
    }
    let step = &serde_json::from_slice::<Value>(&updated).unwrap()["body"][0]["else"][0];
    assert_eq!(step["outputs"]["text"], "clean");
    cx.update(|w, _| assert!(focus.is_focused(w)));
    cx.simulate_keystrokes("enter enter");
    assert_eq!(snapshot(&studio, cx).1, 2, "unchanged Apply");
    cx.simulate_keystrokes("alt-1 ctrl-z");
    assert_eq!(inputs(&snapshot(&studio, cx).0), inputs(&single.0));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(snapshot(&studio, cx).1, 0);
    assert!(studio.read_with(cx, |s, _| !s.document.editable().unwrap().is_dirty()));
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[test]
fn stored_binding_labels_keep_direction_and_scope_in_both_languages() {
    use lensweft_editor::Scalar;

    let found = lensweft_catalog::resolve("text.trim", Some(1)).unwrap();
    let lensweft_catalog::Kind::Action(action) = &found.kind else {
        panic!("expected Text action");
    };
    let input = action
        .fields
        .iter()
        .find(|f| f.key == "text" && f.role == FieldRole::Input)
        .unwrap();
    let output = action
        .fields
        .iter()
        .find(|f| f.key == "text" && f.role == FieldRole::Output)
        .unwrap();
    let variable = |scope, ty| Variable {
        id: Id::new("sample_binding").unwrap(),
        name: "Synthetic".into(),
        ty,
        scope,
    };
    for (locale, from, local, out) in [
        (
            Locale::En,
            "From workflow input",
            "Target: local variable",
            "Target: workflow output",
        ),
        (
            Locale::Vi,
            "Từ đầu vào quy trình",
            "Đích: biến cục bộ",
            "Đích: đầu ra quy trình",
        ),
    ] {
        assert_eq!(
            binding_relationship(&variable(Scope::Input, Scalar::Text), input, locale),
            Some(from)
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Local, Scalar::Text), output, locale),
            Some(local)
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Output, Scalar::Text), output, locale),
            Some(out)
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Local, Scalar::Text), input, locale),
            None
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Input, Scalar::Text), output, locale),
            None
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Input, Scalar::Boolean), input, locale),
            None
        );
    }
}

#[test]
fn same_key_output_never_inherits_input_literal() {
    let found = lensweft_catalog::resolve("text.trim", Some(1)).unwrap();
    let lensweft_catalog::Kind::Action(action) = &found.kind else {
        panic!("expected Text action");
    };
    let field = |role| {
        action
            .fields
            .iter()
            .find(|f| f.key == "text" && f.role == role)
            .unwrap()
    };
    let mut bindings = Bindings::default();
    bindings
        .inputs
        .insert("text".into(), Input::Text("  synthetic  ".into()));
    let names = name_counts(&[]);
    assert_eq!(
        binding_display(field(FieldRole::Input), &bindings, &[], &names, Locale::En),
        ("  synthetic  ".into(), None)
    );
    assert_eq!(
        binding_display(field(FieldRole::Output), &bindings, &[], &names, Locale::En),
        ("Not set".into(), None)
    );
    bindings
        .outputs
        .insert("text".into(), Id::new("missing_target").unwrap());
    assert_eq!(
        binding_display(field(FieldRole::Output), &bindings, &[], &names, Locale::En),
        ("Unavailable reference".into(), None)
    );
}

#[gpui::test]
fn author_text_without_predeclared_destination_and_undo_one_edit(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut original: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    original["variables"] = json!([]);
    let OpenedWorkflow::Editable(workflow) =
        decode(&serde_json::to_vec(&original).unwrap()).unwrap()
    else {
        panic!()
    };
    studio.update(cx, |s, cx| {
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        cx.notify();
    });
    cx.simulate_resize(size(px(640.), px(430.)));
    let before = snapshot(&studio, cx);
    cx.simulate_keystrokes("a t r i m enter x tab space escape");
    assert_eq!(snapshot(&studio, cx), before);
    cx.simulate_keystrokes("a t r i m enter x tab space enter");
    assert_eq!(snapshot(&studio, cx), before);
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    cx.simulate_input("Clean result");
    cx.simulate_keystrokes("enter");
    let (bytes, undo_depth, selected) = snapshot(&studio, cx);
    assert_eq!(undo_depth, 1);
    let OpenedWorkflow::Editable(workflow) = decode(&bytes).unwrap() else {
        panic!()
    };
    let doc = workflow.editor().document();
    let [variable] = doc.variables() else {
        panic!()
    };
    assert_eq!(variable.name, "Clean result");
    assert_eq!(variable.ty, lensweft_editor::Scalar::Text);
    assert_eq!(variable.scope, lensweft_editor::Scope::Local);
    assert!(doc.body().iter().any(|node| {
        matches!(node, Node::Action { id, action: Action::Catalog(action) }
            if Some(id) == selected.as_ref() && action.bindings().outputs["text"] == variable.id)
    }));
    cx.simulate_keystrokes("ctrl-z");
    let (bytes, undo_depth, _) = snapshot(&studio, cx);
    assert_eq!(undo_depth, 0);
    let undone: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(undone["variables"], original["variables"]);
    assert_eq!(undone["body"], original["body"]);
}

#[gpui::test]
fn ea01_text_modes_apply_only_the_active_binding_and_restore_the_exact_id(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut doc: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    doc["variables"].as_array_mut().unwrap().extend([
        json!({"id":"ea_a","name":"Same","scope":"input","type":"Text"}),
        json!({"id":"ea_b","name":"Same","scope":"input","type":"Text"}),
        json!({"id":"ea_d","name":"Same","scope":"output","type":"Text"}),
    ]);
    doc["body"].as_array_mut().unwrap().push(json!({
        "kind":"action", "id":"ea_step", "action":"text.trim", "version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" 0001 "}}},
        "outputs":{"text":"ea_d"}
    }));
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!("fixture must remain editable")
    };
    studio.update(cx, |s, cx| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("ea_step").unwrap());
        s.document = Document::Editable(Box::new(draft));
        cx.notify();
    });
    cx.simulate_keystrokes("alt-3");
    let click = |cx: &mut VisualTestContext, selector: &'static str| {
        cx.run_until_parked();
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        cx.simulate_click(bounds.center(), Default::default());
        cx.run_until_parked();
    };
    let active = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            let Some(Node::Action {
                action: Action::Catalog(node),
                ..
            }) = d.selected_node()
            else {
                panic!("expected selected Trim")
            };
            assert_eq!(node.bindings().outputs["text"].as_str(), "ea_d");
            node.bindings().inputs["text"].clone()
        })
    };
    let open = |cx: &mut VisualTestContext| click(cx, "file-edit-0");
    let mode = |cx: &mut VisualTestContext| click(cx, "ea-text-mode-0");
    let select = |cx: &mut VisualTestContext| click(cx, "ea-text-variable-0");
    let before = snapshot(&studio, cx);
    for locale in [Locale::En, Locale::Vi] {
        studio.update(cx, |s, cx| {
            s.locale = locale;
            cx.notify();
        });
        cx.run_until_parked();
        for selector in [
            "ea-support-catalog",
            "ea-support-authoring",
            "ea-support-backend",
            "ea-support-simulation",
            "ea-support-run",
        ] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
    }

    open(cx);
    mode(cx);
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "unselected Variable is invalid"
    );
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    select(cx);
    select(cx);
    mode(cx);
    mode(cx);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    open(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(" 0017 ");
    mode(cx);
    select(cx);
    select(cx);
    mode(cx);
    click(cx, "commit-insert");
    assert_eq!(active(cx), Input::Text(" 0017 ".into()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);

    open(cx);
    mode(cx);
    select(cx);
    select(cx);
    mode(cx);
    mode(cx);
    click(cx, "commit-insert");
    assert_eq!(active(cx), Input::Variable(Id::new("ea_b").unwrap()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 2);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ea01.lwflow");
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().save_as(&path).unwrap()
    });
    let wire: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let step = wire["body"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "ea_step")
        .unwrap();
    assert_eq!(step["outputs"]["text"], "ea_d");
    assert_eq!(step["inputs"]["text"]["id"], "ea_b");
    assert!(matches!(
        decode(&std::fs::read(&path).unwrap()).unwrap(),
        OpenedWorkflow::Editable(_)
    ));

    cx.simulate_keystrokes("alt-1 ctrl-z");
    assert_eq!(active(cx), Input::Text(" 0017 ".into()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);

    cx.simulate_keystrokes("alt-3");
    open(cx);
    mode(cx);
    select(cx);
    studio.update(cx, |s, cx| {
        let draft = s.document.editable_mut().unwrap();
        draft
            .insert(&draft.target_after_selection(), &LOG, "temporary")
            .unwrap();
        draft.undo().unwrap();
        cx.notify();
    });
    let stale = snapshot(&studio, cx);
    click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    assert_eq!(
        snapshot(&studio, cx),
        stale,
        "stale target cannot write the active draft"
    );
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), stale);
}

fn dv21_trim_fixture(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Value {
    let mut wire: Value = serde_json::from_slice(&snapshot(studio, cx).0).unwrap();
    wire["revision"] = json!(1);
    wire["layout"] = json!({"positions": {}});
    wire["variables"] = json!([
        {"id":"source_a","name":"Same text","scope":"input","type":"Text"},
        {"id":"source_b","name":"Same text","scope":"input","type":"Text"},
        {"id":"trimmed","name":"Same text","scope":"output","type":"Text"},
    ]);
    wire["body"] = json!([{
        "kind":"action", "id":"trim", "action":"text.trim", "version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"  0007  "}}},
        "outputs":{"text":"trimmed"}
    }]);
    wire
}

fn dv21_open_trim(cx: &mut VisualTestContext, path: &std::path::Path) {
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths(), "open via the Studio command");
    cx.simulate_path_prompt_response(|_| Some(vec![path.to_owned()]));
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-o home enter");
    cx.simulate_keystrokes("alt-3");
    cx.run_until_parked();
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("properties-scroll").is_some());
}

fn dv21_save_as(cx: &mut VisualTestContext, path: &std::path::Path) -> Value {
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path(), "save via the Studio command");
    cx.simulate_new_path_selection(|_| Some(path.to_owned()));
    cx.run_until_parked();
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn dv21_click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn dv21_check_focus(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    expected: impl FnOnce(&Studio, &App) -> FocusHandle,
) {
    cx.update(|window, app| {
        let focus = expected(studio.read(app), app);
        assert!(focus.is_rendered(window), "keyboard control is rendered");
        assert!(
            focus.is_focused(window),
            "keyboard focus stays on the expected control"
        );
    });
}

fn dv21_form(s: &Studio) -> &BindingForm {
    let Phase::Bindings(form) = &s.picker.as_ref().expect("Properties open").phase else {
        panic!("expected typed Properties");
    };
    form
}

fn dv21_mode_copy(cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, _| {
        let tree: Value = serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
        assert!(
            tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["label"]
                    .as_str()
                    .is_some_and(|copy| copy.ends_with(text))
            }),
            "missing exact localized control suffix: {text}"
        );
    });
}

fn dv21_trim_roundtrip(cx: &mut TestAppContext, locale: Locale) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    studio.update(cx, |s, cx| {
        s.locale = locale;
        cx.notify();
    });
    let dir = tempfile::tempdir().unwrap();
    let seed = dir.path().join("seed.lwflow");
    let value = dir.path().join("value.lwflow");
    let variable = dir.path().join("variable.lwflow");
    let original = dv21_trim_fixture(&studio, cx);
    let seed_bytes = serde_json::to_vec(&original).unwrap();
    std::fs::write(&seed, &seed_bytes).unwrap();
    dv21_open_trim(cx, &seed);
    let check_stored = |cx: &mut VisualTestContext,
                        expected: &Input,
                        expected_path: &std::path::Path,
                        undo: usize| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(
                draft.path(),
                Some(expected_path.canonicalize().unwrap().as_path())
            );
            assert_eq!(draft.editor().undo_depth(), undo);
            let Some(Node::Action {
                id,
                action: Action::Catalog(node),
            }) = draft.selected_node()
            else {
                panic!("select reopened Trim with Outline");
            };
            assert_eq!(id.as_str(), "trim");
            assert_eq!(&node.bindings().inputs["text"], expected);
            assert_eq!(node.bindings().outputs["text"].as_str(), "trimmed");
        });
    };

    dv21_click(cx, "file-edit-0");
    dv21_mode_copy(cx, locale.label(Msg::EaModeValue));
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("  0017  ");
    cx.simulate_keystrokes("tab space tab");
    dv21_check_focus(&studio, cx, |s, _| {
        dv21_form(s).rows[0].variable_focus().unwrap().clone()
    });
    dv21_mode_copy(cx, locale.label(Msg::EaModeVariable));
    cx.simulate_keystrokes("space space shift-tab space shift-tab");
    dv21_check_focus(&studio, cx, |s, app| {
        dv21_form(s).rows[0].literal().unwrap().focus_handle(app)
    });
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            "  0017  "
        );
    });
    cx.simulate_keystrokes("tab space tab");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            dv21_form(s).rows[0].selected().unwrap().0.as_str(),
            "source_b"
        );
    });
    cx.simulate_keystrokes("shift-tab space tab tab enter");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());

    let expected_value = Input::Text("  0017  ".into());
    let value_wire = dv21_save_as(cx, &value);
    let mut expected_wire = original.clone();
    expected_wire["revision"] = json!(2);
    expected_wire["body"][0]["inputs"]["text"]["value"]["value"] = json!("  0017  ");
    assert_eq!(
        value_wire, expected_wire,
        "only committed Text Value is serialized"
    );
    dv21_open_trim(cx, &seed);
    check_stored(cx, &Input::Text("  0007  ".into()), &seed, 0);
    dv21_open_trim(cx, &value);
    check_stored(cx, &expected_value, &value, 0);

    dv21_click(cx, "file-edit-0");
    dv21_mode_copy(cx, locale.label(Msg::EaModeValue));
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            "  0017  "
        );
    });
    cx.simulate_keystrokes("tab space tab space space escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    check_stored(cx, &expected_value, &value, 0);

    let apply_variable = |cx: &mut VisualTestContext| {
        dv21_click(cx, "file-edit-0");
        cx.simulate_keystrokes("tab space tab space space tab tab enter");
        dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    };
    let expected_variable = Input::Variable(Id::new("source_b").unwrap());
    apply_variable(cx);
    check_stored(cx, &expected_variable, &value, 1);
    cx.simulate_keystrokes("ctrl-z");
    check_stored(cx, &expected_value, &value, 0);
    apply_variable(cx);
    let variable_wire = dv21_save_as(cx, &variable);
    expected_wire["body"][0]["inputs"]["text"] = json!({"kind":"variable","id":"source_b"});
    // Edit, Undo and edit again each advance the revision.
    expected_wire["revision"] = json!(5);
    assert_eq!(
        variable_wire, expected_wire,
        "staged literal cannot leak into the saved Variable"
    );
    dv21_open_trim(cx, &value);
    check_stored(cx, &expected_value, &value, 0);
    dv21_open_trim(cx, &variable);
    check_stored(cx, &expected_variable, &variable, 0);
    dv21_click(cx, "file-edit-0");
    dv21_mode_copy(cx, locale.label(Msg::EaModeVariable));
    dv21_mode_copy(cx, "source_b}");
    cx.simulate_keystrokes("escape");
    assert_eq!(std::fs::read(&seed).unwrap(), seed_bytes);
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(&value).unwrap()).unwrap(),
        value_wire
    );
}

#[gpui::test]
fn dv21_trim_value_and_variable_save_reopen_keyboard_en(cx: &mut TestAppContext) {
    dv21_trim_roundtrip(cx, Locale::En);
}

#[gpui::test]
fn dv21_trim_value_and_variable_save_reopen_keyboard_vi(cx: &mut TestAppContext) {
    dv21_trim_roundtrip(cx, Locale::Vi);
}

#[gpui::test]
fn dv21_trim_absent_variable_refuses_with_binding_target_unchanged(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let original = dv21_trim_fixture(&studio, cx);
    let tmp = tempfile::tempdir().unwrap();
    let seed = tmp.path().join("seed.lwflow");
    std::fs::write(&seed, serde_json::to_vec(&original).unwrap()).unwrap();
    for replace in [true, false] {
        dv21_open_trim(cx, &seed);
        dv21_click(cx, "file-edit-0");
        cx.simulate_keystrokes("tab space tab space space");
        let mut current = original.clone();
        if replace {
            current["variables"][1]["id"] = json!("source_c");
        }
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&current).unwrap()).unwrap()
        else {
            panic!("valid test-only replacement");
        };
        // Studio has no public in-modal variable removal. Simulate a changed
        // variable inventory without changing the workflow/revision/node guard.
        studio.update(cx, |s, cx| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("trim").unwrap());
            let form = dv21_form(s);
            assert!(draft.binding_target() == form.edit);
            assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "source_b");
            assert_eq!(draft.document().variables()[1].name, "Same text");
            assert_eq!(
                draft
                    .document()
                    .variables()
                    .iter()
                    .any(|v| v.id.as_str() == "source_b"),
                !replace
            );
            s.document = Document::Editable(Box::new(draft));
            cx.notify();
        });
        let before = snapshot(&studio, cx);
        cx.simulate_keystrokes("tab tab enter");
        if replace {
            assert_eq!(
                snapshot(&studio, cx),
                before,
                "no rename-by-display-name or literal fallback"
            );
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.picker.as_ref().unwrap().error,
                    Some(s.locale.label(Msg::FormStale))
                );
                assert_eq!(
                    dv21_form(s).rows[0].selected().unwrap().0.as_str(),
                    "source_b"
                );
            });
            cx.simulate_keystrokes("escape");
            dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
            assert_eq!(snapshot(&studio, cx), before);
        } else {
            studio.read_with(cx, |s, _| {
                assert!(s.picker.is_none(), "same-ID control must apply");
                let draft = s.document.editable().unwrap();
                let Some(Node::Action {
                    action: Action::Catalog(node),
                    ..
                }) = draft.selected_node()
                else {
                    panic!("expected Trim");
                };
                assert_eq!(
                    node.bindings().inputs["text"],
                    Input::Variable(Id::new("source_b").unwrap())
                );
                assert_eq!(node.bindings().outputs["text"].as_str(), "trimmed");
                assert_eq!(draft.editor().undo_depth(), before.1 + 1);
            });
        }
    }
}

fn sanitize_single_fixture(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let mut doc: Value = serde_json::from_slice(&snapshot(studio, cx).0).unwrap();
    doc["variables"] = json!([
        {"id":"source_a","name":"Same","type":"Text","scope":"input"},
        {"id":"source_b","name":"Same","type":"Text","scope":"input"},
        {"id":"not_input","name":"Same","type":"Text","scope":"local"},
        {"id":"wrong_type","name":"Same","type":"Boolean","scope":"input"},
        {"id":"result","name":"Same","type":"Text","scope":"output"}
    ]);
    doc["body"] = json!([{
        "kind":"action","id":"sanitize","action":"text.sanitize_filename","version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"  original/0007  "}}},
        "outputs":{"name":"result"}
    }]);
    doc["layout"] = json!({"positions":{}});
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!("expected editable Sanitize fixture");
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("sanitize").unwrap());
        s.document = Document::Editable(Box::new(draft));
        s.locale = Locale::Vi;
        w.focus(&s.focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("alt-3");
}

#[gpui::test]
fn r6_sanitize_single_keeps_typed_mode_drafts_and_commits_one_field(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    sanitize_single_fixture(&studio, cx);
    let before = snapshot(&studio, cx);
    let open = |cx: &mut VisualTestContext| dv21_click(cx, "file-edit-0");
    let mode = |cx: &mut VisualTestContext| dv21_click(cx, "ea-text-mode-0");
    let variable = |cx: &mut VisualTestContext| dv21_click(cx, "ea-text-variable-0");
    let apply = |cx: &mut VisualTestContext| dv21_click(cx, "commit-insert");
    let binding = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let Node::Action {
                action: Action::Catalog(node),
                ..
            } = draft.selected_node().unwrap()
            else {
                panic!("expected Sanitize action");
            };
            assert_eq!(node.bindings().outputs["name"].as_str(), "result");
            node.bindings().inputs["text"].clone()
        })
    };
    for selector in ["ea-support-authoring", "ea-support-backend"] {
        assert!(
            cx.debug_bounds(selector).is_none(),
            "EA01 disclosures unchanged"
        );
    }
    open(cx);
    dv21_mode_copy(cx, Locale::Vi.label(Msg::EaModeValue));
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("   ");
    apply(cx);
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::Vi.label(Msg::SourceRequired))
    );
    assert_eq!(snapshot(&studio, cx), before);
    cx.simulate_keystrokes("ctrl-a");
    let literal = "  cafe\u{301}/Đơn/0007  ";
    cx.simulate_input(literal);
    mode(cx);
    dv21_mode_copy(cx, Locale::Vi.label(Msg::EaModeVariable));
    studio.read_with(cx, |s, _| {
        let [row] = dv21_form(s).rows.as_slice() else {
            panic!("exact Single source");
        };
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["source_a", "source_b"]
        );
        assert!(row.selected().is_none() && row.literal().is_none());
    });
    apply(cx);
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "unselected Variable must not fall back to Value"
    );
    variable(cx);
    variable(cx);
    mode(cx);
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            literal
        );
    });
    mode(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            dv21_form(s).rows[0].selected().unwrap().0.as_str(),
            "source_b"
        );
    });
    cx.simulate_keystrokes("escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    assert_eq!(snapshot(&studio, cx), before);

    open(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(literal);
    mode(cx);
    variable(cx);
    variable(cx);
    mode(cx);
    apply(cx);
    assert_eq!(binding(cx), Input::Text(literal.into()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());

    open(cx);
    mode(cx);
    variable(cx);
    variable(cx);
    apply(cx);
    assert_eq!(binding(cx), Input::Variable(Id::new("source_b").unwrap()));
    let (wire, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 2);
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("typed authored workflow wire must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(reopened.editor().undo_depth(), 0);
    open(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            dv21_form(s).rows[0].selected().unwrap().0.as_str(),
            "source_b"
        );
    });
    cx.simulate_keystrokes("escape ctrl-z");
    assert_eq!(binding(cx), Input::Text(literal.into()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);
}

#[gpui::test]
fn r6_sanitize_does_not_extend_other_modes_or_apply_stale_source(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    sanitize_single_fixture(&studio, cx);
    let before = snapshot(&studio, cx);
    for (selector, rows) in [("file-edit-1", 1), ("edit-all-fields", 2)] {
        dv21_click(cx, selector);
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.rows.len(), rows);
            assert!(form.rows.iter().all(|row| row.text_modes.is_none()));
        });
        cx.simulate_keystrokes("escape");
        assert_eq!(snapshot(&studio, cx), before);
    }
    cx.simulate_keystrokes("a");
    cx.simulate_input("text.sanitize_filename");
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let form = dv21_form(s);
        assert_eq!(form.entry.id, "text.sanitize_filename");
        assert!(!form.editing());
        assert!(form.rows.iter().all(|row| row.text_modes.is_none()));
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), before);

    dv21_click(cx, "file-edit-0");
    dv21_click(cx, "ea-text-mode-0");
    dv21_click(cx, "ea-text-variable-0");
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        draft
            .insert(
                &draft.target_after_selection(),
                &LOG,
                "change revision only",
            )
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
        c.notify();
    });
    let stale = snapshot(&studio, cx);
    dv21_click(cx, "commit-insert");
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::Vi.label(Msg::FormStale))
    );
    assert_eq!(snapshot(&studio, cx), stale);
    cx.simulate_keystrokes("escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    assert_eq!(snapshot(&studio, cx), stale);
}

#[gpui::test]
fn r6_split_single_source_reopens_stable_id_and_preserves_delimiter_and_parts(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let mut wire: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    wire["variables"] = json!([
        {"id":"source_a","name":"Lines","type":"Text","scope":"input"},
        {"id":"source_b","name":"Lines","type":"Text","scope":"input"},
        {"id":"wrong_scope","name":"Lines","type":"Text","scope":"local"},
        {"id":"parts","name":"Parts","type":"List","scope":"output"}
    ]);
    wire["body"] = json!([{
        "kind":"action","id":"split","action":"text.split","version":1,
        "inputs":{
            "text":{"kind":"variable","id":"source_b"},
            "delimiter":{"kind":"literal","value":{"type":"Text","value":" / "}}
        },
        "outputs":{"parts":"parts"}
    }]);
    wire["layout"] = json!({"positions":{}});
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("expected editable Split fixture");
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("split").unwrap());
        s.document = Document::Editable(Box::new(draft));
        s.locale = Locale::En;
        w.focus(&s.focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("alt-3");
    let before = snapshot(&studio, cx);
    for selector in ["file-edit-1", "file-edit-2", "edit-all-fields"] {
        dv21_click(cx, selector);
        studio.read_with(cx, |s, _| {
            assert!(dv21_form(s).rows.iter().all(|row| row.text_modes.is_none()));
        });
        cx.simulate_keystrokes("escape");
    }
    assert_eq!(snapshot(&studio, cx), before);
    dv21_click(cx, "file-edit-1");
    cx.simulate_keystrokes("ctrl-a backspace");
    dv21_click(cx, "commit-insert");
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::En.label(Msg::SplitDelimiterRequired))
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "empty delimiter cannot alter the wire"
    );
    let open_source = |cx: &mut VisualTestContext| dv21_click(cx, "file-edit-0");
    let original_reference = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let [row] = dv21_form(s).rows.as_slice() else {
                panic!("exact Single source");
            };
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["source_a", "source_b"]
            );
            assert_eq!(row.selected().unwrap().0.as_str(), "source_b");
            assert!(row.literal().is_none());
        });
    };
    open_source(cx);
    original_reference(cx);
    dv21_mode_copy(cx, Locale::En.label(Msg::EaModeVariable));
    dv21_click(cx, "ea-text-mode-0");
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            ""
        );
    });
    // Empty Text is allowed as Split source, unlike an empty delimiter.
    dv21_click(cx, "commit-insert");
    let (bytes, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    let mut expected: Value = serde_json::from_slice(&before.0).unwrap();
    expected["revision"] = json!(expected["revision"].as_u64().unwrap() + 1);
    expected["body"][0]["inputs"]["text"] =
        json!({"kind":"literal","value":{"type":"Text","value":""}});
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("typed Split workflow wire must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    cx.simulate_keystrokes("ctrl-z");
    let (undone, undo_depth, _) = snapshot(&studio, cx);
    assert_eq!(undo_depth, before.1);
    assert_eq!(
        serde_json::from_slice::<Value>(&undone).unwrap()["body"],
        serde_json::from_slice::<Value>(&before.0).unwrap()["body"]
    );

    open_source(cx);
    original_reference(cx);
    dv21_click(cx, "ea-text-mode-0");
    cx.simulate_keystrokes("shift-tab");
    let staged = "  cafe\u{301} / Đơn/0007  ";
    cx.simulate_input(staged);
    dv21_click(cx, "ea-text-mode-0");
    original_reference(cx);
    dv21_click(cx, "ea-text-mode-0");
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            staged
        );
    });
    cx.simulate_keystrokes("escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    assert_eq!(snapshot(&studio, cx).0, undone);
}

#[gpui::test]
fn replace_edit_all_reports_wire_capacity_and_keeps_retryable_draft(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let (studio, cx) = setup(cx);
    let long = format!("result_{}", "x".repeat(74));
    for (locale, expected) in [
        (
            Locale::En,
            "This edit would exceed the workflow size limit. Remove some content and try again.",
        ),
        (
            Locale::Vi,
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        ),
    ] {
        let mut wire = json!({
            "schema_version":1,"workflow_id":"replace_edit_all","name":"Synthetic Replace",
            "revision":7,"resources":[],"subflows":[],
            "layout":{"positions":{},"groups":[{"id":"hidden_padding","name":"p","members":[]}]},
            "variables":[
                {"id":"dest","name":"Result","type":"Text","scope":"local"},
                {"id":long,"name":"Result","type":"Text","scope":"output"}
            ],
            "body":[{
                "kind":"action","id":"replace","action":"text.replace","version":1,
                "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":"  Đơn 0007  "}},
                    "from":{"kind":"literal","value":{"type":"Text","value":"00"}},
                    "to":{"kind":"literal","value":{"type":"Text","value":""}}
                },
                "outputs":{"text":"dest"}
            }]
        });
        let editable = |value: &Value| {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(value).unwrap()).unwrap()
            else {
                panic!("synthetic Replace fixture must reopen as editable");
            };
            workflow
        };
        // The encoder can fall back from pretty to compact JSON before
        // rejecting an edit. Calibrate against the compact frame plus newline.
        let compact: Value = serde_json::from_slice(&editable(&wire).to_bytes().unwrap()).unwrap();
        let framing = serde_json::to_vec(&compact).unwrap().len() - 1;
        wire["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - framing - 2));
        let workflow = editable(&wire);
        assert_eq!(workflow.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES - 1);
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("replace").unwrap());
            s.replace_document(
                Document::Editable(Box::new(draft)),
                "Synthetic Replace",
                w,
                c,
            );
            w.focus(&s.focus, c);
            c.notify();
        });
        cx.simulate_keystrokes("alt-3");
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        let selected = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let form = dv21_form(s);
                assert!(form.editing() && form.rows.len() == 4);
                let row = &form.rows[3];
                assert_eq!(
                    (&row.field.role, row.field.key),
                    (&lensweft_catalog::Role::Output, "text")
                );
                row.selected().map(|(id, _)| id.as_str().to_owned())
            })
        };
        let open_and_stage = |cx: &mut VisualTestContext| {
            dv21_click(cx, "edit-all-fields");
            assert_eq!(selected(cx).as_deref(), Some("dest"));
            studio.update_in(cx, |s, w, c| {
                let form = dv21_form(s);
                w.focus(&form.rows[3].focus, c);
                form.reveal_focus(w, c);
                c.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
            assert_eq!(selected(cx).as_deref(), Some(long.as_str()));
        };
        open_and_stage(cx);
        dv21_click(cx, "commit-insert");
        assert!(
            snapshot(&studio, cx) == before,
            "the document and Undo must remain unchanged"
        );
        assert_eq!(selected(cx).as_deref(), Some(long.as_str()));
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(expected),
            "the actual over-budget Replace Edit All is not stale"
        );

        // Recover without changing the form or creating an Undo entry.
        studio.update_in(cx, |s, w, c| {
            let form = dv21_form(s);
            w.focus(&form.rows[3].focus, c);
            form.reveal_focus(w, c);
            c.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("space space");
        assert_eq!(selected(cx).as_deref(), Some("dest"));
        dv21_click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert!(
            snapshot(&studio, cx) == before,
            "the document and Undo must remain unchanged"
        );

        open_and_stage(cx);
        studio.update(cx, |s, c| {
            s.document.editable_mut().unwrap().selected = None;
            c.notify();
        });
        dv21_click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::FormStale))
        );
        cx.simulate_keystrokes("escape");
        assert_eq!(snapshot(&studio, cx), (before.0, before.1, None));
    }
}

#[gpui::test]
fn replace_single_capacity_keeps_value_and_reference_drafts(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let (studio, cx) = setup(cx);
    let long = format!("input_{}", "x".repeat(84));
    let literal = "  Đ ";
    for (locale, expected) in [
        (
            Locale::En,
            "This edit would exceed the workflow size limit. Remove some content and try again.",
        ),
        (
            Locale::Vi,
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        ),
    ] {
        let mut wire = json!({
            "schema_version":1,"workflow_id":"replace_single","name":"Synthetic Replace Single",
            "revision":7,"resources":[],"subflows":[],
            "layout":{"positions":{},"groups":[{"id":"hidden_padding","name":"p","members":[]}]},
            "variables":[
                {"id":long,"name":"Same","type":"Text","scope":"input"},
                {"id":"not_input","name":"Same","type":"Text","scope":"output"},
                {"id":"dest","name":"Result","type":"Text","scope":"local"}
            ],
            "body":[{
                "kind":"action","id":"replace","action":"text.replace","version":1,
                "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":literal}},
                    "from":{"kind":"literal","value":{"type":"Text","value":"00"}},
                    "to":{"kind":"literal","value":{"type":"Text","value":""}}
                },
                "outputs":{"text":"dest"}
            }]
        });
        let editable = |value: &Value| {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(value).unwrap()).unwrap()
            else {
                panic!("synthetic Replace fixture must reopen as editable");
            };
            workflow
        };
        let compact: Value = serde_json::from_slice(&editable(&wire).to_bytes().unwrap()).unwrap();
        let framing = serde_json::to_vec(&compact).unwrap().len() - 1;
        wire["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - framing - 2));
        let workflow = editable(&wire);
        assert_eq!(workflow.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES - 1);
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("replace").unwrap());
            s.replace_document(
                Document::Editable(Box::new(draft)),
                "Synthetic Replace",
                w,
                c,
            );
            w.focus(&s.focus, c);
        });
        cx.simulate_keystrokes("alt-3");
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        let open_reference = |cx: &mut VisualTestContext| {
            dv21_click(cx, "file-edit-0");
            studio.read_with(cx, |s, c| {
                let form = dv21_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("expected one directed Replace input");
                };
                assert!(form.editing());
                assert_eq!(
                    (&row.field.role, row.field.key),
                    (&lensweft_catalog::Role::Input, "text")
                );
                assert_eq!(row.literal().unwrap().read(c).value(), literal);
                assert_eq!(row.choices.len(), 1);
                assert_eq!(row.choices[0].0.as_str(), long.as_str());
            });
            cx.simulate_keystrokes("tab space tab space");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let row = &dv21_form(s).rows[0];
                assert!(row.literal().is_none());
                assert_eq!(row.selected().unwrap().0.as_str(), long.as_str());
            });
        };

        open_reference(cx);
        dv21_click(cx, "commit-insert");
        assert!(
            snapshot(&studio, cx) == before,
            "capacity must not alter wire or Undo"
        );
        studio.read_with(cx, |s, _| {
            assert_eq!(
                dv21_form(s).rows[0].selected().unwrap().0.as_str(),
                long.as_str()
            );
            assert_eq!(s.picker.as_ref().unwrap().error, Some(expected));
        });

        dv21_click(cx, "ea-text-mode-0");
        studio.read_with(cx, |s, c| {
            assert_eq!(
                dv21_form(s).rows[0].literal().unwrap().read(c).value(),
                literal
            );
        });
        dv21_click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert!(
            snapshot(&studio, cx) == before,
            "unchanged Value is a no-op"
        );

        open_reference(cx);
        studio.update(cx, |s, c| {
            s.document.editable_mut().unwrap().selected = None;
            c.notify();
        });
        dv21_click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::FormStale))
        );
        cx.simulate_keystrokes("escape");
        assert!(snapshot(&studio, cx) == (before.0, before.1, None));
    }
}

#[gpui::test]
fn replace_insert_capacity_keeps_existing_destination_and_staged_text(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let (studio, cx) = setup(cx);
    let literal = "  Đơn 0007  ";
    for (locale, expected) in [
        (
            Locale::En,
            "This edit would exceed the workflow size limit. Remove some content and try again.",
        ),
        (
            Locale::Vi,
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        ),
    ] {
        let wire = json!({
            "schema_version":1,"workflow_id":"replace_insert","name":"Synthetic Replace Insert",
            "revision":7,"resources":[],"subflows":[],
            "layout":{"positions":{},"groups":[{"id":"hidden_padding","name":"p","members":[]}]},
            "variables":[{"id":"dest","name":"Result","type":"Text","scope":"local"}],
            "body":[]
        });
        let editable = |value: &Value| {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(value).unwrap()).unwrap()
            else {
                panic!("synthetic Replace fixture must reopen as editable");
            };
            workflow
        };
        let mut full = wire.clone();
        let compact: Value = serde_json::from_slice(&editable(&wire).to_bytes().unwrap()).unwrap();
        let framing = serde_json::to_vec(&compact).unwrap().len() - 1;
        full["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - framing - 2));
        assert_eq!(
            editable(&full).to_bytes().unwrap().len(),
            MAX_WORKFLOW_BYTES - 1
        );

        let load = |cx: &mut VisualTestContext, value: &Value| {
            let workflow = editable(value);
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "Replace",
                    w,
                    c,
                );
                w.focus(&s.search_trigger, c);
            });
            cx.run_until_parked();
        };
        let stage = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("a");
            cx.simulate_input("text.replace");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let form = dv21_form(s);
                assert!(!form.editing() && !form.entry.factory_insert_only());
                assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
                assert_eq!(form.rows.len(), 4);
            });
            cx.simulate_input(literal);
            cx.simulate_keystrokes("tab");
            cx.simulate_input("00");
            cx.simulate_keystrokes("tab tab space");
            cx.run_until_parked();
            studio.read_with(cx, |s, c| {
                let row = &dv21_form(s).rows[3];
                assert_eq!(row.selected().unwrap().0.as_str(), "dest");
                assert!(row.active_local().is_none());
                assert_eq!(
                    dv21_form(s).rows[0].literal().unwrap().read(c).value(),
                    literal
                );
                assert_eq!(dv21_form(s).rows[2].literal().unwrap().read(c).value(), "");
            });
        };
        load(cx, &full);
        let before = snapshot(&studio, cx);
        stage(cx);
        dv21_click(cx, "commit-insert");
        assert!(
            snapshot(&studio, cx) == before,
            "capacity must not alter wire or Undo"
        );
        studio.read_with(cx, |s, c| {
            let form = dv21_form(s);
            assert_eq!(form.rows[0].literal().unwrap().read(c).value(), literal);
            assert_eq!(form.rows[3].selected().unwrap().0.as_str(), "dest");
            assert!(form.rows[3].active_local().is_none());
            assert_eq!(s.picker.as_ref().unwrap().error, Some(expected));
        });

        // Keep the painted picker but advance the actual document revision.
        let mut changed = full.clone();
        changed["revision"] = json!(8);
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(editable(&changed))));
            c.notify();
        });
        let stale = snapshot(&studio, cx);
        dv21_click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::FormStale))
        );
        assert!(
            snapshot(&studio, cx) == stale,
            "stale Insert must not alter the revised draft"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        load(cx, &wire);
        let ordinary = snapshot(&studio, cx);
        stage(cx);
        dv21_click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        let (bytes, depth, _) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        let node = &doc["body"][0];
        assert_eq!(node["action"], "text.replace");
        assert_eq!(node["inputs"]["text"]["value"]["value"], literal);
        assert_eq!(node["inputs"]["to"]["value"]["value"], "");
        assert_eq!(node["outputs"]["text"], "dest");
        assert_eq!(doc["variables"], wire["variables"]);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (bytes, depth, _) = snapshot(&studio, cx);
        let undone: Value = serde_json::from_slice(&bytes).unwrap();
        let mut original: Value = serde_json::from_slice(&ordinary.0).unwrap();
        original["revision"] = undone["revision"].clone();
        assert_eq!(undone, original);
        assert_eq!(depth, 0);
    }
}
