use super::*;
use gpui::{TestAppContext, VisualTestContext};

fn assert_variable_list_focus(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    cx.update(|w, c| {
        let form = studio.read(c).variables.as_ref().expect("open Variables");
        assert!(
            form.list.is_focused(w),
            "Tab must cross all four declared type controls before reaching the list"
        );
    });
}

fn provenance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/typed-provenance.lwflow")
}

#[gpui::test]
fn debugger_marks_and_navigates_the_editor_without_a_runtime(cx: &mut TestAppContext) {
    cx.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(352.), px(320.)));
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("debug.lwflow");
    std::fs::copy(provenance(), &sample).unwrap();
    let initial = studio.update_in(cx, |s, w, c| {
        s.load_fixture(sample.clone(), w, c);
        w.focus(&s.search_trigger, c);
        s.document.editable().unwrap().workflow_bytes()
    });
    let open = "ctrl-k d e b u g g e r enter";
    cx.simulate_keystrokes(open);
    cx.simulate_keystrokes("down down b f5 ctrl-z");
    cx.update(|w, c| {
        let s = studio.read(c);
        let p = s.debugger.as_ref().unwrap();
        assert!(p.list.is_focused(w) && s.test_panel.is_none());
        assert_eq!(p.steps.total, 4);
        assert_eq!(p.row().unwrap().id.as_str(), "trim");
        assert_eq!(p.row().unwrap().path.as_ref().unwrap().1, Branch::Then);
        let d = s.document.editable().unwrap();
        assert!(d.debugger_marks.1.contains(&p.row().unwrap().id));
        assert_eq!(d.workflow_bytes(), initial);
        assert_eq!(d.editor().undo_depth(), 0);
    });
    #[cfg(debug_assertions)]
    {
        let panel = cx.debug_bounds("debugger-review").unwrap();
        for id in ["debugger-mark", "debugger-check", "debugger-close"] {
            let b = cx.debug_bounds(id).unwrap();
            assert!(b.left() >= panel.left() && b.right() <= panel.right());
            assert!(b.top() >= panel.top() && b.bottom() <= panel.bottom());
        }
    }
    cx.simulate_keystrokes("escape");
    cx.update(|w, c| assert!(studio.read(c).search_trigger.is_focused(w)));
    cx.simulate_keystrokes(open);
    cx.simulate_keystrokes("end enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.debugger.is_none() && s.file_focus[0].is_focused(w));
        assert_eq!(d.selected.as_ref().unwrap().as_str(), "sanitize");
        assert!(d.debugger_marks.1.contains(&Id::new("trim").unwrap()));
        assert_eq!(d.workflow_bytes(), initial);
        assert_eq!(d.editor().undo_depth(), 0);
        assert!(!d.is_dirty());
    });
    let wire = std::fs::read(&sample).unwrap();
    studio.update_in(cx, |s, w, c| s.load_fixture(sample.clone(), w, c));
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.debugger_marks.1.is_empty());
        assert_eq!(d.workflow_bytes(), initial);
    });
    assert_eq!(std::fs::read(sample).unwrap(), wire);
}

