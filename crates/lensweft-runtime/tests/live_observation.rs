//! Data-only handoff to three mock presentations, not a GUI or execution host.
#![forbid(unsafe_code)]

use lensweft_runtime::{
    live_observation::{
        Effect, Observation, Presentation, Receiver, RecordError, Retirement, RunIdentity, Source,
        StopRequest, Terminal, View,
    },
    portable_text::{execute, Error, Request},
    Bound,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::{num::NonZeroU64, time::Duration};

const WIRE: &[u8] = include_bytes!("../examples/text/trim.lwflow");

fn identity(run: u64, attempt: u64) -> RunIdentity {
    RunIdentity::new(
        NonZeroU64::new(run).unwrap(),
        NonZeroU64::new(attempt).unwrap(),
        Sha256::digest(WIRE).into(),
    )
}

fn display_time() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

const NO_REPORT: Observation = Observation {
    stop: StopRequest::Unobserved,
    terminal: None,
    effect: Effect::Unreported,
};
const REQUESTED: Observation = Observation {
    stop: StopRequest::Requested,
    ..NO_REPORT
};
const COMPLETED: Observation = Observation {
    terminal: Some(Terminal::Completed),
    ..NO_REPORT
};
const REFUSED: Observation = Observation {
    terminal: Some(Terminal::Refused),
    ..NO_REPORT
};
const UNKNOWN: Observation = Observation {
    effect: Effect::Unknown,
    ..REQUESTED
};

// Only the test host gets the actual operation's control, original deadline,
// workflow, input values and output slot. Only typed facts leave this helper.
fn latch(control: &WaitControl) -> StopRequest {
    if control.check() == Err(WaitError::Stopped) {
        StopRequest::Requested
    } else {
        StopRequest::Unobserved
    }
}

fn execute_once(control: &WaitControl, original: Deadline, identity: RunIdentity) -> Observation {
    let mut slot: Option<Bound<String>> = None;
    let result = execute(
        Request {
            workflow: WIRE,
            revision_hash: identity.revision,
            inputs: &Default::default(),
            control,
            deadline: original,
        },
        &mut slot,
    );
    assert_eq!(result.is_ok(), slot.is_some());
    let terminal = match result {
        Ok(()) => Terminal::Completed,
        Err(Error::Wait(WaitError::Stopped)) => Terminal::ObservedStop,
        Err(Error::Wait(WaitError::Cancelled)) => Terminal::Cancelled,
        Err(Error::Wait(WaitError::TimedOut)) => Terminal::TimedOut,
        Err(Error::StaleRevision) => Terminal::StaleRevision,
        Err(_) => Terminal::Refused,
    };
    Observation {
        stop: latch(control),
        terminal: Some(terminal),
        effect: Effect::Unreported,
    }
}

#[test]
fn same_real_leaf_return_survives_studio_floating_tray_and_back() {
    let identity = identity(1, 2);
    let stop = StopSignal::default();
    let control = stop.control();
    let action_deadline = Deadline::after(Duration::from_secs(5)).unwrap();
    let original_action_cutoff = action_deadline.expires_at();
    let mut source = Source::new(identity, display_time());
    let mut receiver = Receiver::default();
    let first = receiver.bind(&source, Presentation::Studio);
    assert_eq!(receiver.view(), View::Awaiting);
    source
        .record(execute_once(&control, action_deadline, source.identity()))
        .unwrap();
    let initial = source.capture(&first).unwrap();
    assert!(receiver.deliver(initial.clone()));
    assert_eq!(receiver.view(), View::Observed(COMPLETED));
    for view in [
        Presentation::Floating,
        Presentation::Tray,
        Presentation::Studio,
    ] {
        let next = receiver.bind(&source, view);
        assert_eq!(receiver.view(), View::Awaiting);
        assert!(!receiver.deliver(initial.clone()));
        assert!(receiver.deliver(source.capture(&next).unwrap()));
        assert_eq!(receiver.view(), View::Observed(COMPLETED));
        let same_binding = receiver.bind(&source, view);
        assert_eq!(receiver.view(), View::Observed(COMPLETED));
        assert!(!receiver.deliver(source.capture(&same_binding).unwrap()));
        assert!(source.identity() == identity);
        assert_eq!(action_deadline.expires_at(), original_action_cutoff);
    }
}

#[test]
fn actual_request_without_return_never_becomes_an_ack() {
    let identity = identity(7, 2);
    let stop = StopSignal::default();
    let control = stop.control();
    let mut source = Source::new(identity, display_time());
    let mut receiver = Receiver::default();
    let binding = receiver.bind(&source, Presentation::Studio);
    stop.stop();
    source
        .record(Observation {
            stop: latch(&control),
            ..NO_REPORT
        })
        .unwrap();
    let pending = source.capture(&binding).unwrap();
    assert!(receiver.deliver(pending.clone()));
    assert_eq!(receiver.view(), View::Observed(REQUESTED));
    let observed_return = execute_once(&control, display_time(), identity);
    assert_eq!(observed_return.terminal, Some(Terminal::ObservedStop));
    source.record(observed_return).unwrap();
    assert_eq!(
        receiver.view(),
        View::Awaiting,
        "previous snapshot superseded"
    );
    assert!(!receiver.deliver(pending));
    assert!(receiver.deliver(source.capture(&binding).unwrap()));
    assert_eq!(receiver.view(), View::Observed(observed_return));
}

#[test]
fn reject_cross_run_attempt_revision_and_reused_pin_callbacks() {
    let pin = identity(1, 2);
    let mut first = Source::new(pin, display_time());
    first.record(NO_REPORT).unwrap();
    let mut receiver = Receiver::default();
    let old = receiver.bind(&first, Presentation::Studio);
    let old_packet = first.capture(&old).unwrap();
    for next_pin in [
        identity(3, 2),
        identity(1, 4),
        RunIdentity {
            revision: [0xFE; 32],
            ..pin
        },
        pin,
    ] {
        let mut replacement = Source::new(next_pin, display_time());
        replacement.record(REFUSED).unwrap();
        let new = receiver.bind(&replacement, Presentation::Studio);
        assert!(first.capture(&new).is_none());
        assert!(replacement.capture(&old).is_none());
        assert!(!receiver.deliver(old_packet.clone()));
        assert!(receiver.deliver(replacement.capture(&new).unwrap()));
        assert!(!receiver.deliver(old_packet.clone()));
        assert_eq!(receiver.view(), View::Observed(REFUSED));
    }
}

#[test]
fn detach_rebind_and_separate_receivers_require_fresh_attachment() {
    let mut source = Source::new(identity(1, 1), display_time());
    source.record(COMPLETED).unwrap();
    let mut studio = Receiver::default();
    let studio_reader = studio.bind(&source, Presentation::Studio);
    let old_packet = source.capture(&studio_reader).unwrap();
    let mut tray = Receiver::default();
    let tray_reader = tray.bind(&source, Presentation::Tray);
    assert!(!tray.deliver(old_packet.clone()));
    assert!(tray.deliver(source.capture(&tray_reader).unwrap()));
    studio.detach();
    assert_eq!(studio.view(), View::Detached);
    assert!(!studio.deliver(old_packet.clone()));
    let rebound = studio.bind(&source, Presentation::Studio);
    assert!(!studio.deliver(old_packet));
    assert!(studio.deliver(source.capture(&rebound).unwrap()));
    assert_eq!(studio.view(), tray.view());
}

#[test]
fn preserves_unknown_effect_and_refuses_terminal_rewrites() {
    let mut source = Source::new(identity(1, 1), display_time());
    let mut receiver = Receiver::default();
    let binding = receiver.bind(&source, Presentation::Studio);
    // Explicit hypothetical host evidence, not an effect detection test.
    let evidence = Observation {
        effect: Effect::Unknown,
        ..COMPLETED
    };
    source.record(evidence).unwrap();
    assert!(receiver.deliver(source.capture(&binding).unwrap()));
    let later_request = Observation {
        terminal: Some(Terminal::Completed),
        ..UNKNOWN
    };
    source.record(later_request).unwrap();
    assert!(receiver.deliver(source.capture(&binding).unwrap()));
    let conflicts = [
        UNKNOWN,
        COMPLETED,
        Observation {
            terminal: Some(Terminal::ObservedStop),
            ..UNKNOWN
        },
    ];
    for conflict in conflicts {
        assert_eq!(source.record(conflict), Err(RecordError::Contradicts));
        assert_eq!(receiver.view(), View::Observed(later_request));
    }
    source.record(later_request).unwrap();
    assert!(!receiver.deliver(source.capture(&binding).unwrap()));
}

#[test]
fn revocation_and_source_drop_invalidate_in_flight_and_cached_values() {
    let mut source = Source::new(identity(1, 1), display_time());
    source.record(COMPLETED).unwrap();
    let mut receiver = Receiver::default();
    let first = receiver.bind(&source, Presentation::Studio);
    let captured = source.capture(&first).unwrap();
    assert!(receiver.deliver(captured.clone()));
    source.retire(Retirement::Revoked);
    assert_eq!(source.record(COMPLETED), Err(RecordError::Unavailable));
    assert_eq!(receiver.view(), View::Revoked);
    assert!(source.capture(&first).is_none());
    assert!(!receiver.deliver(captured));
    drop(source);
    assert_eq!(receiver.view(), View::Revoked);

    let mut fresh = Source::new(identity(1, 1), display_time());
    fresh.record(NO_REPORT).unwrap();
    let next = receiver.bind(&fresh, Presentation::Floating);
    let captured = fresh.capture(&next).unwrap();
    drop(fresh);
    assert!(!receiver.deliver(captured));
    assert_eq!(receiver.view(), View::Disconnected);
}

#[test]
fn a_display_expiration_does_not_report_runtime_timeout() {
    let cutoff = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(cutoff.remaining());
    assert!(cutoff.remaining().is_zero());
    let mut source = Source::new(identity(1, 1), cutoff);
    let mut receiver = Receiver::default();
    let binding = receiver.bind(&source, Presentation::Studio);
    assert_eq!(source.record(COMPLETED), Err(RecordError::Unavailable));
    assert!(source.capture(&binding).is_none());
    assert_eq!(receiver.view(), View::Expired);
    receiver.bind(&source, Presentation::Floating);
    assert_eq!(receiver.view(), View::Expired);
}

#[test]
fn host_acceptance_is_monotonic_and_independent_of_a_terminal() {
    let mut source = Source::new(identity(1, 1), display_time());
    let mut receiver = Receiver::default();
    let binding = receiver.bind(&source, Presentation::Studio);
    let accepted = Observation {
        stop: StopRequest::Accepted,
        ..NO_REPORT
    };
    source.record(NO_REPORT).unwrap();
    source.record(REQUESTED).unwrap();
    source.record(accepted).unwrap();
    assert!(receiver.deliver(source.capture(&binding).unwrap()));
    assert_eq!(receiver.view(), View::Observed(accepted));
    for stale in [NO_REPORT, REQUESTED] {
        assert_eq!(source.record(stale), Err(RecordError::Contradicts));
        assert_eq!(receiver.view(), View::Observed(accepted));
    }
    let mut late_subscription = Source::new(identity(1, 2), display_time());
    late_subscription.record(accepted).unwrap();
    let next = receiver.bind(&late_subscription, Presentation::Tray);
    assert!(receiver.deliver(late_subscription.capture(&next).unwrap()));
    assert_eq!(receiver.view(), View::Observed(accepted));
}

#[test]
fn off_thread_delivery_cannot_replace_a_real_pin_refusal() {
    let pin = identity(1, 1);
    let original_deadline = display_time();
    let mut old = Source::new(pin, display_time());
    old.record(COMPLETED).unwrap();
    let mut receiver = Receiver::default();
    let bound = receiver.bind(&old, Presentation::Floating);
    let (permit, resume) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let packet = old.capture(&bound).unwrap();
        resume.recv().unwrap();
        packet
    });

    let control = StopSignal::default().control();
    let changed = RunIdentity {
        revision: [0x5A; 32],
        ..pin
    };
    let mut replaced = Source::new(changed, display_time());
    let view = receiver.bind(&replaced, Presentation::Studio);
    let refused = execute_once(&control, original_deadline, changed);
    assert_eq!(refused.terminal, Some(Terminal::StaleRevision));
    replaced.record(refused).unwrap();
    assert!(receiver.deliver(replaced.capture(&view).unwrap()));
    permit.send(()).unwrap();
    assert!(!receiver.deliver(worker.join().unwrap()));
    assert_eq!(receiver.view(), View::Observed(refused));
}
