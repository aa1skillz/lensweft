use super::{
    host::{Delivery, Denied, Fault, Owner, Work},
    Connection, Evidence, RunIdentity, StopProgress, Terminal, TerminalKind,
};
use crate::{portable_text as leaf, Bound};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use std::{
    sync::{mpsc, Barrier},
    thread,
    time::Duration,
};

pub(super) type Text = Bound<String>;
const TRIM: &[u8] = include_bytes!("../../examples/text/trim.lwflow");
const TRIM_PIN: [u8; 32] = [
    0xef, 0x4e, 0x7d, 0xa4, 0x4e, 0xe4, 0xbb, 0x02, 0xa2, 0xd5, 0xa7, 0xbb, 0xe5, 0x24, 0x20, 0x18,
    0x8d, 0x32, 0x6c, 0xdf, 0xdb, 0x2a, 0x5a, 0x78, 0xe2, 0x80, 0x81, 0x34, 0x39, 0x29, 0xc5, 0x1b,
];

fn end() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

pub(super) fn start(owner: &Owner<Text>, deadline: Deadline) -> Work<&'static [u8]> {
    owner
        .start(owner.select(TRIM_PIN).unwrap(), TRIM, deadline)
        .unwrap()
}

pub(super) fn stage(work: Work<&[u8]>) -> Delivery<Text> {
    work.stage(invoke)
}

fn invoke(
    workflow: &[u8],
    revision_hash: [u8; 32],
    control: &WaitControl,
    deadline: Deadline,
) -> Result<Text, Fault> {
    let mut candidate = None;
    leaf::execute(
        leaf::Request {
            workflow,
            revision_hash,
            inputs: &Default::default(),
            control,
            deadline,
        },
        &mut candidate,
    )
    .map_err(|error| match error {
        leaf::Error::Wait(wait) => Fault::Wait(wait),
        leaf::Error::StaleRevision => Fault::StaleRevision,
        _ => Fault::Refused,
    })?;
    candidate.ok_or(Fault::Refused)
}

fn staged(owner: &Owner<Text>) -> (RunIdentity, Delivery<Text>) {
    let work = start(owner, end());
    let id = work.identity();
    let ready = stage(work);
    assert!(owner.result(id).unwrap().is_none());
    (id, ready)
}

pub(super) fn terminal(kind: TerminalKind, evidence: Evidence) -> Terminal {
    Terminal { kind, evidence }
}

pub(super) fn published(owner: &Owner<Text>, id: RunIdentity) {
    let value = owner.result(id).unwrap().unwrap();
    assert_eq!(value.node_id.as_str(), "cleanCode");
    assert_eq!(value.destination.as_str(), "trimmed");
    assert_eq!(value.value, "Đơn/2026/08");
}

#[test]
fn intent_can_lose_to_publication_but_accepted_stop_wins() {
    for accept in [false, true] {
        let owner = Owner::default();
        let (id, ready) = staged(&owner);
        assert_eq!(owner.status(id).unwrap().stop, StopProgress::Unrequested);
        let request = owner.request_stop(id).unwrap();
        let status = owner.status(id).unwrap();
        assert_eq!(status.stop, StopProgress::Requested);
        assert_eq!(status.terminal, None);
        if accept {
            owner.accept_stop(request).unwrap();
            owner.accept_stop(request).unwrap();
            let status = owner.status(id).unwrap();
            assert_eq!(status.stop, StopProgress::Accepted);
            assert_eq!(status.terminal, None);
            assert!(owner.result(id).unwrap().is_none());
        }
        let decided = owner.compare_and_publish(&ready).unwrap();
        if accept {
            assert_eq!(
                decided,
                terminal(TerminalKind::ObservedStop, Evidence::OwnerGate)
            );
            assert!(owner.result(id).unwrap().is_none());
        } else {
            assert_eq!(
                decided,
                terminal(TerminalKind::Completed, Evidence::Adapter)
            );
            published(&owner, id);
        }
        assert_eq!(owner.status(id).unwrap().terminal, Some(decided));
        assert_eq!(owner.accept_stop(request), Err(Denied::Terminal));
        assert_eq!(owner.compare_and_publish(&ready), Err(Denied::Terminal));
    }
}

