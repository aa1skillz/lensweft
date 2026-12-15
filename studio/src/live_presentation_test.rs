use super::*;
use gpui::TestAppContext;
use lensweft_runtime::portable_text::{Error, Request, execute};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::time::Duration;

// Original file recovered byte-for-byte from DOT7 Wave-J04.patch.
// The host fixture samples outside the UI callback and passes only enums.
#[path = "../../test-lab/u05/model.rs"]
mod wave_j;

fn evidence(frame: wave_j::Frame<Outcome>) -> Evidence {
    use wave_j::Frame;
    match frame {
        Frame::Observed { latch, terminal } => Evidence::Observed {
            latch: match latch {
                wave_j::Latch::NotObserved => Latch::NotObserved,
                wave_j::Latch::StopRequested => Latch::StopRequested,
                wave_j::Latch::CancelRequested => Latch::CancelRequested,
                wave_j::Latch::Unavailable => Latch::Unavailable,
            },
            outcome: terminal,
        },
        Frame::Hidden(hidden) => Evidence::Hidden(match hidden {
            wave_j::Hidden::Disconnected => Hidden::Disconnected,
            wave_j::Hidden::Revoked => Hidden::Revoked,
            wave_j::Hidden::Stale => Hidden::Stale,
        }),
    }
}

fn text_outcome(result: &Result<(), Error>) -> Outcome {
    match result {
        Ok(()) => Outcome::TextCompleted,
        Err(Error::Wait(WaitError::Stopped)) => Outcome::TextObservedStop,
        Err(Error::Wait(WaitError::Cancelled)) => Outcome::TextCancelled,
        Err(Error::Wait(WaitError::TimedOut)) => Outcome::TextTimedOut,
        Err(Error::StaleRevision) => Outcome::TextStaleRevision,
        Err(_) => Outcome::TextRefused,
    }
}

fn run_trim(control: &WaitControl) -> Result<(), Error> {
    let workflow = include_bytes!("../../crates/lensweft-runtime/examples/text/trim.lwflow");
    let mut slot = None;
    let result = execute(
        Request {
            workflow,
            revision_hash: Sha256::digest(workflow).into(),
            inputs: &Default::default(),
            control,
            deadline: cutoff(),
        },
        &mut slot,
    );
    assert_eq!(slot.is_some(), result.is_ok());
    result
}

fn cutoff() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

#[test]
fn wave_j_fixture_keeps_request_outcome_and_hidden_scope_distinct() {
    let stop = StopSignal::default();
    let ctrl = stop.control();
    let (mut monitor, returned) = wave_j::observe(&ctrl, cutoff(), text_outcome);
    for (locale, unobserved, requested, observed) in [
        (
            Locale::En,
            "No action result observed",
            "Stop requested",
            "Action observed Stop",
        ),
        (
            Locale::Vi,
            "Chưa ghi nhận kết quả thao tác",
            "Đã yêu cầu dừng",
            "Thao tác đã ghi nhận lệnh dừng",
        ),
    ] {
        let stop = StopSignal::default();
        let ctrl = stop.control();
        let (mut monitor, returned) = wave_j::observe(&ctrl, cutoff(), text_outcome);
        stop.stop();
        let before = evidence(monitor.sample()).labels(locale);
        assert_eq!(
            (before.request, before.outcome),
            (Some(requested), Some(unobserved))
        );
        returned.record(&run_trim(&ctrl));
        assert_eq!(
            evidence(monitor.sample()).labels(locale).outcome,
            Some(observed)
        );
    }
    let result = run_trim(&ctrl);
    assert!(result.is_ok());
    returned.record(&result);
    stop.stop();
    assert_eq!(
        evidence(monitor.sample()),
        Evidence::Observed {
            latch: Latch::StopRequested,
            outcome: Some(Outcome::TextCompleted),
        }
    );
    // Hidden evidence discards both the request latch and terminal summary.
    for reason in [
        wave_j::Hidden::Disconnected,
        wave_j::Hidden::Revoked,
        wave_j::Hidden::Stale,
    ] {
        let (mut monitor, returned) = wave_j::observe(&ctrl, cutoff(), text_outcome);
        monitor.hide(reason);
        returned.record(&result);
        let old = evidence(monitor.sample()).labels(Locale::En);
        assert!(old.request.is_none() && old.outcome.is_none());
        let (mut replacement, _) = wave_j::observe(&ctrl, cutoff(), text_outcome);
        assert_eq!(
            evidence(replacement.sample()),
            Evidence::Observed {
                latch: Latch::StopRequested,
                outcome: None
            },
        );
    }
    // Only a supplied diagnostic outcome can label unresolved effects. This
    // tests UI classification, not detection or reconciliation of an effect.
    let labels = Evidence::Observed {
        latch: Latch::StopRequested,
        outcome: Some(Outcome::EffectUnknown),
    }
    .labels(Locale::En);
    assert!(labels.needs_review);
    assert_eq!(labels.outcome, Some("Effect unknown. Review required."));
    for (outcome, en, vi) in [
        (
            Outcome::DiagnosticAccepted,
            "Diagnostic accepted",
            "Đã nhận bản ghi thử",
        ),
        (
            Outcome::DiagnosticRefused,
            "Diagnostic refused",
            "Bản ghi thử bị từ chối",
        ),
        (
            Outcome::DiagnosticObservedStop,
            "Diagnostic observed Stop",
            "Bộ ghi thử đã ghi nhận lệnh dừng",
        ),
    ] {
        let observation = Evidence::Observed {
            latch: Latch::Unavailable,
            outcome: Some(outcome),
        };
        assert_eq!(observation.labels(Locale::En).outcome, Some(en));
        let localized = observation.labels(Locale::Vi);
        assert_eq!(localized.outcome, Some(vi));
        assert!(!localized.needs_review);
    }
}

