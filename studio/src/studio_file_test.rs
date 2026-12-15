// GPUI simulates dialogs. The workflow and temporary filesystem are real.
use super::{Studio, bind_keys};
use crate::model::{Document, Draft};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use std::fs;

fn edited_studio(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_keystrokes("a enter x enter");
    studio.read_with(cx, |state, _| {
        let draft = state.document.editable().unwrap();
        assert!(draft.is_dirty() && draft.editor().can_undo());
        assert_eq!(draft.document().revision(), 1);
    });
    (studio, cx)
}

#[gpui::test]
fn undo_to_saved_point_closes_without_discard(cx: &mut TestAppContext) {
    let (studio, cx) = edited_studio(cx);
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |state, _| {
        let draft = state.document.editable().unwrap();
        assert_eq!(draft.document().body(), Draft::sample().document().body());
        assert_eq!(draft.document().revision(), 2);
        assert!(!draft.editor().can_undo());
        assert!(!draft.is_dirty());
    });
    assert!(cx.simulate_close());
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn dirty_close_allows_cancel_or_discard_without_stacking_prompts(cx: &mut TestAppContext) {
    let (studio, cx) = edited_studio(cx);
    assert!(!cx.simulate_close());
    assert!(cx.pending_prompt().unwrap().0.starts_with("Close Studio"));
    assert!(studio.read_with(cx, |state, _| state.file_busy));
    assert!(!cx.simulate_close());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert!(!cx.has_pending_prompt());
    studio.read_with(cx, |state, _| {
        assert!(!state.file_busy);
        assert!(state.document.editable().unwrap().is_dirty());
    });
    assert!(!cx.simulate_close());
    cx.simulate_prompt_answer("Discard");
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}

#[gpui::test]
fn save_as_cancel_occupied_and_success(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let occupied = dir.path().join("occupied.lwflow");
    let saved = dir.path().join("saved.lwflow");
    // Keep the dialog path raw, including any Windows short-name alias.
    let expected = fs::canonicalize(dir.path()).unwrap().join("saved.lwflow");
    fs::write(&occupied, b"keep").unwrap();
    let (studio, cx) = edited_studio(cx);
    let edited = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
    for path in [None, Some(occupied.clone()), Some(saved.clone())] {
        if path.is_none() {
            cx.update(|w, c| w.focus(&studio.read(c).file_trigger.clone(), c));
            cx.simulate_keystrokes("enter end enter");
        } else {
            cx.simulate_keystrokes("ctrl-shift-s");
        }
        assert!(cx.did_prompt_for_new_path());
        assert!(!cx.simulate_close());
        assert!(!cx.has_pending_prompt());
        cx.simulate_new_path_selection(|_| path.clone());
        cx.run_until_parked();
        assert_eq!(fs::read(&occupied).unwrap(), b"keep");
        let success = path.as_ref() == Some(&saved);
        studio.read_with(cx, |state, _| {
            assert!(!state.file_busy);
            assert_eq!(state.error, path.as_ref() == Some(&occupied));
            let draft = state.document.editable().unwrap();
            assert_eq!(draft.document(), &edited);
            assert!(draft.editor().can_undo());
            assert_eq!(draft.is_dirty(), !success);
            assert_eq!(draft.path(), success.then_some(expected.as_path()));
        });
        assert_eq!(saved.exists(), success);
    }
    let reopened = Document::open(saved).unwrap();
    assert_eq!(reopened.editable().unwrap().document(), &edited);
    assert!(cx.simulate_close());
}

#[gpui::test]
fn cancel_open_keeps_dirty_document_and_history(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.lwflow");
    Draft::sample().save_as(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let (studio, cx) = edited_studio(cx);
    let before = studio.read_with(cx, |state, _| {
        let draft = state.document.editable().unwrap();
        (draft.document().clone(), draft.selected.clone())
    });
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    assert!(
        cx.pending_prompt()
            .unwrap()
            .0
            .starts_with("Open another workflow")
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    studio.read_with(cx, |state, _| {
        assert!(!state.file_busy);
        let draft = state.document.editable().unwrap();
        assert_eq!(draft.document(), &before.0);
        assert_eq!(draft.selected, before.1);
        assert!(draft.path().is_none() && draft.is_dirty() && draft.editor().can_undo());
    });
    assert_eq!(fs::read(path).unwrap(), bytes);
    for viewport in [size(px(640.), px(430.)), size(px(1366.), px(768.))] {
        cx.simulate_resize(viewport);
        cx.run_until_parked();
        cx.update(|window, _| assert_eq!(window.viewport_size(), viewport));
    }
}

#[gpui::test]
fn structural_save_reopen_and_divergent_undo(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("structural.lwflow");
    let (studio, cx) = edited_studio(cx);
    cx.simulate_keystrokes("alt-up ctrl-shift-s");
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    let saved = Document::open(path.clone()).unwrap();
    let saved = saved.editable().unwrap();
    assert_eq!(saved.document().body()[0].id().as_str(), "log_0");
    assert!(!saved.editor().can_undo() && !saved.is_dirty());
    cx.simulate_keystrokes("alt-3 delete alt-1 ctrl-z");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().body(), saved.document().body());
        assert_eq!(d.document().revision(), 4);
        assert!(!d.is_dirty());
    });
    cx.simulate_keystrokes("ctrl-z delete");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.is_dirty());
        assert_eq!(d.editor().undo_depth(), 2);
    });
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    let reopened = Document::open(path).unwrap();
    let d = reopened.editable().unwrap();
    assert_eq!(d.document().body().len(), 2);
    assert!(!d.is_dirty() && !d.editor().can_undo());
}

