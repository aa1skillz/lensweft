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
    cx.simulate_keystrokes("a l o g enter x enter");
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
            cx.simulate_keystrokes("enter home down down down down down enter");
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
    cx.simulate_keystrokes("a l o g enter y enter");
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
    cx.simulate_keystrokes("a l o g enter z enter");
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

fn open_studio(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    (studio, cx)
}

struct OpenFileState {
    session: std::rc::Rc<()>,
    path: Option<std::path::PathBuf>,
    recents: Vec<std::path::PathBuf>,
    wire: Vec<u8>,
    undo_depth: usize,
    selected: Option<lensweft_editor::Id>,
    dirty: bool,
}

const NEW_CHOOSER_NOTICE: &str = "New chooser pending (QA marker)";

fn open_file_state(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> OpenFileState {
    studio.read_with(cx, |s, _| {
        let draft = s
            .document
            .editable()
            .expect("fixture expects an editable owner");
        OpenFileState {
            session: s.document_session.clone(),
            path: s.document.path().map(ToOwned::to_owned),
            recents: s.recent_workflows.clone(),
            wire: draft.portable_test_wire().unwrap(),
            undo_depth: draft.editor().undo_depth(),
            selected: draft.selected.clone(),
            dirty: draft.is_dirty(),
        }
    })
}

fn assert_same_open_file_state(actual: &OpenFileState, prior: &OpenFileState) {
    assert!(
        std::rc::Rc::ptr_eq(&actual.session, &prior.session),
        "live editor owner changed"
    );
    assert_eq!(actual.path, prior.path);
    assert_eq!(actual.recents, prior.recents);
    assert_eq!(actual.wire, prior.wire);
    assert_eq!(actual.undo_depth, prior.undo_depth);
    assert_eq!(actual.selected, prior.selected);
    assert_eq!(actual.dirty, prior.dirty);
}

// Test-only preemption; no public route allows B to enter while A owns
// the picker. Leave A's receiver pending so the real callback arrives late.
fn retire_open_request_for_test(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update(cx, |s, c| {
        assert!(s.file_busy);
        assert!(s.open_file_request.take().is_some());
        s.file_busy = false;
        s.set_status(NEW_CHOOSER_NOTICE, false);
        c.notify();
    });
}

fn assert_new_file_chooser_intact(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    assert!(
        !cx.has_pending_prompt(),
        "unexpected confirmation after stale receipt"
    );
    studio.read_with(cx, |s, _| {
        assert!(s.file_busy, "late callback cleared B's busy state");
        assert_eq!(s.status_text().as_ref(), NEW_CHOOSER_NOTICE);
        assert!(!s.error);
    });
}

#[gpui::test]
fn open_file_stale_selection_cannot_consume_newer_open_same_editor(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("old.lwflow");
    let b = dir.path().join("fresh.lwflow");
    for path in [&a, &b] {
        Draft::sample().save_as(path).unwrap();
    }
    let (studio, cx) = open_studio(cx);
    let before = open_file_state(&studio, cx);
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    retire_open_request_for_test(&studio, cx);
    cx.simulate_keystrokes("ctrl-o");
    cx.run_until_parked();
    assert_same_open_file_state(&open_file_state(&studio, cx), &before);

    // GPUI dequeues oldest-first: A is answered while B is still pending.
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![a.clone()])
    });
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths(), "fixture did not mount chooser B");
    assert_new_file_chooser_intact(&studio, cx);
    assert_same_open_file_state(&open_file_state(&studio, cx), &before);

    cx.simulate_path_prompt_response(|_| Some(vec![b.clone()]));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    let after = open_file_state(&studio, cx);
    let b = b.canonicalize().unwrap();
    assert!(
        !std::rc::Rc::ptr_eq(&after.session, &before.session),
        "fresh Open did not replace owner"
    );
    assert_eq!(after.path.as_ref(), Some(&b));
    assert_eq!(after.recents, vec![b]);
    studio.read_with(cx, |s, _| assert!(!s.file_busy && !s.error));
}

