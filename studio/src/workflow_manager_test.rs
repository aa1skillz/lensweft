// GPUI supplies the window and the dialogs. The editor, file bytes, Save As
// path, and failures reopening missing or malformed files are real.
use super::*;
use crate::catalog::Locale;
use gpui::{Entity, TestAppContext, VisualTestContext, size};
use std::fs;

fn workspace(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    (studio, cx)
}

fn manager(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("workspace.manager");
    cx.simulate_keystrokes("enter");
    assert!(cx.debug_bounds("workspace-dialog").is_some());
}

#[gpui::test]
fn manager_file_and_palette_return_to_caller_and_stage_preferences(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    for locale in [Locale::En, Locale::Vi] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(false, c);
            c.notify();
        });
        cx.run_until_parked();
        cx.update(|w, c| w.focus(&studio.read(c).file_trigger.clone(), c));
        cx.simulate_keystrokes("enter home down down enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert!(state.controls[0].is_focused(w));
            assert_eq!(state.rows[2].label, locale.label(Msg::NavTemplates));
        });
        cx.simulate_keystrokes("shift-tab enter");
        cx.update(|w, c| assert!(studio.read(c).file_trigger.is_focused(w)));
        for apply in [false, true] {
            manager(cx);
            cx.simulate_keystrokes("tab tab tab enter");
            assert!(cx.debug_bounds("appearance-dialog").is_some());
            if locale == Locale::Vi {
                cx.simulate_keystrokes("shift-tab");
            }
            cx.simulate_keystrokes("tab tab tab space tab tab tab tab");
            studio.read_with(cx, |s, _| assert!(!s.dark));
            cx.simulate_keystrokes(if apply { "enter" } else { "escape" });
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
                assert_eq!((s.locale, s.dark), (locale, apply));
                assert!(!s.document.editable().unwrap().is_dirty());
            });
        }
    }
}

#[gpui::test]
fn templates_cancel_retains_history_and_save_as_enters_session_switcher(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("review.lwflow");
    let (studio, cx) = workspace(cx);
    cx.simulate_keystrokes("a enter x enter");
    let edited = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.is_dirty() && draft.editor().can_undo());
        draft.document().clone()
    });
    for answer in ["Cancel", "Discard"] {
        manager(cx);
        cx.simulate_keystrokes("tab tab enter");
        let review = cx.debug_bounds("workspace-row-1").unwrap();
        cx.simulate_click(review.center(), Default::default());
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.path().is_none() && draft.is_dirty());
            if answer == "Cancel" {
                assert!(draft.editor().can_undo());
                assert_eq!(draft.document(), &edited);
            } else {
                let expected = Example::Review.draft().unwrap();
                assert_eq!(draft.document(), expected.editor().document());
                assert_eq!(s.document.title(), expected.name());
                assert!(!draft.editor().can_undo());
            }
        });
    }
    cx.simulate_keystrokes("ctrl-s");
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    let saved = fs::read(&path).unwrap();
    studio.read_with(cx, |s, _| {
        assert_eq!(s.recent_workflows.as_slice(), std::slice::from_ref(&path));
        assert!(!s.document.editable().unwrap().is_dirty());
    });
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("workspace.templates");
    cx.simulate_keystrokes("enter enter");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.document().body().is_empty() && draft.path().is_none() && draft.is_dirty());
    });
    manager(cx);
    cx.simulate_keystrokes("tab tab tab tab enter");
    cx.simulate_prompt_answer("Discard");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.path(), Some(path.as_path()));
        assert!(!s.document.editable().unwrap().is_dirty());
        assert_eq!(s.recent_workflows.len(), 1);
    });
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[gpui::test]
fn recent_files_are_bounded_and_revalidated_before_replacing_a_draft(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    let dir = tempfile::tempdir().unwrap();
    for i in 0..RECENT_LIMIT + 1 {
        let path = dir.path().join(format!("{i}.lwflow"));
        Draft::sample().save_as(&path).unwrap();
        cx.update(|w, c| studio.update(c, |s, c| s.load_file(path, w, c)));
    }
    let recent = studio.read_with(cx, |s, _| {
        assert_eq!(s.recent_workflows.len(), RECENT_LIMIT);
        assert_eq!(s.document.path(), Some(s.recent_workflows[0].as_path()));
        s.recent_workflows[1].clone()
    });
    cx.simulate_keystrokes("a enter x enter");
    let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
    for missing in [false, true] {
        manager(cx);
        if missing {
            fs::remove_file(&recent).unwrap();
        } else {
            fs::write(&recent, b"not a workflow").unwrap();
        }
        cx.simulate_keystrokes("tab tab tab tab enter");
        cx.simulate_prompt_answer("Discard");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.error && !s.file_busy && draft.is_dirty() && draft.editor().can_undo());
            assert_eq!(draft.document(), &before);
            assert_eq!(s.recent_workflows[1], recent);
        });
    }
}
