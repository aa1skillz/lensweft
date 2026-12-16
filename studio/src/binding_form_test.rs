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
    // CSV still has no way to create a DataTable from the insertion form.
    cx.simulate_keystrokes("a c s v enter x enter");
    cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        assert_eq!(picker.error, Some("Thiếu biến DataTable có thể ghi"));
        let input = picker.phase.focus_handle(app);
        assert!(input.is_rendered(w) && input.is_focused(w));
    });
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
    // Tab through all available results. The sixth and seventh share a group.
    cx.simulate_keystrokes("a tab tab tab tab tab tab tab tab tab");
    cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        assert!(picker.results[&("text.sanitize_filename", 1)].is_focused(w));
        let scroll = &picker.results_scroll;
        let row = scroll.bounds_for_item(12).unwrap();
        assert!(row.top() + scroll.offset().y >= scroll.bounds().top());
        assert!(row.bottom() + scroll.offset().y <= scroll.bounds().bottom());
    });
    cx.simulate_keystrokes(
        "shift-tab enter tab space tab space tab x tab tab tab tab space space tab tab enter",
    );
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