#[test]
fn adapter_stop_and_other_leaf_errors_are_not_publication() {
    let owner = Owner::default();
    let work = start(&owner, end());
    let id = work.identity();
    owner.accept_stop(owner.request_stop(id).unwrap()).unwrap();
    assert_eq!(
        owner.compare_and_publish(&stage(work)),
        Ok(terminal(TerminalKind::ObservedStop, Evidence::Adapter))
    );
    assert!(owner.result(id).unwrap().is_none());

    let work = owner
        .start(owner.select([0x44; 32]).unwrap(), TRIM, end())
        .unwrap();
    let id = work.identity();
    assert_eq!(
        owner.compare_and_publish(&stage(work)),
        Ok(terminal(TerminalKind::StaleRevision, Evidence::Adapter))
    );
    assert!(owner.result(id).unwrap().is_none());
}

#[test]
fn old_selection_and_attempt_tickets_are_fenced_even_for_equal_bytes() {
    let owner = Owner::default();
    let (old, ready) = staged(&owner);
    let stop = owner.request_stop(old).unwrap();
    owner.select([0x37; 32]).unwrap();
    let fresh = owner.select(TRIM_PIN).unwrap();
    let work = owner.start(fresh, TRIM, end()).unwrap();
    let now = work.identity();
    assert_eq!(old.revision, now.revision);
    assert_ne!(old.run, now.run);
    assert_eq!(owner.compare_and_publish(&ready), Err(Denied::Stale));
    assert_eq!(owner.accept_stop(stop), Err(Denied::Stale));
    assert_eq!(owner.disconnect(old), Err(Denied::Stale));
    assert!(matches!(owner.start(fresh, TRIM, end()), Err(Denied::Busy)));
    let previous = stage(work);
    owner.compare_and_publish(&previous).unwrap();
    published(&owner, now);

    let next = owner.start(fresh, TRIM, end()).unwrap();
    let id = next.identity();
    assert_eq!(now.run, id.run);
    assert_ne!(now.attempt, id.attempt);
    assert_eq!(owner.compare_and_publish(&previous), Err(Denied::Stale));
    assert!(owner.result(id).unwrap().is_none());
    owner.compare_and_publish(&stage(next)).unwrap();
    published(&owner, id);
}

#[test]
fn lost_connection_tombstones_pending_delivery_and_never_auto_replays() {
    let lost = Owner::default();
    let (id, ready) = staged(&lost);
    let stop = lost.request_stop(id).unwrap();
    lost.accept_stop(stop).unwrap();
    lost.disconnect(id).unwrap();
    assert_eq!(
        lost.status(id).unwrap(),
        super::Status {
            identity: id,
            connection: Connection::Disconnected,
            stop: StopProgress::Accepted,
            terminal: None,
        }
    );
    assert_eq!(lost.accept_stop(stop), Err(Denied::Disconnected));
    assert_eq!(lost.compare_and_publish(&ready), Err(Denied::Disconnected));
    assert_eq!(lost.select(TRIM_PIN), Err(Denied::Disconnected));
    assert!(matches!(lost.result(id), Err(Denied::Disconnected)));

    // Only a separately authorized new effect-free attempt, not recovery
    // of the old permit, result or selection. No claim about external effects.
    let replacement = Owner::default();
    let (fresh, current) = staged(&replacement);
    assert_ne!(fresh, id);
    assert_eq!(replacement.compare_and_publish(&ready), Err(Denied::Stale));
    replacement.compare_and_publish(&current).unwrap();
    published(&replacement, fresh);
}

#[test]
fn disconnect_does_not_rewrite_an_already_committed_terminal() {
    let owner = Owner::default();
    let (id, ready) = staged(&owner);
    let recorded = owner.compare_and_publish(&ready).unwrap();
    published(&owner, id);
    owner.disconnect(id).unwrap();
    assert_eq!(owner.status(id).unwrap().terminal, Some(recorded));
    assert!(matches!(owner.result(id), Err(Denied::Disconnected)));
    assert_eq!(owner.compare_and_publish(&ready), Err(Denied::Disconnected));
}

