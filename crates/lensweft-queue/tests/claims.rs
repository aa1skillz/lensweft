use lensweft_queue::{admit, initialize, Binding, ClaimError, Coordinator, Employee, Lease};
use rusqlite::Connection;
use std::{fs, path::PathBuf, sync::Barrier, thread, time::Duration};

const QUEUE: &str = "entry";
const REV: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROFILE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const WORKER: &str = "fixture-worker-incarnation-1";
const LEASE_MS: i64 = 60_000;

struct TestDb(PathBuf);

impl TestDb {
    fn new(test: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("lensweft-{test}-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn open(&self) -> Connection {
        Connection::open(self.0.join("queue.sqlite3")).unwrap()
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn binding(queue_id: &str) -> Binding<'_> {
    Binding {
        queue_id,
        workflow_id: "employee-form",
        revision_hash: REV,
        profile_hash: PROFILE,
    }
}

fn employee(id: &str) -> Employee<'_> {
    Employee {
        id,
        name: "Nhân viên mẫu",
        start_month: "01/2026",
        amount: "1250.50",
    }
}

fn seed(db: &mut Connection) -> i64 {
    initialize(db).unwrap();
    admit(db, &binding(QUEUE), &[employee("002"), employee("001")]).unwrap()[0].item_id
}

fn assert_stale(coordinator: &Coordinator, db: &mut Connection, lease: &Lease) {
    assert!(matches!(
        coordinator.renew(db, lease, LEASE_MS * 2),
        Err(ClaimError::StaleLease)
    ));
    assert!(matches!(
        coordinator.report_uncertain(db, lease),
        Err(ClaimError::StaleLease)
    ));
}

#[test]
fn concurrent_connections_commit_one_claim_in_admission_order() {
    let file = TestDb::new("claim-race");
    let mut db = file.open();
    let first = seed(&mut db);
    let coordinator = Coordinator::start_epoch(&mut db).unwrap();
    let start = Barrier::new(2);
    let claim = |worker| {
        let mut independent = file.open();
        start.wait();
        coordinator
            .claim_next(&mut independent, QUEUE, worker, LEASE_MS)
            .unwrap()
    };
    let winner = thread::scope(|scope| {
        let background = scope.spawn(|| claim("fixture-worker-incarnation-2"));
        let foreground = claim(WORKER);
        match (foreground, background.join().unwrap()) {
            (Some(claim), None) | (None, Some(claim)) => claim,
            _ => panic!("exactly one connection must claim work"),
        }
    });
    assert_eq!(winner.lease.item_id, first);
    assert_eq!(winner.lease.generation, 1);
    assert_eq!(winner.item.employee_id, "002");
    let outstanding = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap();
    assert_eq!(outstanding.lease, winner.lease);
    assert!(!outstanding.needs_reconciliation);
    let count: i64 = db
        .query_row("SELECT count(*) FROM employee_work_attempt_v1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 1);

    let other = admit(&mut db, &binding("second"), &[employee("002")]).unwrap()[0].item_id;
    let claim = coordinator
        .claim_next(&mut db, "second", "fixture-worker-incarnation-3", LEASE_MS)
        .unwrap()
        .unwrap();
    assert_eq!(claim.lease.item_id, other);
}

#[test]
fn mutations_check_every_fence_field_and_renewal_replaces_the_deadline() {
    let mut db = Connection::open_in_memory().unwrap();
    seed(&mut db);
    let coordinator = Coordinator::start_epoch(&mut db).unwrap();
    let lease = coordinator
        .claim_next(&mut db, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap()
        .lease;
    for stale in [
        Lease {
            item_id: lease.item_id + 1,
            ..lease.clone()
        },
        Lease {
            epoch: "another-epoch".to_owned(),
            ..lease.clone()
        },
        Lease {
            worker_incarnation: "another-worker".to_owned(),
            ..lease.clone()
        },
        Lease {
            generation: lease.generation + 1,
            ..lease.clone()
        },
        Lease {
            expires_at_ms: lease.expires_at_ms + 1,
            ..lease.clone()
        },
    ] {
        assert_stale(&coordinator, &mut db, &stale);
        assert!(matches!(
            coordinator.quarantine_lost(&mut db, &stale),
            Err(ClaimError::StaleLease)
        ));
    }
    assert!(matches!(
        coordinator.quarantine_lost(&mut db, &lease),
        Err(ClaimError::LeaseStillActive)
    ));
    assert!(matches!(
        coordinator.renew(&mut db, &lease, 0),
        Err(ClaimError::InvalidLeaseDuration)
    ));
    let renewed = coordinator.renew(&mut db, &lease, LEASE_MS * 2).unwrap();
    assert!(renewed.expires_at_ms > lease.expires_at_ms);
    assert_eq!(renewed.generation, lease.generation);
    assert_stale(&coordinator, &mut db, &lease);
    assert_eq!(
        Coordinator::outstanding(&db, QUEUE).unwrap().unwrap().lease,
        renewed
    );
    coordinator.report_uncertain(&mut db, &renewed).unwrap();
    assert_stale(&coordinator, &mut db, &renewed);
    assert!(
        Coordinator::outstanding(&db, QUEUE)
            .unwrap()
            .unwrap()
            .needs_reconciliation
    );
}

#[test]
fn same_epoch_timeout_after_reopen_only_allows_quarantine() {
    let file = TestDb::new("claim-expiry");
    let mut db = file.open();
    seed(&mut db);
    let coordinator = Coordinator::start_epoch(&mut db).unwrap();
    let lease = coordinator
        .claim_next(&mut db, QUEUE, WORKER, 1)
        .unwrap()
        .unwrap()
        .lease;
    drop(db);
    thread::sleep(Duration::from_millis(20));
    let mut reopened = file.open();
    initialize(&reopened).unwrap();
    assert_stale(&coordinator, &mut reopened, &lease);
    assert!(coordinator
        .claim_next(&mut reopened, QUEUE, "replacement", LEASE_MS)
        .unwrap()
        .is_none());
    let outstanding = Coordinator::outstanding(&reopened, QUEUE).unwrap().unwrap();
    assert_eq!(outstanding.lease, lease);
    assert!(!outstanding.needs_reconciliation);
    coordinator
        .quarantine_lost(&mut reopened, &outstanding.lease)
        .unwrap();
    drop(reopened);

    let mut reopened = file.open();
    let quarantined = Coordinator::outstanding(&reopened, QUEUE).unwrap().unwrap();
    assert_eq!(quarantined.lease, lease);
    assert!(quarantined.needs_reconciliation);
    assert_stale(&coordinator, &mut reopened, &lease);
    assert!(coordinator
        .claim_next(&mut reopened, QUEUE, "replacement", LEASE_MS)
        .unwrap()
        .is_none());
}

#[test]
fn restart_fences_old_coordinator_and_worker_before_expiry() {
    let file = TestDb::new("claim-restart");
    let mut db = file.open();
    seed(&mut db);
    let original = Coordinator::start_epoch(&mut db).unwrap();
    let lease = original
        .claim_next(&mut db, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap()
        .lease;
    drop(db);

    let mut reopened = file.open();
    let current = Coordinator::start_epoch(&mut reopened).unwrap();
    assert!(matches!(
        original.claim_next(&mut reopened, QUEUE, WORKER, LEASE_MS),
        Err(ClaimError::StaleEpoch)
    ));
    assert!(matches!(
        original.renew(&mut reopened, &lease, LEASE_MS),
        Err(ClaimError::StaleEpoch)
    ));
    assert!(matches!(
        original.report_uncertain(&mut reopened, &lease),
        Err(ClaimError::StaleEpoch)
    ));
    assert!(matches!(
        original.quarantine_lost(&mut reopened, &lease),
        Err(ClaimError::StaleEpoch)
    ));
    assert_stale(&current, &mut reopened, &lease);
    assert!(current
        .claim_next(&mut reopened, QUEUE, "replacement", LEASE_MS)
        .unwrap()
        .is_none());
    let outstanding = Coordinator::outstanding(&reopened, QUEUE).unwrap().unwrap();
    assert_eq!(outstanding.lease, lease);
    current
        .quarantine_lost(&mut reopened, &outstanding.lease)
        .unwrap();
    assert!(
        Coordinator::outstanding(&reopened, QUEUE)
            .unwrap()
            .unwrap()
            .needs_reconciliation
    );
}

#[test]
fn claim_commit_failure_rolls_back_the_attempt_and_keeps_the_first_item_pending() {
    let file = TestDb::new("claim-rollback");
    let mut db = file.open();
    let first = seed(&mut db);
    let coordinator = Coordinator::start_epoch(&mut db).unwrap();
    db.execute_batch(
        "CREATE TABLE fault_parent(id INTEGER PRIMARY KEY);
         CREATE TABLE fault_child(id INTEGER REFERENCES fault_parent(id) DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER fail_attempt_commit AFTER INSERT ON employee_work_attempt_v1
         BEGIN INSERT INTO fault_child VALUES (NEW.item_id); END;",
    ).unwrap();
    assert!(matches!(
        coordinator.claim_next(&mut db, QUEUE, WORKER, LEASE_MS),
        Err(ClaimError::Storage(_))
    ));
    assert!(db.is_autocommit());
    drop(db);

    let mut reopened = file.open();
    assert!(Coordinator::outstanding(&reopened, QUEUE)
        .unwrap()
        .is_none());
    reopened
        .execute_batch("DROP TRIGGER fail_attempt_commit")
        .unwrap();
    let claim = coordinator
        .claim_next(&mut reopened, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap();
    assert_eq!(claim.lease.item_id, first);
    assert_eq!(claim.lease.generation, 1);
}

#[test]
fn v1_migration_is_atomic_and_preserves_ids_payload_and_deduplication() {
    let file = TestDb::new("claim-upgrade");
    let db = file.open();
    db.execute_batch(
        "CREATE TABLE employee_work_item_v1 (
            id INTEGER PRIMARY KEY,
            queue_id TEXT NOT NULL, employee_id TEXT NOT NULL,
            name TEXT NOT NULL, start_month TEXT NOT NULL, amount TEXT NOT NULL,
            workflow_id TEXT NOT NULL, revision_hash TEXT NOT NULL, profile_hash TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'pending' CHECK (state = 'pending'),
            UNIQUE(queue_id, employee_id)
         ) STRICT;
         CREATE INDEX employee_work_attempt_v1 ON employee_work_item_v1(id);",
    )
    .unwrap();
    let row = employee("002");
    db.execute(
        "INSERT INTO employee_work_item_v1 VALUES (41, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending')",
        rusqlite::params![
            QUEUE,
            row.id,
            row.name,
            row.start_month,
            row.amount,
            binding(QUEUE).workflow_id,
            REV,
            PROFILE
        ],
    )
    .unwrap();
    assert!(initialize(&db).is_err());
    let added: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE name IN ('employee_queue_coordinator_v1', 'employee_work_item_queue_order_v1')",
        [], |row| row.get(0),
    ).unwrap();
    assert_eq!(added, 0);
    db.execute_batch("DROP INDEX employee_work_attempt_v1")
        .unwrap();
    drop(db);

    let mut reopened = file.open();
    initialize(&reopened).unwrap();
    initialize(&reopened).unwrap();
    let admission = admit(
        &mut reopened,
        &binding(QUEUE),
        &[employee("002"), employee("001")],
    )
    .unwrap();
    assert_eq!(admission[0].item_id, 41);
    assert!(!admission[0].inserted);
    assert!(admission[1].inserted);
    let coordinator = Coordinator::start_epoch(&mut reopened).unwrap();
    let claim = coordinator
        .claim_next(&mut reopened, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap();
    assert_eq!(claim.lease.item_id, 41);
    assert_eq!(claim.item.queue_id, QUEUE);
    assert_eq!(claim.item.employee_id, row.id);
    assert_eq!(claim.item.name, row.name);
    assert_eq!(claim.item.start_month, row.start_month);
    assert_eq!(claim.item.amount, row.amount);
    assert_eq!(claim.item.workflow_id, binding(QUEUE).workflow_id);
    assert_eq!(claim.item.revision_hash, REV);
    assert_eq!(claim.item.profile_hash, PROFILE);
    let duplicate = admit(&mut reopened, &binding(QUEUE), &[employee("002")]).unwrap();
    assert_eq!(duplicate[0], admission[0]);
}

#[test]
fn read_only_queue_projection_separates_epoch_loss_from_durable_attention() {
    use lensweft_queue::{AttemptObservation, LeaseClock, QueueObservation};

    let file = TestDb::new("observation");
    let mut db = file.open();
    let item_id = seed(&mut db);
    let owner = Coordinator::start_epoch(&mut db).unwrap();
    let mut reader = Connection::open_with_flags(
        file.0.join("queue.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let empty = QueueObservation {
        restore_quarantined: false,
        outstanding: None,
    };
    assert_eq!(owner.observe_queue(&mut reader, QUEUE).unwrap(), empty);
    let lease = owner
        .claim_next(&mut db, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap()
        .lease;
    let observed = |lease_clock, needs_reconciliation| QueueObservation {
        restore_quarantined: false,
        outstanding: Some(AttemptObservation {
            item_id,
            generation: 1,
            lease_clock,
            needs_reconciliation,
        }),
    };
    assert_eq!(owner.observe_queue(&mut reader, "other").unwrap(), empty);
    assert_eq!(
        owner.observe_queue(&mut reader, QUEUE).unwrap(),
        observed(LeaseClock::BeforeDeadline, false)
    );
    let current = Coordinator::start_epoch(&mut db).unwrap();
    assert!(matches!(
        owner.observe_queue(&mut reader, QUEUE),
        Err(ClaimError::StaleEpoch)
    ));
    assert_eq!(
        current.observe_queue(&mut reader, QUEUE).unwrap(),
        observed(LeaseClock::OtherEpoch, false)
    );
    current.quarantine_lost(&mut db, &lease).unwrap();
    assert_eq!(
        current.observe_queue(&mut reader, QUEUE).unwrap(),
        observed(LeaseClock::OtherEpoch, true)
    );
    assert!(current
        .claim_next(&mut db, QUEUE, "replacement", LEASE_MS)
        .unwrap()
        .is_none());
    assert_eq!(reader.total_changes(), 0);
    assert!(reader.is_autocommit());
}

#[test]
fn restore_and_observation_failures_are_not_an_idle_queue() {
    let file = TestDb::new("observation-restore");
    let mut db = file.open();
    seed(&mut db);
    let current = Coordinator::quarantine_restore(&mut db).unwrap();
    let snapshot = current.observe_queue(&mut db, QUEUE).unwrap();
    assert!(snapshot.restore_quarantined);
    assert_eq!(snapshot.outstanding, None);
    assert!(matches!(
        current.observe_queue(&mut db, ""),
        Err(ClaimError::InvalidIdentity)
    ));
    db.pragma_update(None, "user_version", 999).unwrap();
    assert!(matches!(
        current.observe_queue(&mut db, QUEUE),
        Err(ClaimError::DurableStoreRequired)
    ));
    assert!(db.is_autocommit());
}

#[test]
fn ambiguous_outstanding_history_is_not_reduced_to_one_worker() {
    let file = TestDb::new("observation-ambiguous");
    let mut db = file.open();
    seed(&mut db);
    let current = Coordinator::start_epoch(&mut db).unwrap();
    current
        .claim_next(&mut db, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap();
    // Model an inconsistent legacy snapshot with two unresolved generations.
    db.execute("INSERT INTO employee_work_attempt_v1
                (item_id, generation, epoch, worker_incarnation, claimed_at_ms, expires_at_ms, state)
                SELECT item_id, 2, epoch, 'other-worker', claimed_at_ms, expires_at_ms, state
                FROM employee_work_attempt_v1", []).unwrap();
    assert!(matches!(
        current.observe_queue(&mut db, QUEUE),
        Err(ClaimError::Storage(
            rusqlite::Error::QueryReturnedMoreThanOneRow
        ))
    ));
    assert!(db.is_autocommit());
}

#[test]
fn live_worker_attention_does_not_require_a_timeout() {
    let file = TestDb::new("observation-live-attention");
    let mut db = file.open();
    seed(&mut db);
    let current = Coordinator::start_epoch(&mut db).unwrap();
    let lease = current
        .claim_next(&mut db, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap()
        .lease;
    current.report_uncertain(&mut db, &lease).unwrap();
    let attempt = current
        .observe_queue(&mut db, QUEUE)
        .unwrap()
        .outstanding
        .unwrap();
    assert_eq!(
        attempt.lease_clock,
        lensweft_queue::LeaseClock::BeforeDeadline
    );
    assert!(attempt.needs_reconciliation);
    assert_stale(&current, &mut db, &lease);
}

impl TestDb {
    fn read_only(&self) -> Connection {
        Connection::open_with_flags(
            self.0.join("queue.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap()
    }
}

#[test]
fn scoped_reader_requires_read_permission_and_an_independent_read_only_session() {
    use std::sync::Arc;
    let file = TestDb::new("reader-permission");
    let mut db = file.open();
    seed(&mut db);
    let owner = Arc::new(Coordinator::start_epoch(&mut db).unwrap());
    assert!(owner
        .queue_reader(file.read_only(), QUEUE, |_| false)
        .is_none());
    assert!(owner.queue_reader(file.open(), QUEUE, |_| true).is_none());
    let stale = file.read_only();
    stale
        .execute_batch("BEGIN; SELECT * FROM employee_work_item_v1")
        .unwrap();
    assert!(owner.queue_reader(stale, QUEUE, |_| true).is_none());
    let reader = owner
        .queue_reader(file.read_only(), QUEUE, |q| q == QUEUE)
        .unwrap();
    assert!(reader.observe().unwrap().outstanding.is_none());
    drop(owner);
    assert!(!reader.permitted());
    assert!(reader.observe().is_none());
}

#[test]
fn scoped_reader_refuses_revocation_during_observation_and_never_changes_history() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let file = TestDb::new("reader-revocation");
    let mut db = file.open();
    seed(&mut db);
    let owner = Arc::new(Coordinator::start_epoch(&mut db).unwrap());
    owner
        .claim_next(&mut db, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap();
    let original = Coordinator::outstanding(&db, QUEUE).unwrap();
    let version = || {
        db.query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    // Allow binding and starting the read but revoke before disclosure.
    let calls = AtomicUsize::new(0);
    let reader = owner
        .queue_reader(file.read_only(), QUEUE, move |_| {
            calls.fetch_add(1, Ordering::SeqCst) != 2
        })
        .unwrap();
    assert!(reader.observe().is_none());
    assert!(!reader.permitted());
    let reader = owner
        .queue_reader(file.read_only(), QUEUE, |_| true)
        .unwrap();
    assert!(reader.observe().unwrap().outstanding.is_some());
    assert_eq!(Coordinator::outstanding(&db, QUEUE).unwrap(), original);
    assert_eq!(version(), before);
}

#[test]
fn scoped_reader_rejects_wrong_store_stale_owner_and_ambiguous_history() {
    use std::sync::Arc;
    let file = TestDb::new("reader-epoch");
    let other = TestDb::new("reader-other");
    let mut db = file.open();
    seed(&mut db);
    let mut unrelated = other.open();
    seed(&mut unrelated);
    let _unrelated = Coordinator::start_epoch(&mut unrelated).unwrap();
    let owner = Arc::new(Coordinator::start_epoch(&mut db).unwrap());
    let reader = owner
        .queue_reader(file.read_only(), QUEUE, |_| true)
        .unwrap();
    let wrong = owner
        .queue_reader(other.read_only(), QUEUE, |_| true)
        .unwrap();
    assert!(wrong.observe().is_none());
    owner
        .claim_next(&mut db, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap();
    let next = Arc::new(Coordinator::start_epoch(&mut db).unwrap());
    assert!(reader.observe().is_none());
    let replacement = next
        .queue_reader(file.read_only(), QUEUE, |_| true)
        .unwrap();
    assert_eq!(
        replacement
            .observe()
            .unwrap()
            .outstanding
            .unwrap()
            .lease_clock,
        lensweft_queue::LeaseClock::OtherEpoch
    );
    db.execute("INSERT INTO employee_work_attempt_v1
                (item_id, generation, epoch, worker_incarnation, claimed_at_ms, expires_at_ms, state)
                SELECT item_id, 2, epoch, 'other-worker', claimed_at_ms, expires_at_ms, state
                FROM employee_work_attempt_v1", []).unwrap();
    assert!(replacement.observe().is_none());
}

#[test]
fn busy_reader_requires_a_fresh_observation_but_revoked_reader_stays_retired() {
    use rusqlite::{ErrorCode, TransactionBehavior};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    let file = TestDb::new("reader-busy");
    let mut db = file.open();
    seed(&mut db);
    let owner = Arc::new(Coordinator::start_epoch(&mut db).unwrap());
    let lease = owner
        .claim_next(&mut db, QUEUE, WORKER, LEASE_MS)
        .unwrap()
        .unwrap()
        .lease;
    let active = owner
        .queue_reader(file.read_only(), QUEUE, |q| q == QUEUE)
        .unwrap();
    let allowed = Arc::new(AtomicBool::new(true));
    let permission = Arc::clone(&allowed);
    let revoked = owner
        .queue_reader(file.read_only(), QUEUE, move |q| {
            q == QUEUE && permission.load(Ordering::SeqCst)
        })
        .unwrap();
    let previous = active.observe().unwrap();
    assert!(!previous.outstanding.as_ref().unwrap().needs_reconciliation);
    assert_eq!(revoked.observe().unwrap(), previous);

    // Hold a real writer lock on the private rollback-journal fixture. Prove
    // contention independently of the reader's deliberately opaque error.
    let mut witness = file.read_only();
    witness.busy_timeout(Duration::ZERO).unwrap();
    let lock = db
        .transaction_with_behavior(TransactionBehavior::Exclusive)
        .unwrap();
    assert!(matches!(
        owner.observe_queue(&mut witness, QUEUE),
        Err(ClaimError::Storage(e)) if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
    ));
    assert!(active.observe().is_none());
    assert!(revoked.observe().is_none());
    assert!(active.permitted());
    assert!(revoked.permitted());
    allowed.store(false, Ordering::SeqCst);
    assert!(!revoked.permitted());
    lock.rollback().unwrap();

    // Unavailability was neither an empty queue nor the previous snapshot.
    // Only a new read by the retained session may surface the changed fact.
    owner.report_uncertain(&mut db, &lease).unwrap();
    let current = active.observe().unwrap().outstanding.unwrap();
    assert_eq!(current.item_id, lease.item_id);
    assert_eq!(current.generation, lease.generation);
    assert!(current.needs_reconciliation);

    // A later policy allowance cannot resurrect the old binding.
    allowed.store(true, Ordering::SeqCst);
    assert!(!revoked.permitted());
    assert!(revoked.observe().is_none());
    let unresolved = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap();
    assert_eq!(unresolved.lease, lease);
    assert!(unresolved.needs_reconciliation);
}
