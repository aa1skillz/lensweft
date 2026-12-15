//! One existing, admitted pure Text entry point, two passive observation APIs.
//! This is headless host integration evidence, not Studio/Queue wiring.
#![forbid(unsafe_code)]

use lensweft_runtime::{
    debugger_observation::{CurrentStep, Snapshot, State, ValueAvailability},
    live_observation::{
        Effect, Observation, Presentation, Receiver, Retirement, RunIdentity, Source, StopRequest,
        Terminal, View,
    },
    portable_text::{execute, Error, Request},
};
use lensweft_wait::{Deadline, StopSignal, WaitError};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, num::NonZeroU64, time::Duration};

const WIRE: &[u8] = include_bytes!("../examples/text/trim.lwflow");

fn identity() -> RunIdentity {
    RunIdentity::new(
        NonZeroU64::new(17).unwrap(),
        NonZeroU64::new(1).unwrap(),
        Sha256::digest(WIRE).into(),
    )
}

const NONE: Observation = Observation {
    stop: StopRequest::Unobserved,
    terminal: None,
    effect: Effect::Unreported,
};

#[test]
fn presentation_switches_reread_one_actual_terminal_without_reexecuting() {
    let identity = identity();
    let selected = identity.revision;
    // Distinct lifetimes; view APIs do not receive the action's absolute deadline.
    let execution = Deadline::after(Duration::from_secs(30)).unwrap();
    let display = Deadline::after(Duration::from_secs(60)).unwrap();
    let original_expiry = execution.expires_at();
    let stop = StopSignal::default();
    let control = stop.control();
    let inputs = HashMap::new();
    let request = Request {
        workflow: WIRE,
        revision_hash: selected,
        inputs: &inputs,
        control: &control,
        deadline: execution,
    };
    let mut source = Source::new(identity, display);
    let mut receiver = Receiver::default();
    source.record(NONE).unwrap();
    let studio = receiver.bind(&source, Presentation::Studio);
    let late_studio_packet = source.capture(&studio).unwrap();
    let floating = receiver.bind(&source, Presentation::Floating);
    assert!(!receiver.deliver(late_studio_packet));
    assert!(receiver.deliver(source.capture(&floating).unwrap()));
    assert_eq!(receiver.view(), View::Observed(NONE));

    let mut launches = 0;
    let (tree, deadline, scope) = (request.revision_hash, request.deadline, request.control);
    let mut slot = None;
    let empty = slot.is_none();
    launches += 1;
    let result = execute(request, &mut slot);
    assert!(result.is_ok());
    let snapshot = Snapshot::from_text_return(
        tree,
        selected,
        empty,
        result,
        slot.as_ref().map(|bound| &bound.node_id),
    )
    .unwrap();
    assert_eq!(snapshot.state(), &State::TextCompleted);
    assert_eq!(snapshot.current_step(), CurrentStep::NoActiveFrameObserved);
    assert_eq!(snapshot.value_availability(), ValueAvailability::BoundText);
    assert_eq!(snapshot.history().len(), 1);
    assert_eq!(snapshot.history()[0].node().as_str(), "cleanCode");

    let finished = Observation {
        terminal: Some(Terminal::Completed),
        ..NONE
    };
    source.record(finished).unwrap();
    for view in [
        Presentation::Floating,
        Presentation::Tray,
        Presentation::Studio,
    ] {
        receiver.detach();
        let binding = receiver.bind(&source, view);
        assert!(receiver.deliver(source.capture(&binding).unwrap()));
        assert_eq!(receiver.view(), View::Observed(finished));
    }
    assert_eq!(launches, 1);
    assert_eq!(source.identity().revision, tree);
    assert_eq!(deadline.expires_at(), original_expiry);
    assert!(std::ptr::eq(scope, &control));
    assert_eq!(control.check(), Ok(()));
    assert_eq!(slot.as_ref().unwrap().value, "Đơn/2026/08");
}

#[test]
fn requested_stop_and_observed_leaf_return_remain_separate_across_views() {
    let identity = identity();
    let selected = identity.revision;
    let execution = Deadline::after(Duration::from_secs(30)).unwrap();
    let display = Deadline::after(Duration::from_secs(60)).unwrap();
    let signal = StopSignal::default();
    let control = signal.control();
    let mut source = Source::new(identity, display);
    let mut receiver = Receiver::default();
    let tray = receiver.bind(&source, Presentation::Tray);
    signal.stop(); // only the trusted fixture owns this existing signal
    let requested = Observation {
        stop: StopRequest::Requested,
        ..NONE
    };
    source.record(requested).unwrap();
    assert!(receiver.deliver(source.capture(&tray).unwrap()));
    assert_eq!(receiver.view(), View::Observed(requested));

    let mut slot = None;
    let result = execute(
        Request {
            workflow: WIRE,
            revision_hash: selected,
            inputs: &HashMap::new(),
            control: &control,
            deadline: execution,
        },
        &mut slot,
    );
    assert_eq!(result, Err(Error::Wait(WaitError::Stopped)));
    assert!(slot.is_none());
    let snapshot = Snapshot::from_text_return(selected, selected, true, result, None).unwrap();
    assert_eq!(
        snapshot.state(),
        &State::TextRefused(Error::Wait(WaitError::Stopped))
    );
    assert_eq!(
        snapshot.value_availability(),
        ValueAvailability::NotProduced
    );
    assert!(snapshot.history().is_empty());

    let observed = Observation {
        terminal: Some(Terminal::ObservedStop),
        ..requested
    };
    source.record(observed).unwrap();
    let outgoing = source.capture(&tray).unwrap();
    let studio = receiver.bind(&source, Presentation::Studio);
    assert!(!receiver.deliver(outgoing));
    assert!(receiver.deliver(source.capture(&studio).unwrap()));
    assert_eq!(receiver.view(), View::Observed(observed));
}

#[test]
fn disconnected_packet_cannot_be_rebound_to_equal_metadata() {
    let identity = identity();
    let display = Deadline::after(Duration::from_secs(60)).unwrap();
    let mut old = Source::new(identity, display);
    old.record(NONE).unwrap();
    let mut receiver = Receiver::default();
    let old_binding = receiver.bind(&old, Presentation::Studio);
    let stale = old.capture(&old_binding).unwrap();
    old.retire(Retirement::Disconnected);
    assert_eq!(receiver.view(), View::Disconnected);
    let replacement = Source::new(identity, display);
    let _next = receiver.bind(&replacement, Presentation::Floating);
    assert!(!receiver.deliver(stale));
    assert_eq!(receiver.view(), View::Awaiting);
}