#[gpui::test]
fn open_save_and_continue_keeps_the_edited_document_when_disk_file_changes(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("current.lwflow");
    let other = dir.path().join("target.lwflow");
    let recovered = dir.path().join("recovered.lwflow");
    Draft::sample().save_as(&other).unwrap();
    let (studio, cx) = edited_studio(cx);
    cx.simulate_keystrokes("ctrl-shift-s");
    cx.simulate_new_path_selection(|_| Some(current.clone()));
    cx.run_until_parked();
    cx.simulate_keystrokes("a enter y enter");
    let authored = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.is_dirty());
        d.document().clone()
    });

    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    let mut external = fs::read(&current).unwrap();
    external.extend_from_slice(b"\n ");
    fs::write(&current, &external).unwrap();
    cx.simulate_prompt_answer("Save and continue");
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path());
    assert!(cx.pending_prompt().is_none());
    assert_eq!(fs::read(&current).unwrap(), external);
    studio.read_with(cx, |s, _| {
        assert!(s.error && !s.file_busy);
        let d = s.document.editable().unwrap();
        assert_eq!(d.document(), &authored);
        assert!(d.is_dirty() && d.editor().can_undo());
        assert_eq!(d.path(), Some(current.canonicalize().unwrap().as_path()));
        assert!(!s.recent_workflows.contains(&other.canonicalize().unwrap()));
    });

    // The own-file recovery path works without overwriting the changed one.
    cx.simulate_keystrokes("ctrl-shift-s");
    cx.simulate_new_path_selection(|_| Some(recovered.clone()));
    cx.run_until_parked();
    cx.simulate_keystrokes("a enter z enter");
    let revised = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.is_dirty());
        d.document().clone()
    });
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Save and continue");
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path());
    assert_eq!(fs::read(&current).unwrap(), external);
    let recovery = Document::open(recovered.clone()).unwrap();
    assert_eq!(recovery.editable().unwrap().document(), &revised);
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.path(), Some(other.canonicalize().unwrap().as_path()));
        assert!(!d.is_dirty() && !d.editor().can_undo());
        assert!(!s.error && !s.file_busy);
        assert_eq!(
            s.recent_workflows[..2],
            [
                other.canonicalize().unwrap(),
                recovered.canonicalize().unwrap()
            ]
        );
    });
}

#[gpui::test]
fn stale_save_as_reply_cannot_save_or_replace_a_new_document_instance(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let next = dir.path().join("pending-open.lwflow");
    let absent = dir.path().join("should-not-write.lwflow");
    Draft::sample().save_as(&next).unwrap();
    let (studio, cx) = edited_studio(cx);
    let original = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![next.clone()]));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Save and continue");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());

    // Stand in for an already-dispatched workspace handoff with the same
    // workflow ID and revision. The old dialog must not follow equal bytes.
    studio.update_in(cx, |s, w, c| {
        let editor = lensweft_editor::EditorSession::new(original.clone());
        let replacement = Draft::from_template(lensweft_editor::workflow::WorkflowDraft::new(
            "Replacement",
            editor,
        ));
        assert!(s.file_busy);
        s.replace_document(
            Document::Editable(Box::new(replacement)),
            "Replacement ready",
            w,
            c,
        );
    });
    cx.simulate_new_path_selection(|_| Some(absent.clone()));
    cx.run_until_parked();
    assert!(!absent.exists());
    studio.read_with(cx, |s, _| {
        assert!(s.error && !s.file_busy);
        let d = s.document.editable().unwrap();
        assert_eq!(d.document(), &original);
        assert!(d.path().is_none() && !d.editor().can_undo());
        assert!(s.recent_workflows.is_empty());
    });
}
