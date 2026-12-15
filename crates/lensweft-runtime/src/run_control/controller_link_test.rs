use super::{
    host::{Denied, Fault, Owner},
    Connection, Evidence, TerminalKind,
};
use crate::{
    debugger_observation::{Snapshot, State, ValueAvailability},
    live_observation::{
        ControlProjectionError, Effect, Observation, Presentation, Receiver, RunIdentity, Source,
        StopRequest, Terminal, View, Withheld,
    },
    portable_text::{self, Request},
    Bound,
};
use lensweft_wait::Deadline;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

const WIRE: &[u8] = include_bytes!("../../examples/text/trim.lwflow");

#[test]
fn a_real_staged_leaf_cannot_publish_after_same_run_owner_accepts_stop() {
    let pin: [u8; 32] = Sha256::digest(WIRE).into();
    let owner = Owner::<Bound<String>>::default();
    let selection = owner.select(pin).unwrap();
    let action_deadline = Deadline::after(Duration::from_secs(30)).unwrap();
    let display_deadline = Deadline::after(Duration::from_secs(60)).unwrap();
    let work = owner.start(selection, (), action_deadline).unwrap();
    let id = work.identity();
    assert!(matches!(
        owner.start(selection, (), action_deadline),
        Err(Denied::Busy)
    ));
    let mut source = Source::new(
        RunIdentity::new(id.run, id.attempt, id.revision),
        display_deadline,
    );
    let mut receiver = Receiver::default();
    let studio = receiver.bind(&source, Presentation::Studio);
    source
        .record_control_status(owner.status(id).unwrap())
        .unwrap();
    let pre_switch = source.capture(&studio).unwrap();
    let floating = receiver.bind(&source, Presentation::Floating);
    assert!(!receiver.deliver(pre_switch));
    assert!(receiver.deliver(source.capture(&floating).unwrap()));

    let mut calls = 0;
    let mut debugger = None;
    let delivered = work.stage(|(), actual_pin, control, deadline| {
        calls += 1;
        assert_eq!(deadline.expires_at(), action_deadline.expires_at());
        assert_eq!(actual_pin, pin);
        let inputs = HashMap::new();
        let mut slot = None;
        let result = portable_text::execute(
            Request {
                workflow: WIRE,
                revision_hash: pin,
                inputs: &inputs,
                control,
                deadline,
            },
            &mut slot,
        );
        assert!(result.is_ok());
        debugger = Some(
            Snapshot::from_text_return(
                pin,
                pin,
                true,
                result,
                slot.as_ref().map(|value| &value.node_id),
            )
            .unwrap(),
        );
        slot.ok_or(Fault::Refused)
    });
    let debugger = debugger.unwrap();
    assert_eq!(debugger.state(), &State::TextCompleted); // actual leaf, NOT the outer publication
    assert_eq!(debugger.value_availability(), ValueAvailability::BoundText);
    let request = owner.request_stop(id).unwrap();
    source
        .record_control_status(owner.status(id).unwrap())
        .unwrap();
    assert!(receiver.deliver(source.capture(&floating).unwrap()));
    assert_eq!(
        receiver.view(),
        View::Observed(Observation {
            stop: StopRequest::Requested,
            terminal: None,
            effect: Effect::Unreported,
        })
    );

    owner.accept_stop(request).unwrap();
    source
        .record_control_status(owner.status(id).unwrap())
        .unwrap();
    let pending = source.capture(&floating).unwrap();
    let tray = receiver.bind(&source, Presentation::Tray);
    assert!(!receiver.deliver(pending));
    assert!(receiver.deliver(source.capture(&tray).unwrap()));
    assert_eq!(
        receiver.view(),
        View::Observed(Observation {
            stop: StopRequest::Accepted,
            terminal: None,
            effect: Effect::Unreported,
        })
    );
    let terminal = owner.compare_and_publish(&delivered).unwrap();
    assert_eq!(terminal.kind, TerminalKind::ObservedStop);
    assert_eq!(terminal.evidence, Evidence::OwnerGate);
    assert!(owner.result(id).unwrap().is_none());

    source
        .record_control_status(owner.status(id).unwrap())
        .unwrap();
    assert!(receiver.deliver(source.capture(&tray).unwrap()));
    assert_eq!(
        receiver.view(),
        View::Observed(Observation {
            stop: StopRequest::Accepted,
            terminal: Some(Terminal::PublicationWithheld(Withheld::StopAccepted)),
            effect: Effect::Unreported,
        })
    );
    assert_eq!(calls, 1);
    assert_eq!(source.identity().revision, pin);
    assert_eq!(owner.status(id).unwrap().connection, Connection::Connected);
    assert_eq!(debugger.state(), &State::TextCompleted);
}

#[test]
fn another_attempt_status_cannot_retire_or_publish_into_current_view() {
    let owner = Owner::<Bound<String>>::default();
    let pin = Sha256::digest(WIRE).into();
    let s = owner.select(pin).unwrap();
    let deadline = Deadline::after(Duration::from_secs(30)).unwrap();
    let old = owner.start(s, (), deadline).unwrap().identity();
    owner.disconnect(old).unwrap();
    let obsolete = owner.status(old).unwrap();
    let next = Owner::<Bound<String>>::default();
    let selected = next.select(pin).unwrap();
    let active = next.start(selected, (), deadline).unwrap().identity();
    let mut source = Source::new(RunIdentity::new(active.run, active.attempt, pin), deadline);
    let mut receiver = Receiver::default();
    let binding = receiver.bind(&source, Presentation::Studio);
    assert_eq!(
        source.record_control_status(obsolete),
        Err(ControlProjectionError::DifferentInvocation)
    );
    assert_eq!(receiver.view(), View::Awaiting);
    let native = next.status(active).unwrap();
    source
        .record(Observation {
            stop: StopRequest::Unobserved,
            terminal: None,
            effect: Effect::Unknown,
        })
        .unwrap(); // explicit host evidence in this test; not inferred from disconnect
    source.record_control_status(native).unwrap();
    assert!(receiver.deliver(source.capture(&binding).unwrap()));
    assert!(matches!(
        receiver.view(),
        View::Observed(Observation {
            effect: Effect::Unknown,
            ..
        })
    ));
}