#[test]
fn expiry_uses_the_original_deadline_after_leaf_staging() {
    let owner = Owner::default();
    let deadline = Deadline::after(Duration::from_secs(1)).unwrap();
    let work = start(&owner, deadline);
    let id = work.identity();
    let ready = stage(work);
    thread::sleep(deadline.remaining());
    assert!(deadline.remaining().is_zero());
    assert_eq!(
        owner.compare_and_publish(&ready),
        Ok(terminal(TerminalKind::TimedOut, Evidence::OwnerGate))
    );
    assert!(owner.result(id).unwrap().is_none());
    let selected = owner.select(TRIM_PIN).unwrap();
    assert!(matches!(
        owner.start(selected, TRIM, deadline),
        Err(Denied::Wait(WaitError::TimedOut))
    ));
}

#[test]
fn simultaneous_stop_acceptance_and_publish_agree_on_one_order() {
    let owner = Owner::default();
    let (id, ready) = staged(&owner);
    let stop = owner.request_stop(id).unwrap();
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        let accept = scope.spawn(|| {
            barrier.wait();
            owner.accept_stop(stop)
        });
        barrier.wait();
        let recorded = owner.compare_and_publish(&ready).unwrap();
        match accept.join().unwrap() {
            Ok(()) => {
                assert_eq!(
                    recorded,
                    terminal(TerminalKind::ObservedStop, Evidence::OwnerGate)
                );
                assert!(owner.result(id).unwrap().is_none());
            }
            Err(Denied::Terminal) => {
                assert_eq!(
                    recorded,
                    terminal(TerminalKind::Completed, Evidence::Adapter)
                );
                published(&owner, id);
            }
            other => panic!("unexpected acceptance {other:?}"),
        }
    });
}

#[test]
fn simultaneous_duplicate_deliveries_produce_one_terminal() {
    let owner = Owner::default();
    let (id, ready) = staged(&owner);
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        let submit = || {
            barrier.wait();
            owner.compare_and_publish(&ready)
        };
        let other = scope.spawn(submit);
        let first = submit();
        assert!(matches!(
            (first, other.join().unwrap()),
            (Ok(_), Err(Denied::Terminal)) | (Err(Denied::Terminal), Ok(_))
        ));
    });
    published(&owner, id);
}

#[test]
fn simultaneous_disconnect_and_delivery_never_release_a_lost_result() {
    let owner = Owner::default();
    let (id, ready) = staged(&owner);
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        let lose = scope.spawn(|| {
            barrier.wait();
            owner.disconnect(id)
        });
        barrier.wait();
        let outcome = owner.compare_and_publish(&ready);
        lose.join().unwrap().unwrap();
        let status = owner.status(id).unwrap();
        assert_eq!(status.connection, Connection::Disconnected);
        match outcome {
            Ok(t) => assert_eq!(status.terminal, Some(t)),
            Err(Denied::Disconnected) => assert_eq!(status.terminal, None),
            other => panic!("unexpected result {other:?}"),
        }
        assert!(matches!(owner.result(id), Err(Denied::Disconnected)));
    });
}

#[test]
fn a_callback_waiting_outside_the_owner_lock_cannot_publish_after_disconnect() {
    let owner = Owner::default();
    let work = start(&owner, end());
    let id = work.identity();
    let entered = Barrier::new(2);
    let released = Barrier::new(2);
    thread::scope(|scope| {
        let entered = &entered;
        let released = &released;
        let stage = scope.spawn(move || {
            work.stage(|workflow, revision_hash, control, deadline| {
                entered.wait();
                released.wait();
                let mut slot = None;
                let result = leaf::execute(
                    leaf::Request {
                        workflow,
                        revision_hash,
                        inputs: &Default::default(),
                        control,
                        deadline,
                    },
                    &mut slot,
                );
                assert!(slot.is_none());
                assert_eq!(result, Err(leaf::Error::Wait(WaitError::Cancelled)));
                Err(Fault::Wait(WaitError::Cancelled))
            })
        });
        entered.wait();
        owner.disconnect(id).unwrap();
        released.wait();
        let late = stage.join().unwrap();
        assert_eq!(owner.compare_and_publish(&late), Err(Denied::Disconnected));
        let status = owner.status(id).unwrap();
        assert_eq!(status.stop, StopProgress::Unrequested);
        assert_eq!(status.terminal, None);
    });
}

