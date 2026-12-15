use super::*;
use gpui::TestAppContext;
use lensweft_editor::Id;

#[gpui::test]
fn data_lens_follows_reopened_bindings_without_editing_them(cx: &mut TestAppContext) {
    cx.update(|cx| {
        super::super::bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1320.), px(820.)));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("authored.lwflow");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/typed-provenance.lwflow");
    std::fs::copy(sample, &path).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.load_file(path.clone(), w, c);
        s.document.editable_mut().unwrap().selected = Some(Id::new("replace").unwrap());
        w.focus(&s.file_focus[1], c);
        c.notify();
    });
    // Make a real edit in the literal Find field, save, then reopen from disk.
    cx.simulate_keystrokes("enter ctrl-a z enter");
    let wire = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.is_dirty());
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.workflow_bytes()
    });
    cx.simulate_keystrokes("ctrl-s");
    studio.update_in(cx, |s, w, c| {
        assert!(!s.document.editable().unwrap().is_dirty());
        s.load_file(path.clone(), w, c);
        s.document.editable_mut().unwrap().selected = Some(Id::new("replace").unwrap());
        w.focus(&s.edit_all_focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("tab enter");
    studio.read_with(cx, |s, _| {
        let panel = s.binding_lens.as_ref().unwrap();
        assert_eq!(panel.declaration, "Result · src");
        assert_eq!(panel.lens.total, 3);
    });
    cx.simulate_keystrokes("f5 ctrl-z tab shift-tab escape");
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.binding_lens.is_none() && s.test_panel.is_none());
        assert!(s.lens_focus[0].is_focused(w));
    });
    // Skip both literal fields. The output and the input have the same key.
    cx.simulate_keystrokes("tab space");
    studio.read_with(cx, |s, _| {
        let panel = s.binding_lens.as_ref().unwrap();
        assert_eq!(panel.declaration, "Result · dest");
        assert_eq!(panel.lens.field_index, 3);
        assert_eq!(panel.lens.total, 2);
    });
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("end enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.binding_lens.is_none() && s.file_focus[1].is_focused(w));
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "sanitize");
        assert_eq!(draft.workflow_bytes(), wire);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(!draft.is_dirty());
    });
    assert_eq!(std::fs::read(path).unwrap(), wire);
}
