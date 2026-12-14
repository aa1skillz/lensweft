//! A projected CSV is still private to its pending handoff. The live
//! authority can change *after* prepare returns, before queue consumes it.
#![cfg(any(target_os = "linux", windows))]

mod support;

use lensweft_runtime::{
    csv::host::{prepare, DisplayApproval},
    ReadError, ReadGrant, ReadRequest,
};
use lensweft_wait::{StopSignal, WaitControl, WaitError};
use std::sync::{Arc, Weak};
use support::Fixture;

fn refuse_at_handoff(
    invalidate: impl FnOnce(&ReadGrant, &DisplayApproval<'_>, &WaitControl, &StopSignal),
    expected: ReadError,
) {
    let f = Fixture::new(b"invoice,note\n007,private");
    let wire = f.wire("csv.read");
    let key = f.key(&wire);
    let grant = Arc::new(f.grant(&wire));
    let display = DisplayApproval::from_authority(f.key(&wire), &grant, &[true]).unwrap();
    let stop = StopSignal::default();
    let control = Arc::new(stop.control());
    let request = ReadRequest {
        control: &control,
        ..f.request(&wire, &grant)
    };
    // Keep only a non-owning probe: refusal must drop, not park, the sample.
    let mut probe = Weak::new();
    let pending = prepare(request, Some(&display), |bound, _| {
        let cells = bound.value.rows()[0].cells();
        assert_eq!(cells, ["007", "[redacted]"]);
        let sample = Arc::new(cells[0].clone());
        probe = Arc::downgrade(&sample);
        Some(sample)
    })
    .unwrap();
    assert_eq!(probe.strong_count(), 1);
    invalidate(&grant, &display, &control, &stop);

    // A separate, explicitly approved synthetic read has identical key
    // material and display mask. It cannot authorize the older projection.
    assert!(key == f.key(&wire));
    let fresh = Arc::new(f.grant(&wire));
    let policy = DisplayApproval::from_authority(key, &fresh, &[true]).unwrap();
    let next = Arc::new(StopSignal::default().control());
    let current = prepare(
        ReadRequest {
            control: &next,
            ..f.request(&wire, &fresh)
        },
        Some(&policy),
        |bound, _| Some(bound.value.rows()[0].cells().to_vec()),
    )
    .unwrap()
    .queue(fresh.clone(), next.clone())
    .unwrap();

    // Both arguments are the original Arcs, not mismatched siblings.
    // The rejection must happen here, not later at QueuedDisplay::release.
    let result = pending.queue(grant.clone(), control.clone());
    assert_eq!(probe.strong_count(), 0);
    assert_eq!(result.err(), Some(expected));
    assert_eq!(current.release().unwrap(), ["007", "[redacted]"]);
    assert_eq!(std::fs::read(&f.path).unwrap(), f.bytes);
}

#[test]
fn renewed_read_does_not_revive_revoked_pending_read_or_display() {
    refuse_at_handoff(|read, _, _, _| read.revoke(), ReadError::Denied);
    refuse_at_handoff(|_, display, _, _| display.revoke(), ReadError::Denied);
}

#[test]
fn interrupted_original_control_refuses_transfer_even_with_a_live_successor() {
    refuse_at_handoff(
        |_, _, control, _| control.cancel(),
        ReadError::Wait(WaitError::Cancelled),
    );
    refuse_at_handoff(
        |_, _, _, stop| stop.stop(),
        ReadError::Wait(WaitError::Stopped),
    );
    refuse_at_handoff(
        |_, _, control, stop| {
            control.cancel();
            stop.stop();
        },
        ReadError::Wait(WaitError::Stopped),
    );
}
