use super::super::worker::{self, Mode, Report};
use super::*;
use std::{os::unix::process::ExitStatusExt, time::Instant};

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn all_ledgers_via_isolated_decoder() {
    let mut pack = private_pack();
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    let control = StopSignal::default().control();
    for (case, span, rows) in [
        ("normal", None, 3),
        ("edge", Some("A1:B9"), 8),
        ("identity", Some("A1:B5"), 4),
    ] {
        for side in ["invoices", "payments"] {
            let name = format!("b02-{case}-{side}");
            let (source, expected) = oracle(&name);
            let selected = crate::selection::select(&name, "Ledger", span).unwrap();
            let read = read(&node, &target, selected);
            let active = Cell::new(true);
            let current = || active.get();
            let mut auth = authority(source, &control);
            auth.exact_range = span;
            auth.key.resource_digest = resource(source, span);
            auth.current = &current;
            let mut slot = None;
            let mut report = Report::default();
            bind_with(&mut pack, read, Some(&auth), &mut slot, |p, r, c| {
                worker::import(p, r, c, Mode::Read, &mut report, || {
                    assert!(worker::SLOT.try_lock().is_err());
                })
            })
            .unwrap();
            assert!(report.started && report.progress && report.reaped.unwrap().success());
            assert!(worker::SLOT.try_lock().is_ok());
            let bound = slot.unwrap();
            assert_eq!(bound.node_id, node);
            assert_eq!(bound.destination, target.id);
            let actual = bound
                .value
                .inspect(|table| {
                    assert_eq!(table.exact_range, span);
                    digest(table, source, rows)
                })
                .unwrap();
            assert_eq!(actual, expected);
            active.set(false);
            assert_eq!(bound.value.inspect(|_| 0), Err(Reject::Stale));
        }
    }
    println!("Worker: 6/6 successful exits and reaps, 72/72 cells agree with independent oracle; 6/6 late revocations denied");
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn uncooperative_child_is_terminated_and_reaped() {
    let mut pack = private_pack();
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    let source = oracle("b02-normal-invoices").0;
    let read = read(&node, &target, request(source, false, 3));
    for expected in [
        Reject::Interrupted(WaitError::Cancelled),
        Reject::Interrupted(WaitError::Stopped),
        Reject::Stale,
        Reject::Interrupted(WaitError::TimedOut),
    ] {
        let stop = StopSignal::default();
        let control = stop.control();
        let active = Cell::new(true);
        let current = || active.get();
        let mut auth = authority(source, &control);
        auth.current = &current;
        let start = Instant::now();
        auth.deadline = Deadline::after(Duration::from_millis(750)).unwrap();
        let mut slot = None;
        let mut report = Report::default();
        let observed = Cell::new(None);
        let result = bind_with(&mut pack, read, Some(&auth), &mut slot, |p, r, c| {
            worker::import(p, r, c, Mode::Stall, &mut report, || {
                // Actual IPC barrier, not a guess about process startup timing.
                observed.set(Some(Instant::now()));
                match expected {
                    Reject::Interrupted(WaitError::Cancelled) => control.cancel(),
                    Reject::Interrupted(WaitError::Stopped) => stop.stop(),
                    Reject::Stale => active.set(false),
                    Reject::Interrupted(WaitError::TimedOut) => {}
                    _ => unreachable!(),
                }
            })
        });
        let elapsed = start.elapsed();
        let since_progress = observed
            .get()
            .expect("worker must have reached the barrier")
            .elapsed();
        assert_eq!(result, Err(expected));
        assert!(slot.is_none());
        assert_eq!(report.reaped.unwrap().signal(), Some(9));
        assert!(worker::SLOT.try_lock().is_ok());
        assert!(elapsed < Duration::from_secs(3));
        if matches!(result, Err(Reject::Interrupted(WaitError::TimedOut))) {
            assert!(auth.deadline.remaining().is_zero());
        }
        println!("Worker: {result:?}; SIGKILL + reaped, no assignment; start-to-reap={elapsed:?}, barrier-to-reap={since_progress:?}");
    }
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn rejects_missing_scope_busy_slot_and_bad_replies() {
    let mut pack = private_pack();
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    let control = StopSignal::default().control();
    let source = oracle("b02-normal-invoices").0;
    let read = read(&node, &target, request(source, false, 3));
    let mut auth = authority(source, &control);
    let mut slot = None;
    let mut report = Report::default();
    auth.snapshot_consent = false;
    assert_eq!(
        bind_with(&mut pack, read, Some(&auth), &mut slot, |p, r, c| {
            worker::import(p, r, c, Mode::Read, &mut report, || {})
        }),
        Err(Reject::Scope)
    );
    auth.snapshot_consent = true;
    let held = worker::SLOT.try_lock().unwrap();
    assert_eq!(
        bind_with(&mut pack, read, Some(&auth), &mut slot, |p, r, c| {
            worker::import(p, r, c, Mode::Read, &mut report, || {})
        }),
        Err(Reject::Busy)
    );
    drop(held);
    assert!(!report.started && slot.is_none());
    for (mode, denial) in [
        (Mode::Crash, Reject::Worker),
        (Mode::ExitAfterReply, Reject::Worker),
        (Mode::WrongJob, Reject::Stale),
        (Mode::WrongWorkbook, Reject::Stale),
        (Mode::WrongCells, Reject::Stale),
        (Mode::Truncated, Reject::Worker),
        (Mode::Oversize, Reject::Limit),
    ] {
        let mut report = Report::default();
        let result = bind_with(&mut pack, read, Some(&auth), &mut slot, |p, r, c| {
            worker::import(p, r, c, mode, &mut report, || {})
        });
        assert_eq!(result, Err(denial), "{mode:?}");
        assert!(slot.is_none() && report.started && report.reaped.is_some());
        assert!(worker::SLOT.try_lock().is_ok());
        if matches!(mode, Mode::Crash | Mode::ExitAfterReply) {
            assert_eq!(report.reaped.unwrap().code(), Some(42));
        }
        println!("Worker: {mode:?} -> {result:?}; reaped, no assignment");
    }
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn reaped_and_verified_is_still_not_permission_to_assign() {
    let mut pack = private_pack();
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    let control = StopSignal::default().control();
    let source = oracle("b02-identity-payments").0;
    let read = read(&node, &target, request(source, true, 4));
    let live = Cell::new(true);
    let current = || live.get();
    let auth = Authorization {
        current: &current,
        ..authority(source, &control)
    };
    let mut slot = None;
    let mut report = Report::default();
    let result = bind_with(&mut pack, read, Some(&auth), &mut slot, |p, r, c| {
        let verified = worker::import(p, r, c, Mode::Read, &mut report, || {})?;
        assert!(report.reaped.unwrap().success());
        live.set(false);
        Ok(verified)
    });
    assert_eq!(result, Err(Reject::Stale));
    assert!(slot.is_none());
    println!("Worker: clean, verified, reaped, then revoked before final assignment; slot empty");
}
