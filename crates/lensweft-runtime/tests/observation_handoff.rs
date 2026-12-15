use lensweft_runtime::{
    live_observation::{
        Effect, Observation, Presentation, Retirement, RunIdentity, Source, StopRequest, Terminal,
        View,
    },
    observation_handoff::{Attachment, Error, Handoff, Present},
    portable_text::{self, Request},
};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    num::NonZeroU64,
    sync::{Barrier, Mutex},
    thread,
    time::Duration,
};

const TRIM: &[u8] = include_bytes!("../examples/text/trim.lwflow");

fn identity() -> RunIdentity {
    RunIdentity::new(
        NonZeroU64::new(1).unwrap(),
        NonZeroU64::new(2).unwrap(),
        Sha256::digest(TRIM).into(),
    )
}

fn source() -> Source {
    Source::new(
        identity(),
        Deadline::after(Duration::from_secs(30)).unwrap(),
    )
}

const BEFORE: Observation = Observation {
    stop: StopRequest::Unobserved,
    terminal: None,
    effect: Effect::Unreported,
};

fn record(source: &mut Source, observation: Observation) {
    source.record(observation).unwrap();
}

fn deliver(handoff: &mut Handoff, source: &Source, attachment: &Attachment) {
    assert!(handoff.deliver(attachment, source.capture(attachment.binding()).unwrap()));
}

fn select(
    handoff: &mut Handoff,
    source: &Source,
    presentation: Presentation,
    expected: Observation,
) -> Attachment {
    let attachment = handoff.prepare(source, presentation).unwrap();
    handoff.ready(&attachment).unwrap();
    deliver(handoff, source, &attachment);
    handoff.commit(source, &attachment).unwrap();
    assert_eq!(
        handoff.view(&attachment),
        Present::Selected(View::Observed(expected))
    );
    attachment
}

#[test]
fn delivery_and_ui_readiness_are_independent_and_old_view_survives_wait() {
    let mut source = source();
    record(&mut source, BEFORE);
    let mut handoff = Handoff::new(&source);
    let studio = select(&mut handoff, &source, Presentation::Studio, BEFORE);
    let floating = handoff.prepare(&source, Presentation::Floating).unwrap();
    assert_eq!(handoff.view(&floating), Present::Staged);
    deliver(&mut handoff, &source, &floating);
    assert_eq!(
        handoff.commit(&source, &floating),
        Err(Error::AwaitingReady)
    );
    assert_eq!(handoff.view(&floating), Present::Staged);
    assert_eq!(
        handoff.view(&studio),
        Present::Selected(View::Observed(BEFORE))
    );

    assert!(handoff.abort(&floating));
    let tray = handoff.prepare(&source, Presentation::Tray).unwrap();
    handoff.ready(&tray).unwrap();
    assert_eq!(
        handoff.commit(&source, &tray),
        Err(Error::AwaitingObservation)
    );
    assert_eq!(
        handoff.view(&studio),
        Present::Selected(View::Observed(BEFORE))
    );
    deliver(&mut handoff, &source, &tray);
    handoff.commit(&source, &tray).unwrap();
    assert_eq!(
        handoff.view(&tray),
        Present::Selected(View::Observed(BEFORE))
    );
    assert_eq!(handoff.view(&studio), Present::Detached);
    assert!(!handoff.disconnect(&studio));
    assert_eq!(handoff.commit(&source, &tray), Err(Error::StaleAttachment));
}

#[test]
fn source_update_fences_ready_packet_and_counterpart_stale_callbacks_are_no_ops() {
    let mut source = source();
    record(&mut source, BEFORE);
    let mut handoff = Handoff::new(&source);
    let studio = select(&mut handoff, &source, Presentation::Studio, BEFORE);
    let cancelled = handoff.prepare(&source, Presentation::Floating).unwrap();
    let old_packet = source.capture(cancelled.binding()).unwrap();
    assert!(handoff.disconnect(&cancelled));
    let target = handoff.prepare(&source, Presentation::Floating).unwrap();
    assert_eq!(handoff.ready(&cancelled), Err(Error::StaleAttachment));
    assert_eq!(
        handoff.commit(&source, &cancelled),
        Err(Error::StaleAttachment)
    );
    assert!(!handoff.deliver(&target, old_packet));
    assert!(!handoff.abort(&cancelled));
    deliver(&mut handoff, &source, &target);
    handoff.ready(&target).unwrap();

    let newer = Observation {
        stop: StopRequest::Requested,
        ..BEFORE
    };
    record(&mut source, newer);
    deliver(&mut handoff, &source, &studio);
    assert_eq!(
        handoff.commit(&source, &target),
        Err(Error::AwaitingObservation)
    );
    assert_eq!(
        handoff.view(&studio),
        Present::Selected(View::Observed(newer))
    );
    assert_eq!(handoff.view(&target), Present::Staged);
    deliver(&mut handoff, &source, &target);
    handoff.commit(&source, &target).unwrap();
    assert_eq!(
        handoff.view(&target),
        Present::Selected(View::Observed(newer))
    );
}