#[gpui::test]
fn open_file_stale_cancel_cannot_clear_newer_save_as_same_editor(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("fresh-save.lwflow");
    let (studio, cx) = open_studio(cx);
    let before = open_file_state(&studio, cx);
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    retire_open_request_for_test(&studio, cx);
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    assert!(!saved.exists());

    // Discarding stale selections is not enough. All stale reply kinds must
    // preserve B's busy state and status, including a no-selection completion.
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths());
    assert!(cx.did_prompt_for_new_path(), "fixture lost chooser B");
    assert_new_file_chooser_intact(&studio, cx);
    assert_same_open_file_state(&open_file_state(&studio, cx), &before);
    assert!(!saved.exists());

    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path() && !cx.has_pending_prompt());
    let after = open_file_state(&studio, cx);
    let saved = saved.canonicalize().unwrap();
    assert!(
        std::rc::Rc::ptr_eq(&after.session, &before.session),
        "fresh Save As replaced editor"
    );
    assert_eq!(after.path.as_ref(), Some(&saved));
    assert_eq!(after.recents, vec![saved.clone()]);
    assert_eq!(after.wire, before.wire);
    assert_eq!(fs::read(saved).unwrap(), before.wire);
    studio.read_with(cx, |s, _| assert!(!s.file_busy && !s.error));
}

#[gpui::test]
fn open_file_current_read_only_chooser_cancel_then_select(cx: &mut TestAppContext) {
    const FUTURE: &[u8] =
        include_bytes!("../../crates/lensweft-editor/tests/fixtures/future.lwflow");
    let dir = tempfile::tempdir().unwrap();
    let readonly = dir.path().join("preview.lwflow");
    let fresh = dir.path().join("fresh-editable.lwflow");
    fs::write(&readonly, FUTURE).unwrap();
    Draft::sample().save_as(&fresh).unwrap();
    let (studio, cx) = open_studio(cx);
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![readonly.clone()]));
    cx.run_until_parked();
    let session = studio.read_with(cx, |s, _| {
        let Document::ReadOnly { workflow, .. } = &s.document else {
            panic!("approved future-file fixture is not read-only");
        };
        assert_eq!(workflow.original_bytes(), FUTURE);
        assert!(!s.file_busy && !s.error);
        s.document_session.clone()
    });
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert!(std::rc::Rc::ptr_eq(&session, &s.document_session));
        assert!(s.document.editable().is_none() && !s.file_busy && !s.error);
    });

    // An editable-only DraftPin would reject this valid Open originating
    // from an unchanged read-only editor. The origin is the editor instance.
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![fresh.clone()]));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    let after = open_file_state(&studio, cx);
    assert!(!std::rc::Rc::ptr_eq(&after.session, &session));
    assert_eq!(after.path.as_ref(), Some(&fresh.canonicalize().unwrap()));
    assert_eq!(fs::read(readonly).unwrap(), FUTURE);
    studio.read_with(cx, |s, _| assert!(!s.file_busy && !s.error));
}

#[gpui::test]
fn open_file_still_owned_rejects_same_session_presentation_drift(cx: &mut TestAppContext) {
    use lensweft_editor::Orientation;
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other.lwflow");
    Draft::sample().save_as(&other).unwrap();
    let (studio, cx) = open_studio(cx);
    let before = open_file_state(&studio, cx);
    let revision = studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().revision()
    });
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    // Test-only orientation change while pending. The public set_view route
    // is busy-gated; the fixture isolates the optional DraftPin dimension.
    studio.update(cx, |s, c| {
        let d = s.document.editable_mut().unwrap();
        assert_eq!(d.editor().orientation(), Orientation::Vertical);
        d.orient(Orientation::Horizontal);
        c.notify();
    });
    let changed = open_file_state(&studio, cx);
    assert!(std::rc::Rc::ptr_eq(&before.session, &changed.session));
    assert_ne!(before.wire, changed.wire);
    let caller = cx.update(|w, c| w.focused(c).unwrap());
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().revision(), revision);
        assert_eq!(d.editor().orientation(), Orientation::Horizontal);
    });
    cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(
            !s.file_busy && s.error,
            "owned stale reply must be refused and released"
        );
        assert!(
            caller.is_focused(w),
            "owned stale reply must not steal caller focus"
        );
    });
    assert_same_open_file_state(&open_file_state(&studio, cx), &changed);
}

