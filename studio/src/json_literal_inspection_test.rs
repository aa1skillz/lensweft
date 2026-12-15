//! The passive Inspector receives actual saved/editor-admitted draft data,
//! never execution output. JSON insertion/editing is not enabled by this test.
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