#[test]
fn simultaneous_prepares_have_one_candidate_and_failure_leaves_prior_selected() {
    let mut source = source();
    record(&mut source, BEFORE);
    let mut handoff = Handoff::new(&source);
    let studio = select(&mut handoff, &source, Presentation::Studio, BEFORE);
    let owner = Mutex::new(handoff);
    let barrier = Barrier::new(2);
    let race = |surface| {
        barrier.wait();
        owner.lock().unwrap().prepare(&source, surface)
    };
    let (a, b) = thread::scope(|scope| {
        let a = scope.spawn(|| race(Presentation::Floating));
        let b = scope.spawn(|| race(Presentation::Tray));
        (a.join().unwrap(), b.join().unwrap())
    });
    let winner = match (a, b) {
        (Ok(ticket), Err(Error::AnotherTargetPending))
        | (Err(Error::AnotherTargetPending), Ok(ticket)) => ticket,
        _ => panic!("exactly one pending target"),
    };
    let mut owner = owner.into_inner().unwrap();
    assert_eq!(
        owner.view(&studio),
        Present::Selected(View::Observed(BEFORE))
    );
    assert_eq!(owner.view(&winner), Present::Staged);
    assert!(owner.abort(&winner)); // Trusted host reports its replacement failed to prepare.
    assert_eq!(owner.view(&winner), Present::Detached);
    assert_eq!(
        owner.view(&studio),
        Present::Selected(View::Observed(BEFORE))
    );
}

#[test]
fn observed_terminal_can_move_and_lost_surface_recovers_without_running_again() {
    let mut source = source();
    let mut handoff = Handoff::new(&source);
    let studio = handoff.prepare(&source, Presentation::Studio).unwrap();
    handoff.ready(&studio).unwrap();
    assert!(source.capture(studio.binding()).is_none());
    assert_eq!(
        handoff.commit(&source, &studio),
        Err(Error::AwaitingObservation)
    );

    let mut slot = None;
    let control = StopSignal::default().control();
    let run_deadline = Deadline::after(Duration::from_secs(30)).unwrap();
    portable_text::execute(
        Request {
            workflow: TRIM,
            revision_hash: source.identity().revision,
            inputs: &HashMap::new(),
            control: &control,
            deadline: run_deadline,
        },
        &mut slot,
    )
    .unwrap();
    let completed = Observation {
        terminal: Some(Terminal::Completed),
        ..BEFORE
    };
    record(&mut source, completed); // Only after the real one-action host returned.
    deliver(&mut handoff, &source, &studio);
    handoff.commit(&source, &studio).unwrap();

    let abandoned = handoff.prepare(&source, Presentation::Floating).unwrap();
    deliver(&mut handoff, &source, &abandoned);
    handoff.ready(&abandoned).unwrap();
    assert!(handoff.disconnect(&studio));
    assert_eq!(handoff.view(&studio), Present::Detached);
    assert_eq!(handoff.view(&abandoned), Present::Detached);
    assert_eq!(
        handoff.commit(&source, &abandoned),
        Err(Error::StaleAttachment)
    );
    let tray = select(&mut handoff, &source, Presentation::Tray, completed);
    assert_eq!(
        handoff.view(&tray),
        Present::Selected(View::Observed(completed))
    );
    assert_eq!(source.identity().revision, identity().revision);
    assert_eq!(control.check(), Ok(()));
    assert!(!run_deadline.remaining().is_zero());
    assert_eq!(slot.unwrap().value, "Đơn/2026/08");
}