#[gpui::test]
fn open_file_stale_same_wire_selection_preserves_new_editor(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old-reply.lwflow");
    let replacement = dir.path().join("new-owner.lwflow");
    for path in [&old, &replacement] {
        Draft::sample().save_as(path).unwrap();
    }
    let wire = fs::read(&old).unwrap();
    assert_eq!(wire, fs::read(&replacement).unwrap());
    let (studio, cx) = open_studio(cx);
    let before = open_file_state(&studio, cx);
    assert_eq!(before.wire, wire);
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());

    // Inject only the intervening handoff, as in the stale Save As test.
    // The original Open callback still receives the late TestApp chooser reply.
    studio.update_in(cx, |s, w, c| {
        assert!(s.file_busy && s.open_file_request.is_some());
        s.replace_document(
            Document::open(replacement.clone()).unwrap(),
            "Replacement ready",
            w,
            c,
        );
    });
    cx.run_until_parked();
    let expected = open_file_state(&studio, cx);
    assert!(!std::rc::Rc::ptr_eq(&before.session, &expected.session));
    assert_eq!(expected.wire, before.wire);
    let caller = cx.update(|w, c| w.focused(c).unwrap());
    cx.simulate_path_prompt_response(|_| Some(vec![old]));
    cx.run_until_parked();

    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    assert_same_open_file_state(&open_file_state(&studio, cx), &expected);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(!s.file_busy && s.open_file_request.is_none() && s.error);
        assert!(caller.is_focused(w));
    });
}

#[gpui::test]
fn open_file_public_busy_blocks_reentry_and_cancel_preserves_draft(cx: &mut TestAppContext) {
    let (studio, cx) = edited_studio(cx);
    let before = open_file_state(&studio, cx);
    let caller = cx.update(|w, c| w.focused(c).unwrap());
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    let pending = studio.read_with(cx, |s, _| s.open_file_request.clone().unwrap());

    for key in [
        "ctrl-o",
        "ctrl-shift-s",
        "ctrl-k",
        "ctrl-s",
        "ctrl-d",
        "ctrl-z",
        "a",
        "escape",
    ] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert!(s.file_busy);
            assert!(std::rc::Rc::ptr_eq(
                s.open_file_request.as_ref().unwrap(),
                &pending
            ));
            assert!(s.palette.is_none() && s.picker.is_none() && s.settings.is_none());
        });
        assert_same_open_file_state(&open_file_state(&studio, cx), &before);
        assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
    }
    assert!(!cx.simulate_close());
    assert!(!cx.has_pending_prompt());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();

    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    assert_same_open_file_state(&open_file_state(&studio, cx), &before);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(!s.file_busy && s.open_file_request.is_none() && !s.error);
        assert!(caller.is_focused(w));
    });
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn native_read_only_save_shortcuts_explain_refusal_without_selecting_a_path(
    cx: &mut TestAppContext,
) {
    use crate::catalog::Locale;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use std::{path::PathBuf, rc::Rc};

    const FUTURE: &[u8] =
        br#"{"schema_version":2,"nodes":{"first":{"kind":"unrecognized","arguments":[true,1,"1"]}}}"#;

    fn paint(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
    }

    fn status_starts(window: &gpui::Window, message: &str) -> bool {
        let tree: serde_json::Value =
            serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
        tree["nodes"].as_object().unwrap().values().any(|node| {
            let aria = &node["aria"];
            (aria["role"] == "Status" || aria["role"] == "Alert")
                && aria["label"]
                    .as_str()
                    .is_some_and(|label| label.starts_with(message))
        })
    }

    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, dark, width, height, save, save_as) in [
        (
            Locale::En,
            false,
            1280.,
            720.,
            "Save is unavailable for a read-only workflow. Use Ctrl+O to open an editable workflow.",
            "Save As is unavailable for a read-only workflow. Use Ctrl+O to open an editable workflow.",
        ),
        (
            Locale::Vi,
            true,
            352.,
            320.,
            "Không thể lưu quy trình chỉ đọc. Nhấn Ctrl+O để mở quy trình có thể chỉnh sửa.",
            "Không thể lưu thành tệp khác từ quy trình chỉ đọc. Nhấn Ctrl+O để mở quy trình có thể chỉnh sửa.",
        ),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let OpenedWorkflow::ReadOnly(workflow) = decode(FUTURE).unwrap() else {
            panic!("in-memory future schema did not produce a read-only document");
        };
        let path = PathBuf::from("unopened-d68-preview.lwflow");
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        let session = studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            s.replace_document(
                Document::ReadOnly {
                    path: path.clone(),
                    workflow,
                },
                "D68 preview loaded",
                w,
                c,
            );
            s.document_session.clone()
        });
        paint(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.focus.is_focused(w) && !s.file_busy && !s.error);
            assert!(status_starts(w, "D68 preview loaded"));
        });

        for (keys, expected, error) in [
            ("ctrl-s", save, false),
            ("ctrl-shift-s", save_as, false),
            ("ctrl-s", "D68 existing error", true),
            ("ctrl-shift-s", "D68 existing error", true),
        ] {
            if error {
                studio.update(test, |s, c| {
                    s.set_status(expected, true);
                    c.notify();
                });
                paint(test);
            }
            test.simulate_keystrokes(keys);
            paint(test);
            assert!(!test.did_prompt_for_paths());
            assert!(!test.did_prompt_for_new_path() && !test.has_pending_prompt());
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.file_busy && s.open_file_request.is_none());
                assert!(Rc::ptr_eq(&s.document_session, &session));
                assert_eq!(s.document.path(), Some(path.as_path()));
                assert!(s.focus.is_focused(w));
                assert_eq!(s.error, error);
                let Document::ReadOnly { workflow, .. } = &s.document else {
                    panic!("refused shortcut changed read-only authority");
                };
                assert_eq!(workflow.original_bytes(), FUTURE);
                assert_eq!(
                    s.status_text().as_ref(),
                    expected,
                    "D68_NOFILE_INTENDED_STOCK_RED: {keys} must explain the read-only refusal"
                );
                assert!(status_starts(w, expected));
            });
        }
    }
}

