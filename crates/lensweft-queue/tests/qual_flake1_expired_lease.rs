//! QUALIFICATION ONLY (branch claude/windows-timing-flakes-qual). Not for merge.
//!
//! Reproduces the pre-a9e6f58 wall-clock version of
//! `expired_lease_cannot_dispatch_or_complete_even_with_a_matching_receipt`.
//! The old test claimed a 1500 ms lease from the real monotonic clock and then
//! called `prepare_employee_save(...).unwrap()` (old employee_save.rs:86).
//! If the claim -> lease check gap reaches 1500 ms the prepare returns
//! `StaleLease` and the setup unwrap panics before the assertion under test runs.
use lensweft_queue::{
    admit, initialize, initialize_employee_target, Binding, Claim, ClaimError, Coordinator,
    Employee,
};
use rusqlite::Connection;
use std::{
    env,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

const OLD_LEASE_MS: i64 = 1500;

fn seed(dir: &Path) -> (Connection, Coordinator, Claim, PathBuf) {
    let mut db = Connection::open(dir.join("queue.sqlite3")).unwrap();
    initialize(&db).unwrap();
    let target = dir.join("target.sqlite3");
    initialize_employee_target(&target).unwrap();
    let employee = |id| Employee {
        id,
        name: "Synthetic",
        start_month: "01/2026",
        amount: "1.50",
    };
    let binding = Binding {
        queue_id: "entry",
        workflow_id: "employee:v1",
        revision_hash: &"a".repeat(64),
        profile_hash: &"b".repeat(64),
    };
    admit(&mut db, &binding, &[employee("002"), employee("2")]).unwrap();
    let coordinator = Coordinator::start_epoch(&mut db).unwrap();
    let claim = coordinator
        .claim_next(&mut db, "entry", "worker", OLD_LEASE_MS)
        .unwrap()
        .unwrap();
    (db, coordinator, claim, target)
}

fn stall() -> Duration {
    Duration::from_millis(
        env::var("QUAL_SETUP_STALL_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
    )
}

/// Old setup path: real clock, 1500 ms lease. Prints the claim -> prepare gap.
/// With QUAL_SETUP_STALL_MS >= 1500 this must fail exactly like the Dec 20 run:
/// `called Result::unwrap() on an Err value: StaleLease` at the setup prepare.
#[test]
fn old_wall_clock_setup_prepare_within_lease() {
    let dir = tempdir().unwrap();
    let (mut db, coordinator, claim, target) = seed(dir.path());
    let claimed = Instant::now();
    thread::sleep(stall());
    let result = coordinator.prepare_employee_save(&mut db, &claim.lease, &target);
    let gap = claimed.elapsed().as_millis();
    println!(
        "QUAL gap_ms={gap} lease_ms={OLD_LEASE_MS} result={}",
        match &result {
            Ok(_) => "ok".to_string(),
            Err(e) => format!("{e:?}"),
        }
    );
    if let Err(ClaimError::StaleLease) = result {
        panic!("old setup prepare saw StaleLease after {gap} ms (lease {OLD_LEASE_MS} ms)");
    }
    result.unwrap();
}
