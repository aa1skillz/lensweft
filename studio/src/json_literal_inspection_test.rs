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
    cx.simulate_resize(size(px(1320.), px(820.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.load_file(path.clone(), w, c);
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
        assert_eq!(status(s), Assessment::Invalid);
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
        s.load_file(path.clone(), w, c);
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
    cx.simulate_resize(size(px(1320.), px(820.)));
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        c.notify();
    });
    let select_parse = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_keystrokes("alt-o home enter alt-3");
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
        s.load_file(other.clone(), w, c);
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