#[gpui::test]
fn debugger_rejects_same_revision_replacement_and_shares_the_real_variables_surface(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(911.), px(512.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        let sample = provenance();
        s.load_fixture(sample.clone(), w, c);
        s.open_debugger(w, c);
        // Simulate a stale callback on a different Draft instance. Normal
        // replacement proactively drops the panel instead.
        let replacement = Document::open(sample).unwrap();
        s.document = replacement;
        assert!(
            !s.debugger
                .as_ref()
                .unwrap()
                .current(s.document.editable().unwrap())
        );
    });
    cx.simulate_keystrokes("b enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        // No eligible list/control survives a same-revision document swap.
        assert!(s.document.editable().unwrap().debugger_marks.1.is_empty());
        assert!(s.document.editable().unwrap().selected.is_none());
        assert!(s.variables.is_none() && s.test_panel.is_none());
        assert!(s.debugger.is_none() || s.debugger.as_ref().unwrap().close.is_focused(w));
    });
    cx.simulate_keystrokes("escape");
    studio.update_in(cx, |s, w, c| s.open_debugger(w, c));
    cx.simulate_keystrokes("tab tab tab tab enter");
    cx.simulate_keystrokes("alt-i tab tab tab tab tab");
    assert_variable_list_focus(&studio, cx);
    cx.simulate_keystrokes("enter");
    cx.update(|_, c| {
        let s = studio.read(c);
        assert!(s.debugger.is_none() && s.variables.is_some() && s.binding_lens.is_some());
        assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn debugger_observes_one_real_leaf_and_clears_it_on_detach_at_320_dip(cx: &mut TestAppContext) {
    use crate::wave_k_presentation::LabSession;
    use lensweft_runtime::live_observation::Presentation;

    cx.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    let mut session = LabSession::new();
    let reader = session.attach(Presentation::Studio);
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(320.), px(352.)));
    let wire = studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.load_fixture(provenance(), w, c);
        s.set_wave_k_observation(Some(reader.observation()), c);
        s.open_debugger(w, c);
        s.document.editable().unwrap().workflow_bytes()
    });
    cx.simulate_keystrokes("tab tab enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        let p = s.debugger.as_ref().unwrap();
        assert!(p.observing && p.evidence_body.is_focused(w));
        assert_eq!(s.wave_k_debugger().unwrap().0, WaveKView::Awaiting);
    });
    #[cfg(debug_assertions)]
    {
        assert!(cx.debug_bounds("debugger-observed-completed").is_none());
        assert!(cx.debug_bounds("debugger-adapter-elapsed").is_none());
    }

    assert!(session.run_once());
    assert!(session.refresh(&reader));
    assert!(!session.run_once());
    studio.update_in(cx, |_, _, c| c.notify());
    cx.update(|w, c| {
        let s = studio.read(c);
        let p = s.debugger.as_ref().unwrap();
        assert!(p.evidence_body.is_focused(w));
        let (view, snapshot) = s.wave_k_debugger().unwrap();
        assert!(matches!(view, WaveKView::Observed(_)));
        assert_eq!(snapshot.unwrap().history()[0].node().as_str(), "cleanCode");
        assert_eq!(s.document.editable().unwrap().workflow_bytes(), wire);
    });
    #[cfg(debug_assertions)]
    {
        assert!(cx.debug_bounds("debugger-observed-completed").is_some());
        assert!(cx.debug_bounds("debugger-observed-revision").is_some());
        assert!(cx.debug_bounds("debugger-adapter-elapsed").is_some());
        assert!(cx.debug_bounds("debugger-terminal-history").is_some());
        assert!(cx.debug_bounds("debugger-historical-terminal-0").is_none());
        let modal = cx.debug_bounds("debugger-review").unwrap();
        assert!(modal.right() <= px(320.) && modal.bottom() <= px(352.));
        for control in ["debugger-close", "debugger-evidence"] {
            let button = cx.debug_bounds(control).unwrap();
            assert!(button.left() >= modal.left() && button.right() <= modal.right());
            assert!(button.top() >= modal.top() && button.bottom() <= modal.bottom());
        }
    }
    // The source can disappear without a callback to paint. Simulate the
    // visible page's display refresh; the original attachment is not retried.
    drop(session);
    studio.update_in(cx, |_, _, c| c.notify());
    cx.update(|w, c| {
        let s = studio.read(c);
        let (view, snapshot) = s.wave_k_debugger().unwrap();
        assert_eq!(view, WaveKView::Disconnected);
        assert!(snapshot.is_none());
        assert!(s.debugger.as_ref().unwrap().evidence_body.is_focused(w));
    });
    #[cfg(debug_assertions)]
    {
        assert!(cx.debug_bounds("debugger-observed-completed").is_none());
        assert!(cx.debug_bounds("debugger-observed-revision").is_none());
        assert!(cx.debug_bounds("debugger-adapter-elapsed").is_none());
    }
    cx.simulate_keystrokes("tab tab enter end enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.debugger.is_none());
        assert!(s.file_focus[0].is_focused(w));
        let d = s.document.editable().unwrap();
        assert_eq!(d.selected.as_ref().unwrap().as_str(), "sanitize");
        assert_eq!(d.workflow_bytes(), wire);
        assert_eq!(d.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn live_operation_detail_returns_to_same_session_and_works_without_an_editable_draft(
    cx: &mut TestAppContext,
) {
    use crate::wave_k_presentation::LabSession;
    use lensweft_runtime::live_observation::Presentation;

    cx.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    let mut session = LabSession::new();
    let original = session.identity();
    let deadline = session.original_expiry();
    let reader = session.attach(Presentation::Studio);
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(320.), px(352.)));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("future.lwflow");
    std::fs::write(&path, b"{\"schema_version\":2}").unwrap();
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.load_fixture(path.clone(), w, c);
        assert!(s.document.editable().is_none());
        s.set_wave_k_observation(Some(reader.observation()), c);
        s.open_live_presentation(None, w, c);
    });
    cx.simulate_keystrokes("tab tab tab enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        let panel = s.debugger.as_ref().unwrap();
        assert!(panel.draft.is_none() && panel.from_live.is_some() && panel.observing);
        assert!(panel.evidence_body.is_focused(w));
        assert_eq!(s.wave_k_debugger().unwrap().0, WaveKView::Awaiting);
    });
    assert!(session.run_once());
    assert!(session.refresh(&reader));
    studio.update_in(cx, |_, _, c| c.notify());
    #[cfg(debug_assertions)]
    {
        assert!(cx.debug_bounds("debugger-observed-completed").is_some());
        assert!(cx.debug_bounds("debugger-step-0").is_none());
        let modal = cx.debug_bounds("debugger-review").unwrap();
        let back = cx.debug_bounds("debugger-close").unwrap();
        assert!(back.left() >= modal.left() && back.right() <= modal.right());
        assert!(back.bottom() <= modal.bottom());
    }

    cx.simulate_keystrokes("escape enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        let panel = s
            .debugger
            .as_ref()
            .expect("Live detail trigger regained focus");
        assert!(panel.observing && panel.evidence_body.is_focused(w));
        let (view, snapshot) = s.wave_k_debugger().unwrap();
        assert!(matches!(view, WaveKView::Observed(_)));
        assert_eq!(snapshot.unwrap().history()[0].node().as_str(), "cleanCode");
    });
    assert!(session.identity() == original);
    assert_eq!(session.original_expiry(), deadline);
    assert!(!session.run_once());
    reader.detach();
    studio.update_in(cx, |_, _, c| c.notify());
    #[cfg(debug_assertions)]
    assert!(cx.debug_bounds("debugger-observed-completed").is_none());
    cx.simulate_keystrokes("escape enter");
    studio.read_with(cx, |s, _| {
        assert!(s.debugger.is_none() && s.live_presentation.is_some());
        assert_eq!(s.wave_k_debugger().unwrap().0, WaveKView::Detached);
    });
    // After detaching, focus returns to the first available Live control.
    #[cfg(debug_assertions)]
    assert!(cx.debug_bounds("execution-summary").is_none());
    assert_eq!(std::fs::read(path).unwrap(), b"{\"schema_version\":2}");
}