#[gpui::test]
fn read_only_designer_chooser_cancel_and_retry_preserves_in_memory_source(cx: &mut TestAppContext) {
    use crate::catalog::Locale;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use std::{path::PathBuf, rc::Rc};

    const FUTURE: &[u8] =
        include_bytes!("../../crates/lensweft-editor/tests/fixtures/future.lwflow");

    fn paint(test: &mut VisualTestContext) {
        test.run_until_parked();
        test.update(|w, c| {
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
    }

    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, dark, width, height, label) in [
        (Locale::En, false, 1280., 720., "Open another workflow"),
        (Locale::Vi, true, 352., 320., "Mở quy trình khác"),
    ] {
        let OpenedWorkflow::ReadOnly(workflow) = decode(FUTURE).unwrap() else {
            panic!("in-memory future fixture must remain read-only");
        };
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        let path = PathBuf::from("readonly-designer-in-memory.lwflow");
        let (session, recents) = studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            s.replace_document(
                Document::ReadOnly {
                    path: path.clone(),
                    workflow,
                },
                "Read-only fixture",
                w,
                c,
            );
            (s.document_session.clone(), s.recent_workflows.clone())
        });
        paint(test);
        assert!(!test.did_prompt_for_paths());
        let mut prior = None;
        for _ in 0..2 {
            let action = test
                .debug_bounds("readonly-open-another")
                .expect("READ_ONLY_DESIGNER_MISSING_OPEN_ACTION");
            assert!(action.size.width > px(0.) && action.size.height > px(0.));
            test.update(|w, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == label
                }));
            });

            test.simulate_click(action.center(), Default::default());
            paint(test);
            assert!(test.did_prompt_for_paths());
            assert!(!test.did_prompt_for_new_path());
            let lease = studio.read_with(test, |s, _| {
                assert!(s.file_busy);
                s.open_file_request.clone().expect("canonical Open lease")
            });
            assert!(
                prior
                    .as_ref()
                    .is_none_or(|first| !Rc::ptr_eq(first, &lease))
            );
            test.simulate_path_prompt_response(|_| None);
            paint(test);
            assert!(!test.did_prompt_for_paths() && !test.did_prompt_for_new_path());
            studio.read_with(test, |s, _| {
                assert!(s.open_file_request.is_none() && !s.file_busy && !s.error);
                assert!(Rc::ptr_eq(&session, &s.document_session));
                assert_eq!(s.recent_workflows, recents);
                assert_eq!(s.document.path(), Some(path.as_path()));
                let Document::ReadOnly { workflow, .. } = &s.document else {
                    panic!("Cancel replaced the read-only workflow");
                };
                assert_eq!(workflow.original_bytes(), FUTURE);
            });
            prior = Some(lease);
        }
    }
}