#[test]
fn revoked_expired_and_dropped_sources_do_not_allow_a_transfer_or_replay() {
    for (reason, view) in [
        (Retirement::Disconnected, View::Disconnected),
        (Retirement::Revoked, View::Revoked),
    ] {
        let mut origin = source();
        record(&mut origin, BEFORE);
        let mut handoff = Handoff::new(&origin);
        let studio = select(&mut handoff, &origin, Presentation::Studio, BEFORE);
        let pending = handoff.prepare(&origin, Presentation::Tray).unwrap();
        let packet = origin.capture(pending.binding()).unwrap();
        handoff.ready(&pending).unwrap();
        let successor = source(); // Same external run metadata, distinct source instance.
        assert_eq!(
            handoff.commit(&successor, &pending),
            Err(Error::DifferentSource)
        );
        assert_eq!(
            handoff.view(&studio),
            Present::Selected(View::Observed(BEFORE))
        );
        origin.retire(reason);
        assert!(!handoff.deliver(&pending, packet.clone()));
        assert_eq!(
            handoff.commit(&origin, &pending),
            Err(Error::SourceUnavailable)
        );
        assert_eq!(handoff.view(&studio), Present::Selected(view));
        assert!(handoff.abort(&pending));
        assert!(matches!(
            handoff.prepare(&origin, Presentation::Tray),
            Err(Error::SourceUnavailable)
        ));

        assert!(matches!(
            handoff.prepare(&successor, Presentation::Tray),
            Err(Error::DifferentSource)
        ));
        let mut recovery = Handoff::new(&successor);
        let new = recovery.prepare(&successor, Presentation::Tray).unwrap();
        assert!(!recovery.deliver(&new, packet));
        assert!(successor.capture(pending.binding()).is_none());
    }

    let mut to_drop = source();
    record(&mut to_drop, BEFORE);
    let mut handoff = Handoff::new(&to_drop);
    let studio = select(&mut handoff, &to_drop, Presentation::Studio, BEFORE);
    drop(to_drop);
    assert_eq!(handoff.view(&studio), Present::Selected(View::Disconnected));

    let cutoff = Deadline::after(Duration::from_millis(250)).unwrap();
    let mut expiring = Source::new(identity(), cutoff);
    record(&mut expiring, BEFORE);
    let mut handoff = Handoff::new(&expiring);
    let studio = select(&mut handoff, &expiring, Presentation::Studio, BEFORE);
    let pending = handoff.prepare(&expiring, Presentation::Floating).unwrap();
    deliver(&mut handoff, &expiring, &pending);
    handoff.ready(&pending).unwrap();
    thread::sleep(cutoff.remaining());
    assert_eq!(
        handoff.commit(&expiring, &pending),
        Err(Error::SourceUnavailable)
    );
    assert_eq!(handoff.view(&studio), Present::Selected(View::Expired));
}

#[test]
fn concurrent_retirement_and_final_swap_are_serialized_by_the_source_owner() {
    let mut source = source();
    record(&mut source, BEFORE);
    let mut handoff = Handoff::new(&source);
    let studio = select(&mut handoff, &source, Presentation::Studio, BEFORE);
    let floating = handoff.prepare(&source, Presentation::Floating).unwrap();
    handoff.ready(&floating).unwrap();
    deliver(&mut handoff, &source, &floating);
    let host = Mutex::new((source, handoff));
    let barrier = Barrier::new(2);
    let outcome = thread::scope(|scope| {
        let retire = scope.spawn(|| {
            barrier.wait();
            host.lock().unwrap().0.retire(Retirement::Disconnected);
        });
        let commit = scope.spawn(|| {
            barrier.wait();
            let (source, handoff) = &mut *host.lock().unwrap();
            handoff.commit(source, &floating)
        });
        retire.join().unwrap();
        commit.join().unwrap()
    });
    let (_, handoff) = host.into_inner().unwrap();
    match outcome {
        Ok(()) => {
            assert_eq!(handoff.view(&studio), Present::Detached);
            assert_eq!(
                handoff.view(&floating),
                Present::Selected(View::Disconnected)
            );
        }
        Err(Error::SourceUnavailable) => {
            assert_eq!(handoff.view(&studio), Present::Selected(View::Disconnected));
            assert_eq!(handoff.view(&floating), Present::Staged);
        }
        _ => panic!("unexpected selection result"),
    }
}
