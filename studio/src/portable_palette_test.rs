use super::*;
use gpui::TestAppContext;

#[gpui::test]
fn portable_text_runs_only_on_explicit_command_and_leaves_draft_unchanged(cx: &mut TestAppContext) {
    cx.update(|cx| {
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(960.), px(660.)));
    // The ordinary multi-step Intake draft cannot offer the command.
    cx.simulate_keystrokes("ctrl-k p o r t a b l e");
    cx.update(|_, app| {
        let s = studio.read(app);
        assert!(s.palette.is_some());
        assert_ne!(
            s.status_text().as_ref(),
            Locale::En.label(Msg::PortableTextComplete)
        );
    });
    cx.simulate_keystrokes("enter");
    assert!(studio.read_with(cx, |s, _| s.palette.is_some()));
    cx.simulate_keystrokes("escape");

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("portable.lwflow");
    let literal = include_bytes!("../samples/test-portable-text.lwflow");
    std::fs::write(&path, literal).unwrap();
    let original = studio.update_in(cx, |s, window, cx| {
        s.load_fixture(path.clone(), window, cx);
        window.focus(&s.search_trigger, cx);
        let draft = s.document.editable().unwrap();
        assert!(!draft.is_dirty());
        (draft.portable_test_wire().unwrap(), draft.selected.clone())
    });
    cx.simulate_keystrokes("ctrl-k p o r t a b l e enter");
    cx.update(|window, app| {
        let s = studio.read(app);
        assert!(s.palette.is_none() && s.test_panel.is_none());
        assert_eq!(
            s.status_text().as_ref(),
            Locale::En.label(Msg::PortableTextComplete)
        );
        assert!(s.search_trigger.is_focused(window));
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.portable_test_wire().unwrap(), original.0);
        assert_eq!(draft.selected, original.1);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(!draft.is_dirty());
    });
    studio.update(cx, |s, cx| {
        s.locale = Locale::Vi;
        assert_eq!(
            s.status_text().as_ref(),
            Locale::Vi.label(Msg::PortableTextComplete)
        );
        cx.notify();
    });
    assert_eq!(std::fs::read(path).unwrap(), literal);
}