#[gpui::test]
fn execution_palette_opens_preview_and_restores_studio_without_mutating_workflow(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    for (locale, dark, width, height) in [
        (Locale::En, true, 1280., 720.),
        (Locale::Vi, false, 911., 512.),
        (Locale::En, false, 640., 430.),
    ] {
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.dark = dark;
            w.focus(&s.search_trigger, c);
            c.notify();
        });
        cx.simulate_resize(size(px(width), px(height)));
        let before = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                draft.document().clone(),
                draft.editor().history_state(),
                draft.selected.clone(),
            )
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter");
        assert!(cx.debug_bounds("execution-summary").is_some());
        studio.read_with(cx, |s, _| {
            let panel = s.live_presentation.as_ref().unwrap();
            assert_eq!(panel.evidence, Evidence::Unavailable);
            assert_eq!(panel.mode, Mode::Studio);
        });
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |s, _| {
            let panel = s.live_presentation.as_ref().unwrap();
            assert_eq!(
                (panel.mode, panel.evidence),
                (Mode::ControllerPreview, Evidence::Unavailable)
            );
        });
        assert!(cx.debug_bounds("floating-controller").is_some());
        if width > 1000. {
            let before = cx.debug_bounds("floating-controller").unwrap();
            cx.simulate_keystrokes("alt-left");
            let after = cx.debug_bounds("floating-controller").unwrap();
            assert!(after.left() < before.left());
        }
        cx.simulate_keystrokes("space f5 ctrl-s");
        assert!(cx.debug_bounds("execution-summary").is_some());
        cx.simulate_keystrokes("tab enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("live-presentation").is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(
                (
                    d.document().clone(),
                    d.editor().history_state(),
                    d.selected.clone()
                ),
                before
            );
            assert!(s.search_trigger.is_focused(w));
            assert!(!s.file_busy && s.test_panel.is_none());
        });
    }
}

#[gpui::test]
fn genuine_wave_j_operation_observation_survives_preview_switch_but_not_close(
    cx: &mut TestAppContext,
) {
    let stop = StopSignal::default();
    let ctrl = stop.control();
    let (mut monitor, returned) = wave_j::observe(&ctrl, cutoff(), text_outcome);
    returned.record(&run_trim(&ctrl));
    stop.stop();
    let observed = evidence(monitor.sample());
    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    studio.update_in(cx, |s, w, c| {
        s.open_live_presentation(None, w, c);
        s.live_presentation.as_mut().unwrap().evidence = observed;
    });
    for key in ["enter", "space", "enter"] {
        cx.simulate_keystrokes(key);
        studio.read_with(cx, |s, _| {
            let e = s.live_presentation.as_ref().unwrap().evidence;
            assert_eq!(e, observed);
            let labels = e.labels(Locale::En);
            assert_eq!(labels.request, Some("Stop requested"));
            assert_eq!(labels.outcome, Some("Text action completed"));
        });
    }
    monitor.hide(wave_j::Hidden::Disconnected);
    let hidden = evidence(monitor.sample());
    studio.update(cx, |s, c| {
        s.live_presentation.as_mut().unwrap().evidence = hidden;
        c.notify();
    });
    cx.simulate_keystrokes("space");
    studio.read_with(cx, |s, _| {
        let labels = s
            .live_presentation
            .as_ref()
            .unwrap()
            .evidence
            .labels(Locale::En);
        assert_eq!(labels.heading, "Disconnected");
        assert!(labels.request.is_none() && labels.outcome.is_none());
    });
    cx.simulate_keystrokes("escape");
    studio.update_in(cx, |s, w, c| {
        assert!(s.live_presentation.is_none());
        s.open_live_presentation(None, w, c);
        assert_eq!(
            s.live_presentation.as_ref().unwrap().evidence,
            Evidence::Unavailable
        );
    });
}

#[gpui::test]
fn live_summary_renders_only_the_current_real_leaf_elapsed(cx: &mut TestAppContext) {
    use crate::wave_k_presentation::LabSession;
    use lensweft_runtime::live_observation::Presentation;

    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    let mut session = LabSession::new();
    let reader = session.attach(Presentation::Studio);
    let original = session.original_expiry();
    studio.update_in(cx, |s, w, c| {
        s.set_wave_k_observation(Some(reader.observation()), c);
        s.open_live_presentation(None, w, c);
    });
    assert!(reader.observation().evidence().adapter_elapsed.is_none());
    #[cfg(debug_assertions)]
    assert!(cx.debug_bounds("execution-adapter-elapsed").is_none());

    assert!(session.run_once());
    // The real call returned, but no accepted packet reached this attachment.
    assert!(reader.observation().evidence().adapter_elapsed.is_none());
    assert!(session.refresh(&reader));
    studio.update_in(cx, |_, _, c| c.notify());
    assert!(reader.observation().evidence().adapter_elapsed.is_some());
    #[cfg(debug_assertions)]
    assert!(cx.debug_bounds("execution-adapter-elapsed").is_some());
    assert!(!session.run_once());
    assert_eq!(session.original_expiry(), original);

    // The renderer never retains this elapsed result beyond the attachment.
    reader.detach();
    studio.update_in(cx, |_, _, c| c.notify());
    assert!(reader.observation().evidence().adapter_elapsed.is_none());
    #[cfg(debug_assertions)]
    assert!(cx.debug_bounds("execution-adapter-elapsed").is_none());
}
