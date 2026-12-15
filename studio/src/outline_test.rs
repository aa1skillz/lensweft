use super::*;
use gpui::{TestAppContext, px, size};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

#[gpui::test]
fn outline_keyboard_enters_nested_picker_and_preserves_history_on_cancel(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    for (width, view) in [(640., "alt-3"), (1320., "alt-2")] {
        cx.simulate_resize(size(px(width), px(500.)));
        cx.simulate_keystrokes(view);
        let before = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.document().clone(),
                d.selected.clone(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
            )
        });
        cx.simulate_keystrokes("alt-o home down down end");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "review");
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(d.selected, before.1);
            assert_eq!(d.document(), &before.0);
            assert_eq!(d.editor().history_state(), before.2);
        });
        cx.simulate_keystrokes("a");
        studio.read_with(cx, |s, _| {
            let picker = s.picker.as_ref().unwrap();
            assert_eq!(picker.target.key(), "insert/intake_valid/else/review");
            assert_eq!(s.workbench.drawer, None);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.picker.is_none());
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "review");
            assert_eq!(d.document(), &before.0);
            assert_eq!(d.editor().history_state(), before.2);
            // Alt+2 may have saved an orientation preference to this draft,
            // so assert the actual before/after dirty state, not clean.
            assert_eq!(d.is_dirty(), before.3);
            assert_eq!(d.editor().undo_depth(), before.4);
            assert!(
                s.canvas_controls.borrow()["node-review"]
                    .focus
                    .is_focused(w)
            );
        });
    }
}

#[gpui::test]
fn outline_selects_and_scrolls_same_id_then_inserts_saves_and_undoes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deep.lwflow");
    let copy = dir.path().join("edited.lwflow");
    let node = |id: &str| Node::Action {
        id: Id::new(id).unwrap(),
        action: Action::Log {
            message: "Repeated label".into(),
        },
    };
    let roots = vec![
        node("start"),
        Node::If {
            id: Id::new("guard").unwrap(),
            condition: true,
            then_body: (0..24).map(|i| node(&format!("then-{i}"))).collect(),
            else_body: (0..24).map(|i| node(&format!("else-{i}"))).collect(),
        },
    ];
    let doc = WorkflowDocument::new(Id::new("outline-test").unwrap(), 0, roots).unwrap();
    WorkflowDraft::new("Outline fixture", EditorSession::new(doc.clone()))
        .save_as(&path)
        .unwrap();
    let original = std::fs::read(&path).unwrap();
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(490.)));
    studio.update_in(cx, |s, w, c| s.load_file(path.clone(), w, c));
    cx.simulate_keystrokes("alt-3 alt-o end");
    cx.run_until_parked();
    let list = cx.debug_bounds("outline-scroll").unwrap();
    let active = cx.debug_bounds("outline-else-23").unwrap();
    assert!(list.contains(&active.center()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert_eq!(d.selected.as_ref().unwrap().as_str(), "else-23");
        assert_eq!(d.document(), &doc);
        let controls = s.canvas_controls.borrow();
        let node = &controls["node-else-23"];
        assert!(node.focus.is_focused(w));
        assert!(
            s.scroll.bounds().contains(&node.bounds.get().center()),
            "selected row {:?}, viewport {:?}, offset {:?}",
            node.bounds.get(),
            s.scroll.bounds(),
            s.scroll.offset()
        );
    });
    cx.simulate_keystrokes("a enter z enter");
    let amended = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.editor().undo_depth(), 1);
        let Node::If { then_body, else_body, .. } = &d.document().body()[1] else { panic!() };
        assert_eq!(then_body.len(), 24);
        assert_eq!(else_body.len(), 25);
        assert_eq!(else_body[23].id().as_str(), "else-23");
        assert!(matches!(&else_body[24], Node::Action { action: Action::Log { message }, .. } if message == "z"));
        d.document().clone()
    });
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    cx.run_until_parked();
    let reopened = Document::open(copy).unwrap();
    assert_eq!(reopened.editable().unwrap().document(), &amended);
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().body(), doc.body());
        assert_eq!(d.document().revision(), amended.revision() + 1);
        assert!(!d.editor().can_undo());
    });
    assert_eq!(std::fs::read(path).unwrap(), original);
}