#[gpui::test]
fn read_only_designer_refuses_held_open_after_in_memory_same_bytes_replacement(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use std::{path::PathBuf, rc::Rc};

    const FUTURE: &[u8] =
        include_bytes!("../../crates/lensweft-editor/tests/fixtures/future.lwflow");

    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(960.), px(660.)));
    test.simulate_accessibility_activation();
    let draw = |test: &mut VisualTestContext| {
        test.run_until_parked();
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
        test.run_until_parked();
    };
    let path = PathBuf::from("readonly-held-open-in-memory.lwflow");
    let replace = |s: &mut Studio, w: &mut gpui::Window, c: &mut gpui::Context<Studio>| {
        let OpenedWorkflow::ReadOnly(workflow) = decode(FUTURE).unwrap() else {
            panic!("future fixture must remain read-only");
        };
        s.replace_document(
            Document::ReadOnly {
                path: path.clone(),
                workflow,
            },
            "Read-only fixture",
            w,
            c,
        );
        s.document_session.clone()
    };
    let first = studio.update_in(test, |s, w, c| {
        w.activate_window();
        replace(s, w, c)
    });
    draw(test);
    let recents = studio.read_with(test, |s, _| s.recent_workflows.clone());
    let button = test.debug_bounds("readonly-open-another").unwrap();
    test.simulate_mouse_down(button.center(), gpui::MouseButton::Left, Default::default());
    assert!(!test.did_prompt_for_paths());
    // Time the retained real pointer release across the same App-owned replacement.
    // The identical path is only metadata; neither replacement opens a file.
    let fresh = studio.update_in(test, replace);
    assert!(!Rc::ptr_eq(&first, &fresh));
    draw(test);
    assert!(
        test.debug_bounds("readonly-open-another")
            .unwrap()
            .contains(&button.center())
    );
    test.simulate_mouse_up(button.center(), gpui::MouseButton::Left, Default::default());
    draw(test);
    assert!(
        !test.did_prompt_for_paths(),
        "READ_ONLY_OPEN_HELD_IN_MEMORY_ACQUIRED_NEW_SESSION"
    );
    studio.read_with(test, |s, _| {
        assert!(!s.file_busy && s.open_file_request.is_none());
        assert!(Rc::ptr_eq(&fresh, &s.document_session));
        let Document::ReadOnly { workflow, .. } = &s.document else {
            panic!("replacement must still be read-only");
        };
        assert_eq!(workflow.original_bytes(), FUTURE);
    });

    let current = test.debug_bounds("readonly-open-another").unwrap();
    test.simulate_click(current.center(), Default::default());
    draw(test);
    assert!(test.did_prompt_for_paths() && !test.did_prompt_for_new_path());
    test.simulate_path_prompt_response(|_| None);
    draw(test);
    assert!(!test.did_prompt_for_paths());
    studio.read_with(test, |s, _| {
        assert!(!s.file_busy && s.open_file_request.is_none());
        assert!(Rc::ptr_eq(&fresh, &s.document_session));
        assert_eq!(s.document.path(), Some(path.as_path()));
        assert_eq!(s.recent_workflows, recents);
    });
}