/// Watching an action that has not reported yet proves nothing about steps.
/// Only the state at the top of this view may say what is known. The line under
/// it has no accessible name, so the test reads the message that it always shows.
#[gpui::test]
fn review7_waiting_for_an_action_does_not_say_that_no_step_is_running(cx: &mut TestAppContext) {
    use crate::wave_k_presentation::LabSession;
    use lensweft_runtime::live_observation::Presentation;

    cx.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, claim) in [
        (Locale::En, "No step is running"),
        (Locale::Vi, "Không có bước nào đang chạy"),
    ] {
        let session = LabSession::new();
        let reader = session.attach(Presentation::Studio);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1024.), px(768.)));
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.load_fixture(provenance(), w, c);
            s.set_wave_k_observation(Some(reader.observation()), c);
            s.open_debugger(w, c);
        });
        cx.simulate_keystrokes("tab tab enter");
        cx.run_until_parked();
        cx.update(|_, c| {
            let s = studio.read(c);
            assert!(s.debugger.as_ref().unwrap().observing);
            assert_eq!(s.wave_k_debugger().unwrap().0, WaveKView::Awaiting);
            let line = locale.label(Msg::DebuggerEvidenceNoFrame);
            assert!(
                !line.contains(claim),
                "{line:?} stands under {:?}",
                locale.label(Msg::DebuggerEvidenceAwaiting)
            );
        });
    }
}