#[test]
fn accepted_stop_is_not_quiescence_while_the_real_leaf_callback_is_held() {
    let owner = Owner::default();
    let deadline = end();
    let work = start(&owner, deadline);
    let id = work.identity();
    assert!(!owner.producer_quiesced(id).unwrap());
    let (entered, waiting) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    thread::scope(|scope| {
        let producer = scope.spawn(move || {
            work.stage(move |wire, pin, control, actual_deadline| {
                assert_eq!(actual_deadline, deadline);
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(5)).unwrap();
                invoke(wire, pin, control, actual_deadline)
            })
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();

        let intent = owner.request_stop(id).unwrap();
        assert_eq!(owner.status(id).unwrap().stop, StopProgress::Requested);
        assert!(!owner.producer_quiesced(id).unwrap());
        owner.accept_stop(intent).unwrap();
        assert_eq!(owner.status(id).unwrap().stop, StopProgress::Accepted);
        assert!(!owner.producer_quiesced(id).unwrap());
        assert_eq!(owner.status(id).unwrap().terminal, None);

        release.send(()).unwrap();
        let observed = producer.join().unwrap();
        assert!(owner.producer_quiesced(id).unwrap());
        assert_eq!(owner.status(id).unwrap().terminal, None);
        assert!(owner.result(id).unwrap().is_none());
        assert_eq!(
            owner.compare_and_publish(&observed),
            Ok(terminal(TerminalKind::ObservedStop, Evidence::Adapter))
        );
        assert_eq!(owner.compare_and_publish(&observed), Err(Denied::Terminal));
    });
}

#[test]
fn an_unused_or_unwound_work_permit_cannot_manufacture_a_terminal() {
    let owner = Owner::<Text>::default();
    for panic_in_stage in [false, true] {
        let selected = owner.select(TRIM_PIN).unwrap();
        let work = owner.start(selected, TRIM, end()).unwrap();
        let id = work.identity();
        let stop = owner.request_stop(id).unwrap();
        assert!(!owner.producer_quiesced(id).unwrap());
        if panic_in_stage {
            let failure = std::panic::catch_unwind(move || -> Delivery<Text> {
                work.stage(|_, _, _, _| panic!("fixture adapter unwinds"))
            });
            assert!(failure.is_err());
        } else {
            drop(work);
        }
        assert!(owner.producer_quiesced(id).unwrap());
        owner.accept_stop(stop).unwrap();
        assert_eq!(owner.status(id).unwrap().terminal, None);
        assert!(owner.result(id).unwrap().is_none());
        assert!(matches!(
            owner.start(selected, TRIM, end()),
            Err(Denied::Busy)
        ));
    }
}

#[test]
fn quiescence_is_same_attempt_only_and_disappears_on_disconnect() {
    let owner = Owner::default();
    let (old, late) = staged(&owner);
    assert!(owner.producer_quiesced(old).unwrap());
    let fresh = start(&owner, end());
    let id = fresh.identity();
    assert_eq!(owner.producer_quiesced(old), Err(Denied::Stale));
    assert_eq!(owner.compare_and_publish(&late), Err(Denied::Stale));
    assert!(!owner.producer_quiesced(id).unwrap());
    owner.disconnect(id).unwrap();
    let after = stage(fresh);
    assert_eq!(owner.producer_quiesced(id), Err(Denied::Disconnected));
    assert_eq!(owner.status(id).unwrap().terminal, None);
    assert_eq!(owner.compare_and_publish(&after), Err(Denied::Disconnected));
}
