//! One action can be cancelled without stopping its run. After Stop, only a
//! separately approved run can deliver. No receipt or queued sample is reused.
#![cfg(any(target_os = "linux", windows))]

mod support;

use lensweft_runtime::{
    csv::host::{prepare, DisplayApproval},
    ReadError, ReadRequest,
};
use lensweft_wait::{StopSignal, WaitError};
use std::sync::{Arc, Weak};
use support::Fixture;

#[test]
fn cancelled_and_stopped_samples_drop_before_a_fresh_run_delivers() {
    let fixture = Fixture::new(b"id,note\n007,private");
    let wire = fixture.wire("csv.read");
    let approve = |run: &StopSignal| {
        let grant = Arc::new(fixture.grant(&wire));
        let display = DisplayApproval::from_authority(fixture.key(&wire), &grant, &[true]).unwrap();
        let control = Arc::new(run.control());
        let request = ReadRequest {
            control: &control,
            ..fixture.request(&wire, &grant)
        };
        let mut witness = Weak::new();
        let queued = prepare(request, Some(&display), |bound, _| {
            let sample = Arc::new(bound.value.rows()[0].cells().to_vec());
            witness = Arc::downgrade(&sample);
            Some(sample)
        })
        .unwrap()
        .queue(grant.clone(), control.clone())
        .unwrap();
        assert_eq!(witness.strong_count(), 1);
        (control, queued, witness)
    };

    let run = StopSignal::default();
    let (first, cancelled, discarded) = approve(&run);
    let (second, stopped, pending) = approve(&run);
    first.cancel();
    assert!(cancelled.belongs_to(&first));
    assert_eq!(
        cancelled.release(),
        Err(ReadError::Wait(WaitError::Cancelled))
    );
    assert!(discarded.upgrade().is_none());
    assert!(second.check().is_ok());
    assert_eq!(pending.strong_count(), 1);

    run.stop();
    assert!(stopped.belongs_to(&second));
    assert_eq!(stopped.release(), Err(ReadError::Wait(WaitError::Stopped)));
    assert!(pending.upgrade().is_none());

    let (next, fresh, _) = approve(&StopSignal::default());
    assert!(fresh.belongs_to(&next));
    assert_eq!(fresh.release().unwrap().as_slice(), ["007", "[redacted]"]);
    assert_eq!(run.control().check(), Err(WaitError::Stopped));
    assert_eq!(std::fs::read(&fixture.path).unwrap(), fixture.bytes);
}
