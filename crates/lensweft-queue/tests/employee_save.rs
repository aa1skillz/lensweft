use lensweft_queue::{
    admit, initialize, initialize_employee_target, stage_queue_restore, Binding, Claim, ClaimError,
    Coordinator, Employee, Lease, RestoreError, SaveOutcome, SavePermit,
};
use rusqlite::{Connection, OpenFlags};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

const QUEUE: &str = "entry";
const LIVE: i64 = 60_000;

fn open(dir: &Path) -> Connection {
    Connection::open(dir.join("queue.sqlite3")).unwrap()
}

fn seed_pending(dir: &Path) -> (Connection, Coordinator, PathBuf) {
    let mut db = open(dir);
    initialize(&db).unwrap();
    let target = dir.join("target.sqlite3");
    initialize_employee_target(&target).unwrap();
    let employee = |id| Employee {
        id,
        name: "  Nhân \"A\"\n",
        start_month: "01/2026",
        amount: "001.50",
    };
    let binding = Binding {
        queue_id: QUEUE,
        workflow_id: "employee:v1",
        revision_hash: &"a".repeat(64),
        profile_hash: &"b".repeat(64),
    };
    admit(&mut db, &binding, &[employee("002"), employee("2")]).unwrap();
    let coord = Coordinator::start_epoch(&mut db).unwrap();
    (db, coord, target)
}

fn seed(dir: &Path, lease_ms: i64) -> (Connection, Coordinator, Claim, PathBuf) {
    let (mut db, coord, target) = seed_pending(dir);
    let claim = coord
        .claim_next(&mut db, QUEUE, "worker", lease_ms)
        .unwrap()
        .unwrap();
    (db, coord, claim, target)
}

fn blocked(coordinator: &Coordinator, db: &mut Connection) {
    assert!(coordinator
        .claim_next(db, QUEUE, "other", LIVE)
        .unwrap()
        .is_none());
}

fn count(target: &Path) -> i64 {
    Connection::open(target)
        .unwrap()
        .query_row("SELECT count(*) FROM records", [], |r| r.get(0))
        .unwrap()
}

fn state(db: &Connection, lease: &Lease) -> (String, Option<i64>) {
    db.query_row(
        "SELECT a.state, s.target_record_id FROM employee_work_attempt_v1 a
         LEFT JOIN employee_save_v1 s USING(item_id, generation)
         WHERE a.item_id=?1 AND a.generation=?2",
        (lease.item_id, lease.generation),
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn prepare(
    coordinator: &Coordinator,
    db: &mut Connection,
    lease: &Lease,
    target: &Path,
) -> SavePermit {
    coordinator
        .prepare_employee_save(db, lease, target)
        .unwrap()
}

#[test]
fn save_uses_exact_admission_and_advances_only_after_independent_verification() {
    let dir = tempdir().unwrap();
    let (mut db, coordinator, mut claim, target) = seed(dir.path(), LIVE);
    let lease = claim.lease;
    claim.item.employee_id = "2".into();
    claim.item.name.clear();
    claim.item.revision_hash.clear();
    let grant = prepare(&coordinator, &mut db, &lease, &target);
    let reader = open(dir.path());
    let (receipt, digest): (String, String) = reader
        .query_row(
            "SELECT receipt, lower(hex(request_digest))
         FROM employee_save_v1 WHERE verified_at IS NULL",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        digest,
        "899c3012174228fc9e35471e0e3838a95879e08a50d6ae647ad16486fad86def"
    );
    assert_eq!(count(&target), 0);
    assert!(db
        .execute("UPDATE employee_work_item_v1 SET amount='1.50'", [])
        .is_err());
    assert!(matches!(
        coordinator.prepare_employee_save(&mut db, &lease, &target),
        Err(ClaimError::SaveAlreadyPrepared)
    ));
    grant.dispatch(&coordinator, &mut db, &target).unwrap();
    let row: (String, String, String) = Connection::open(&target)
        .unwrap()
        .query_row(
            "SELECT business_key,payload,receipt FROM records",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        (
            "002".into(),
            r#"["  Nhân \"A\"\n","01/2026","001.50"]"#.into(),
            receipt
        )
    );
    blocked(&coordinator, &mut db);
    assert_eq!(state(&reader, &lease), ("processing".into(), None));
    assert_eq!(
        coordinator
            .verify_employee_save(&mut db, &lease, &target)
            .unwrap(),
        SaveOutcome::Verified {
            target_record_id: 1
        }
    );
    assert_eq!(state(&reader, &lease), ("succeeded".into(), Some(1)));
    assert!(matches!(
        coordinator.verify_employee_save(&mut db, &lease, &target),
        Err(ClaimError::StaleLease)
    ));
    assert_eq!(
        coordinator
            .claim_next(&mut db, QUEUE, "other", LIVE)
            .unwrap()
            .unwrap()
            .item
            .employee_id,
        "2"
    );
}

#[test]
fn commit_faults_never_release_an_uncommitted_grant_or_partial_completion() {
    let dir = tempdir().unwrap();
    let (mut db, coordinator, claim, target) = seed(dir.path(), LIVE);
    let lease = claim.lease;
    db.execute_batch(
        "CREATE TABLE parent(id INTEGER PRIMARY KEY);
         CREATE TABLE child(id INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER fail_intent AFTER INSERT ON employee_save_v1
         BEGIN INSERT INTO child VALUES(1); END;",
    )
    .unwrap();
    assert!(matches!(
        coordinator.prepare_employee_save(&mut db, &lease, &target),
        Err(ClaimError::Storage(_))
    ));
    assert_eq!(count(&target), 0);
    assert_eq!(
        db.query_row("SELECT count(*) FROM employee_save_v1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    db.execute_batch(
        "DROP TRIGGER fail_intent;
         CREATE TRIGGER fail_completion AFTER UPDATE OF state ON employee_work_attempt_v1
         WHEN NEW.state='succeeded' BEGIN INSERT INTO child VALUES(1); END;",
    )
    .unwrap();
    prepare(&coordinator, &mut db, &lease, &target)
        .dispatch(&coordinator, &mut db, &target)
        .unwrap();
    assert!(matches!(
        coordinator.verify_employee_save(&mut db, &lease, &target),
        Err(ClaimError::Storage(_))
    ));
    drop(db);
    let mut db = open(dir.path());
    blocked(&coordinator, &mut db);
    assert_eq!(state(&db, &lease), ("processing".into(), None));
    assert!(matches!(
        coordinator.prepare_employee_save(&mut db, &lease, &target),
        Err(ClaimError::SaveAlreadyPrepared)
    ));
    db.execute_batch("DROP TRIGGER fail_completion").unwrap();
    assert_eq!(
        coordinator
            .verify_employee_save(&mut db, &lease, &target)
            .unwrap(),
        SaveOutcome::Verified {
            target_record_id: 1
        }
    );
    assert_eq!(count(&target), 1);
}

fn cap_queue_pages(db: &Connection) -> i64 {
    let pages: i64 = db
        .pragma_query_value(None, "page_count", |row| row.get(0))
        .unwrap();
    let free_pages: i64 = db
        .pragma_query_value(None, "freelist_count", |row| row.get(0))
        .unwrap();
    assert_eq!(free_pages, 0, "fixture must require new pages for growth");
    let cap: i64 = db
        .pragma_update_and_check(None, "max_page_count", pages, |row| row.get(0))
        .unwrap();
    assert_eq!(cap, pages);
    cap
}

fn assert_sqlite_full(result: Result<SaveOutcome, ClaimError>) {
    match result {
        Err(ClaimError::Storage(rusqlite::Error::SqliteFailure(error, _))) => {
            assert_eq!(error.extended_code, rusqlite::ffi::SQLITE_FULL);
        }
        other => panic!("expected SQLITE_FULL from the queue writer, got {other:?}"),
    }
}

#[test]
fn sqlite_full_during_intent_prevents_external_save() {
    let dir = tempdir().unwrap();
    let (mut db, coordinator, claim, target) = seed(dir.path(), LIVE);
    // The trigger requests real page growth in the queue transaction. The
    // 128 KiB payload cannot fit in its empty root page, even at 64 KiB/page.
    db.execute_batch(
        "CREATE TABLE fault_growth(payload BLOB NOT NULL);
         CREATE TRIGGER grow_on_intent AFTER INSERT ON employee_save_v1
         BEGIN INSERT INTO fault_growth VALUES(zeroblob(131072)); END;",
    )
    .unwrap();
    cap_queue_pages(&db);

    assert_sqlite_full(coordinator.save_employee(&mut db, &claim.lease, &target));
    assert_eq!(count(&target), 0);
    drop(db);
    let mut db = open(dir.path());
    assert_eq!(state(&db, &claim.lease), ("processing".into(), None));
    assert_eq!(
        db.query_row("SELECT count(*) FROM employee_save_v1", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    blocked(&coordinator, &mut db);
}

#[test]
fn sqlite_full_after_external_save_blocks_replay_until_fresh_reconciliation() {
    let dir = tempdir().unwrap();
    let (mut db, coordinator, claim, target) = seed(dir.path(), LIVE);
    let lease = claim.lease;
    db.execute_batch(
        "CREATE TABLE fault_growth(payload BLOB NOT NULL);
         CREATE TRIGGER grow_on_completion AFTER UPDATE OF state ON employee_work_attempt_v1
         WHEN NEW.state='succeeded'
         BEGIN INSERT INTO fault_growth VALUES(zeroblob(131072)); END;",
    )
    .unwrap();
    prepare(&coordinator, &mut db, &lease, &target)
        .dispatch(&coordinator, &mut db, &target)
        .unwrap();
    assert_eq!(count(&target), 1);
    let spent_intent = |db: &Connection| -> [String; 5] {
        db.query_row(
            "SELECT receipt, hex(request_digest), target_file_id, intended_at, permit_spent_at
             FROM employee_save_v1 WHERE item_id=?1 AND generation=?2",
            (lease.item_id, lease.generation),
            |row| {
                Ok([
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ])
            },
        )
        .unwrap()
    };
    let original = spent_intent(&db);
    let cap = cap_queue_pages(&db);

    // The completion transaction writes the checkpoint before this trigger
    // requests growth during the terminal attempt update.
    assert_sqlite_full(coordinator.verify_employee_save(&mut db, &lease, &target));
    {
        let reader = open(dir.path());
        assert_eq!(state(&reader, &lease), ("processing".into(), None));
        assert_eq!(spent_intent(&reader), original);
        let unverified: bool = reader
            .query_row(
                "SELECT verified_at IS NULL FROM employee_save_v1 WHERE item_id=?1",
                [lease.item_id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(unverified);
    }
    blocked(&coordinator, &mut db);
    assert!(matches!(
        coordinator.save_employee(&mut db, &lease, &target),
        Err(ClaimError::SaveAlreadyPrepared)
    ));
    assert_eq!(count(&target), 1);

    // Reopening restores room to grow. Leave the trigger installed so recovery
    // must commit the same completion writes, including the bounded allocation.
    drop(db);
    let mut db = open(dir.path());
    let restored_cap: i64 = db
        .pragma_query_value(None, "max_page_count", |row| row.get(0))
        .unwrap();
    assert!(restored_cap > cap);
    let current = Coordinator::start_epoch(&mut db).unwrap();
    let outstanding = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap();
    assert_eq!(outstanding.lease, lease);
    blocked(&current, &mut db);
    current.quarantine_lost(&mut db, &lease).unwrap();
    assert_eq!(
        state(&open(dir.path()), &lease),
        ("needs_reconciliation".into(), None)
    );
    blocked(&current, &mut db);
    assert_eq!(
        current
            .reconcile_employee_save(&mut db, &lease, &target)
            .unwrap(),
        SaveOutcome::Verified {
            target_record_id: 1
        }
    );

    drop(db);
    let mut db = open(dir.path());
    assert_eq!(state(&db, &lease), ("succeeded".into(), Some(1)));
    assert_eq!(spent_intent(&db), original);
    assert_eq!(
        current
            .claim_next(&mut db, QUEUE, "replacement", LIVE)
            .unwrap()
            .unwrap()
            .item
            .employee_id,
        "2"
    );
    assert_eq!(count(&target), 1);
}

#[test]
fn ambiguous_or_unavailable_evidence_persists_attention_without_replay() {
    let cases = [
        ("DELETE FROM records", 0),
        ("UPDATE records SET operation_id='different'", 1),
        (
            "INSERT INTO records(business_key,payload,receipt,operation_id)
          SELECT 'other', 'mismatch', 'unrelated', operation_id FROM records",
            2,
        ),
        ("UPDATE records SET receipt='foreign'", 1),
        ("UPDATE records SET business_key='2'", 1),
        ("UPDATE records SET payload='different'", 1),
        (
            "INSERT INTO records(business_key,payload,receipt)
           SELECT business_key,payload,receipt FROM records",
            2,
        ),
        (
            "INSERT INTO records(business_key,payload,receipt) VALUES('002','other','foreign')",
            2,
        ),
        (
            "INSERT INTO records(business_key,payload,receipt)
           SELECT 'wrong key',payload,receipt FROM records",
            2,
        ),
        (
            "ALTER TABLE records RENAME COLUMN receipt TO lost_receipt",
            1,
        ),
        ("snapshot", 1),
        ("missing", 1),
    ];
    for (mutation, rows) in cases {
        let dir = tempdir().unwrap();
        let (mut db, coordinator, claim, target) = seed(dir.path(), LIVE);
        let lease = claim.lease;
        prepare(&coordinator, &mut db, &lease, &target)
            .dispatch(&coordinator, &mut db, &target)
            .unwrap();
        let other = dir.path().join("original.sqlite3");
        match mutation {
            "snapshot" => {
                let snapshot = dir.path().join("snapshot.sqlite3");
                Connection::open(&target)
                    .unwrap()
                    .execute("VACUUM INTO ?1", [snapshot.to_str().unwrap()])
                    .unwrap();
                fs::rename(&target, &other).unwrap();
                fs::rename(snapshot, &target).unwrap();
            }
            "missing" => fs::rename(&target, &other).unwrap(),
            sql => {
                Connection::open(&target)
                    .unwrap()
                    .execute_batch(sql)
                    .unwrap();
            }
        }
        assert_eq!(
            coordinator
                .verify_employee_save(&mut db, &lease, &target)
                .unwrap(),
            SaveOutcome::Attention,
            "{mutation}"
        );
        drop(db);
        let mut db = open(dir.path());
        let current = Coordinator::start_epoch(&mut db).unwrap();
        assert_eq!(
            current
                .reconcile_employee_save(&mut db, &lease, &target)
                .unwrap(),
            SaveOutcome::Attention,
            "{mutation}"
        );
        assert_eq!(state(&db, &lease), ("needs_reconciliation".into(), None));
        assert!(matches!(
            current.prepare_employee_save(&mut db, &lease, &target),
            Err(ClaimError::StaleLease | ClaimError::TargetUnavailable)
        ));
        blocked(&current, &mut db);
        assert_eq!(
            count(if mutation == "missing" {
                &other
            } else {
                &target
            }),
            rows
        );
        if mutation == "missing" {
            assert!(!target.exists());
        }
    }
}

#[test]
fn loss_before_or_after_save_recovers_from_durable_facts_in_a_new_process_epoch() {
    const DIR: &str = "LENSWEFT_TEST_SAVE_CRASH_DIR";
    const PHASE: &str = "LENSWEFT_TEST_SAVE_CRASH_PHASE";
    if let Some(dir) = env::var_os(DIR) {
        let (mut db, coordinator, claim, target) = seed(Path::new(&dir), LIVE);
        let permit = prepare(&coordinator, &mut db, &claim.lease, &target);
        if env::var(PHASE).unwrap() == "saved" {
            permit.dispatch(&coordinator, &mut db, &target).unwrap();
        }
        process::exit(57);
    }
    for phase in ["intent", "saved"] {
        let dir = tempdir().unwrap();
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "loss_before_or_after_save_recovers_from_durable_facts_in_a_new_process_epoch",
            ])
            .env(DIR, dir.path())
            .env(PHASE, phase)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(57), "{output:?}");
        let mut db = open(dir.path());
        initialize(&db).unwrap();
        let target = dir.path().join("target.sqlite3");
        let current = Coordinator::start_epoch(&mut db).unwrap();
        let lease = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap().lease;
        assert_eq!(state(&db, &lease), ("processing".into(), None));
        assert!(matches!(
            current.verify_employee_save(&mut db, &lease, &target),
            Err(ClaimError::StaleLease)
        ));
        blocked(&current, &mut db);
        current.quarantine_lost(&mut db, &lease).unwrap();
        let verdict = current
            .reconcile_employee_save(&mut db, &lease, &target)
            .unwrap();
        drop(db);
        let mut db = open(dir.path());
        if phase == "saved" {
            assert_eq!(
                verdict,
                SaveOutcome::Verified {
                    target_record_id: 1
                }
            );
            assert_eq!(state(&db, &lease), ("succeeded".into(), Some(1)));
            assert_eq!(
                current
                    .claim_next(&mut db, QUEUE, "replacement", LIVE)
                    .unwrap()
                    .unwrap()
                    .item
                    .employee_id,
                "2"
            );
            assert_eq!(count(&target), 1);
        } else {
            assert_eq!(verdict, SaveOutcome::Attention);
            assert_eq!(state(&db, &lease), ("needs_reconciliation".into(), None));
            blocked(&current, &mut db);
            assert_eq!(count(&target), 0);
        }
    }
}

#[test]
fn relq_03_recovers_after_save_573_without_replay() {
    const CHILD_DIR: &str = "LENSWEFT_TEST_RELQ_03_CHILD_DIR";
    let keys: Vec<_> = (1..=1000).map(|i| format!("{i:06}")).collect();

    let claim_key = |coord: &Coordinator, db: &mut Connection, key: &str| {
        let claim = coord
            .claim_next(db, QUEUE, "worker", LIVE)
            .unwrap()
            .unwrap();
        assert_eq!(claim.item.employee_id, key);
        assert_eq!(claim.lease.generation, 1);
        claim.lease
    };
    let finish = |coord: &Coordinator, db: &mut Connection, target: &Path, key: &str| {
        let lease = claim_key(coord, db, key);
        assert!(matches!(
            coord.save_employee(db, &lease, target).unwrap(),
            SaveOutcome::Verified { .. }
        ));
    };
    if let Some(dir) = env::var_os(CHILD_DIR) {
        let dir = Path::new(&dir);
        let mut db = open(dir);
        initialize(&db).unwrap();
        let target = dir.join("target.sqlite3");
        initialize_employee_target(&target).unwrap();
        let binding = Binding {
            queue_id: QUEUE,
            workflow_id: "employee:v1",
            revision_hash: &"a".repeat(64),
            profile_hash: &"b".repeat(64),
        };
        let amounts: Vec<_> = keys
            .iter()
            .map(|key| format!("{}.50", 1000 + key.parse::<u32>().unwrap()))
            .collect();
        let rows: Vec<_> = keys
            .iter()
            .zip(&amounts)
            .map(|(id, amount)| Employee {
                id,
                name: "Synthetic",
                start_month: "01/2026",
                amount,
            })
            .collect();
        admit(&mut db, &binding, &rows).unwrap();
        let coord = Coordinator::start_epoch(&mut db).unwrap();
        for key in &keys[..572] {
            finish(&coord, &mut db, &target, key);
        }
        let lease = claim_key(&coord, &mut db, &keys[572]);
        prepare(&coord, &mut db, &lease, &target)
            .dispatch(&coord, &mut db, &target)
            .unwrap();
        process::exit(57);
    }

    // Freeze the oracle outside the queue before spawning the writer. The TSV
    // supplies independent keys. Use distinct amounts to expose cross-row swaps.
    let manifest: Vec<_> = include_str!("../../../test-lab/native-uia/employee-amount.tsv")
        .lines()
        .skip(1)
        .enumerate()
        .map(|(i, line)| (line.split_once('\t').unwrap().0, format!("{}.50", 1001 + i)))
        .collect();
    assert_eq!(manifest.len(), 1000);
    let expected_keys: Vec<_> = manifest.iter().map(|(key, _)| *key).collect();
    let dir = tempdir().unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", "relq_03_recovers_after_save_573_without_replay"])
        .env(CHILD_DIR, dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(57), "{output:?}");
    let mut db = open(dir.path());
    initialize(&db).unwrap();
    let target = dir.path().join("target.sqlite3");
    let target_db = Connection::open_with_flags(&target, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let target_keys = || {
        target_db
            .prepare("SELECT business_key FROM records ORDER BY business_key")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    assert_eq!(target_keys(), expected_keys[..573]);
    // This independent reader observes any target commit during recovery.
    let target_version = || {
        target_db
            .pragma_query_value(None, "data_version", |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before_recovery = target_version();
    let coord = Coordinator::start_epoch(&mut db).unwrap();
    let lease = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap().lease;
    assert_eq!(state(&db, &lease), ("processing".into(), None));
    blocked(&coord, &mut db);
    coord.quarantine_lost(&mut db, &lease).unwrap();
    blocked(&coord, &mut db);
    let counts = |db: &Connection| {
        db.query_row(
            "SELECT count(*) FILTER (WHERE a.state='succeeded'),
                count(*) FILTER (WHERE a.state='needs_reconciliation'),
                count(*) FILTER (WHERE a.item_id IS NULL)
         FROM employee_work_item_v1 i LEFT JOIN employee_work_attempt_v1 a ON a.item_id=i.id
         WHERE i.queue_id=?1",
            [QUEUE],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        )
        .unwrap()
    };
    assert_eq!(counts(&db), (572, 1, 427));
    let interrupted = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap();
    assert_eq!(interrupted.lease.item_id, lease.item_id);
    assert_eq!(lease.generation, 1);
    let receipt: String = db.query_row(
        "SELECT s.receipt FROM employee_save_v1 s JOIN employee_work_item_v1 i ON i.id=s.item_id
         WHERE i.id=?1 AND i.queue_id=?2 AND i.employee_id=?3 AND s.generation=1
         AND s.permit_spent_at IS NOT NULL AND s.verified_at IS NULL",
        (lease.item_id, QUEUE, expected_keys[572]), |r| r.get(0),
    ).unwrap();
    let record_id = target_db
        .query_row(
            "SELECT id FROM records WHERE business_key=?1",
            [&keys[572]],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        coord
            .reconcile_employee_save(&mut db, &lease, &target)
            .unwrap(),
        SaveOutcome::Verified {
            target_record_id: record_id
        }
    );
    assert_eq!(target_version(), before_recovery);
    for key in &keys[573..] {
        finish(&coord, &mut db, &target, key);
    }
    assert_eq!(counts(&db), (1000, 0, 0));
    assert!(Coordinator::outstanding(&db, QUEUE).unwrap().is_none());
    blocked(&coord, &mut db);
    assert_eq!(target_keys(), expected_keys);
    let mut records = target_db.prepare(
        "SELECT id,business_key,payload,operation_id,receipt FROM records ORDER BY business_key"
    ).unwrap();
    let mut rows = records.query([]).unwrap();
    let mut attempts = db.prepare(
        "SELECT i.employee_id, s.receipt, s.target_record_id FROM employee_work_item_v1 i
         JOIN employee_save_v1 s ON s.item_id=i.id
         WHERE i.queue_id=?1 AND s.generation=1 AND s.verified_at IS NOT NULL ORDER BY i.employee_id"
    ).unwrap();
    let mut verified = attempts.query([QUEUE]).unwrap();
    for (key, amount) in manifest {
        let row = rows.next().unwrap().unwrap();
        let attempt = verified.next().unwrap().unwrap();
        assert_eq!(attempt.get::<_, String>(0).unwrap(), key);
        assert_eq!(
            attempt.get::<_, String>(1).unwrap(),
            row.get::<_, String>(4).unwrap()
        );
        assert_eq!(
            attempt.get::<_, i64>(2).unwrap(),
            row.get::<_, i64>(0).unwrap()
        );
        assert_eq!(row.get::<_, String>(1).unwrap(), key);
        assert_eq!(
            row.get::<_, String>(2).unwrap(),
            serde_json::to_string(&["Synthetic", "01/2026", &amount]).unwrap()
        );
        assert_eq!(
            row.get::<_, String>(3).unwrap(),
            serde_json::to_string(&[QUEUE, key]).unwrap()
        );
        if key == "000573" {
            assert_eq!(row.get::<_, i64>(0).unwrap(), record_id);
            assert_eq!(row.get::<_, String>(4).unwrap(), receipt);
        }
    }
    assert!(rows.next().unwrap().is_none());
    assert!(verified.next().unwrap().is_none());
}

#[test]
fn expired_lease_cannot_dispatch_or_complete_even_with_a_matching_receipt() {
    let before = tempdir().unwrap();
    let after = tempdir().unwrap();
    let (mut db, coordinator, claim, target) = seed(before.path(), 1500);
    let permit = prepare(&coordinator, &mut db, &claim.lease, &target);
    let (mut saved_db, saved, saved_claim, saved_target) = seed(after.path(), 1500);
    prepare(&saved, &mut saved_db, &saved_claim.lease, &saved_target)
        .dispatch(&saved, &mut saved_db, &saved_target)
        .unwrap();
    thread::sleep(Duration::from_millis(1510));
    assert!(matches!(
        permit.dispatch(&coordinator, &mut db, &target),
        Err(ClaimError::StaleLease)
    ));
    assert!(matches!(
        saved.verify_employee_save(&mut saved_db, &saved_claim.lease, &saved_target),
        Err(ClaimError::StaleLease)
    ));
    coordinator.quarantine_lost(&mut db, &claim.lease).unwrap();
    saved
        .quarantine_lost(&mut saved_db, &saved_claim.lease)
        .unwrap();
    assert_eq!(
        coordinator
            .reconcile_employee_save(&mut db, &claim.lease, &target)
            .unwrap(),
        SaveOutcome::Attention
    );
    assert_eq!(
        saved
            .reconcile_employee_save(&mut saved_db, &saved_claim.lease, &saved_target)
            .unwrap(),
        SaveOutcome::Verified {
            target_record_id: 1
        }
    );
    assert_eq!(count(&target), 0);
    assert_eq!(count(&saved_target), 1);
}

#[test]
fn renewal_and_epoch_change_fence_old_dispatch_and_verification() {
    for restart in [false, true] {
        let dir = tempdir().unwrap();
        let (mut db, coordinator, claim, target) = seed(dir.path(), LIVE);
        let lease = claim.lease;
        let permit = prepare(&coordinator, &mut db, &lease, &target);
        if restart {
            let successor = Coordinator::start_epoch(&mut db).unwrap();
            assert!(matches!(
                permit.dispatch(&coordinator, &mut db, &target),
                Err(ClaimError::StaleEpoch)
            ));
            successor.quarantine_lost(&mut db, &lease).unwrap();
            assert!(matches!(
                coordinator.reconcile_employee_save(&mut db, &lease, &target),
                Err(ClaimError::StaleEpoch)
            ));
        } else {
            let renewed = coordinator.renew(&mut db, &lease, LIVE * 2).unwrap();
            assert!(matches!(
                permit.dispatch(&coordinator, &mut db, &target),
                Err(ClaimError::StaleLease)
            ));
            assert!(matches!(
                coordinator.prepare_employee_save(&mut db, &renewed, &target),
                Err(ClaimError::SaveAlreadyPrepared)
            ));
            coordinator.report_uncertain(&mut db, &renewed).unwrap();
            assert!(matches!(
                coordinator.reconcile_employee_save(&mut db, &lease, &target),
                Err(ClaimError::StaleLease)
            ));
        }
        assert_eq!(count(&target), 0);
    }
}

#[test]
fn normal_entry_point_processes_two_items_and_records_target_rejection_as_attention() {
    for reject in [false, true] {
        let dir = tempdir().unwrap();
        let (mut db, coordinator, first, target) = seed(dir.path(), LIVE);
        if reject {
            Connection::open(&target)
                .unwrap()
                .execute_batch(
                    "CREATE TRIGGER reject_save BEFORE INSERT ON records
                 BEGIN SELECT RAISE(ABORT, 'synthetic target rejection'); END;",
                )
                .unwrap();
        }
        let outcome = coordinator
            .save_employee(&mut db, &first.lease, &target)
            .unwrap();
        if reject {
            assert_eq!(outcome, SaveOutcome::Attention);
            blocked(&coordinator, &mut db);
            assert_eq!(count(&target), 0);
        } else {
            assert_eq!(
                outcome,
                SaveOutcome::Verified {
                    target_record_id: 1
                }
            );
            let next = coordinator
                .claim_next(&mut db, QUEUE, "other", LIVE)
                .unwrap()
                .unwrap();
            assert_eq!(
                coordinator
                    .save_employee(&mut db, &next.lease, &target)
                    .unwrap(),
                SaveOutcome::Verified {
                    target_record_id: 2
                }
            );
            assert!(Coordinator::outstanding(&db, QUEUE).unwrap().is_none());
            assert_eq!(count(&target), 2);
        }
    }
}

#[test]
fn upgrade_preserves_processing_and_quarantined_attempts_without_inventing_effects() {
    let dir = tempdir().unwrap();
    let mut db = open(dir.path());
    db.execute_batch(include_str!("fixtures/claims_v1.sql"))
        .unwrap();
    db.execute_batch(
        "INSERT INTO employee_work_item_v1 VALUES
         (41,'entry','001','first','01/2026','001.50','form','rev','profile','pending'),
         (42,'another','002','next','01/2026','002.50','form','rev','profile','pending');
         INSERT INTO employee_queue_coordinator_v1 VALUES(1,'old-epoch');
         INSERT INTO employee_work_attempt_v1 VALUES
         (41,1,'old-epoch','original-a',10,100,'processing'),
         (42,1,'old-epoch','original-b',30,200,'needs_reconciliation');
         CREATE INDEX employee_save_v1 ON employee_work_item_v1(employee_id);",
    )
    .unwrap();
    let prior = |db: &Connection| {
        db.prepare(
            "SELECT item_id,generation,epoch,worker_incarnation,claimed_at_ms,expires_at_ms,state
                    FROM employee_work_attempt_v1 ORDER BY item_id",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
    };
    let original = prior(&db);
    assert!(initialize(&db).is_err());
    assert_eq!(prior(&db), original);
    db.execute_batch("DROP INDEX employee_save_v1").unwrap();
    initialize(&db).unwrap();
    initialize(&db).unwrap();
    assert_eq!(prior(&db), original);
    let current = Coordinator::start_epoch(&mut db).unwrap();
    let target = dir.path().join("target.sqlite3");
    initialize_employee_target(&target).unwrap();
    for queue in [QUEUE, "another"] {
        let old = Coordinator::outstanding(&db, queue).unwrap().unwrap();
        if !old.needs_reconciliation {
            current.quarantine_lost(&mut db, &old.lease).unwrap();
        }
        assert_eq!(
            current
                .reconcile_employee_save(&mut db, &old.lease, &target)
                .unwrap(),
            SaveOutcome::Attention
        );
        assert!(current
            .claim_next(&mut db, queue, "replacement", LIVE)
            .unwrap()
            .is_none());
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM employee_save_v1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn concurrent_preparations_issue_one_permit_and_uncertainty_fences_it() {
    let dir = tempdir().unwrap();
    let (mut db, coordinator, claim, target) = seed(dir.path(), LIVE);
    let barrier = std::sync::Barrier::new(2);
    let contender = || {
        let mut db = open(dir.path());
        barrier.wait();
        coordinator.prepare_employee_save(&mut db, &claim.lease, &target)
    };
    let permit = thread::scope(|scope| {
        let other = scope.spawn(contender);
        match (contender(), other.join().unwrap()) {
            (Ok(permit), Err(ClaimError::SaveAlreadyPrepared))
            | (Err(ClaimError::SaveAlreadyPrepared), Ok(permit)) => permit,
            _ => panic!("expected a single committed intent"),
        }
    });
    coordinator.report_uncertain(&mut db, &claim.lease).unwrap();
    assert!(matches!(
        permit.dispatch(&coordinator, &mut db, &target),
        Err(ClaimError::StaleLease)
    ));
    assert_eq!(
        coordinator
            .reconcile_employee_save(&mut db, &claim.lease, &target)
            .unwrap(),
        SaveOutcome::Attention
    );
    blocked(&coordinator, &mut db);
    assert_eq!(count(&target), 0);
}

#[test]
fn grant_revoked_while_waiting_for_target_writer_cannot_save_late() {
    let dir = tempdir().unwrap();
    let (mut db, coordinator, claim, target) = seed(dir.path(), LIVE);
    let permit = prepare(&coordinator, &mut db, &claim.lease, &target);
    let blocker = Connection::open(&target).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    thread::scope(|scope| {
        let worker = scope.spawn(|| permit.dispatch(&coordinator, &mut open(dir.path()), &target));
        let start = std::time::Instant::now();
        while !db
            .query_row(
                "SELECT permit_spent_at IS NOT NULL FROM employee_save_v1",
                [],
                |row| row.get::<_, bool>(0),
            )
            .unwrap()
        {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "permit was never redeemed"
            );
            thread::sleep(Duration::from_millis(5));
        }
        coordinator.report_uncertain(&mut db, &claim.lease).unwrap();
        assert!(matches!(
            coordinator.retry_unspent_employee_save(&mut db, &claim.lease),
            Err(ClaimError::RetryUnavailable)
        ));
        blocker.execute_batch("ROLLBACK").unwrap();
        assert!(matches!(
            worker.join().unwrap(),
            Err(ClaimError::StaleLease)
        ));
    });
    assert_eq!(count(&target), 0);
    assert_eq!(
        coordinator
            .reconcile_employee_save(&mut db, &claim.lease, &target)
            .unwrap(),
        SaveOutcome::Attention
    );
    blocked(&coordinator, &mut db);
}

#[test]
fn epoch_lost_to_fresh_process_while_waiting_for_target_writer_cannot_save_late() {
    const DIR: &str = "LENSWEFT_TEST_WAITING_SAVE_EPOCH_DIR";
    const TEST: &str =
        "epoch_lost_to_fresh_process_while_waiting_for_target_writer_cannot_save_late";
    if let Some(dir) = env::var_os(DIR) {
        let mut db = open(Path::new(&dir));
        Coordinator::start_epoch(&mut db).unwrap();
        return;
    }

    let dir = tempdir().unwrap();
    let (mut db, previous, claim, target) = seed(dir.path(), LIVE);
    let lease = claim.lease;
    let permit = prepare(&previous, &mut db, &lease, &target);
    let intent = |db: &Connection| {
        assert_eq!(
            db.query_row("SELECT count(*) FROM employee_save_v1", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        db.query_row(
            "SELECT receipt, request_digest, target_file_id, intended_at, permit_spent_at
             FROM employee_save_v1 WHERE item_id=?1 AND generation=?2",
            (lease.item_id, lease.generation),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .unwrap()
    };
    let mut expected_intent = intent(&db);
    assert!(expected_intent.4.is_none());
    let blocker = Connection::open(&target).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    thread::scope(|scope| {
        let worker = scope.spawn(|| permit.dispatch(&previous, &mut open(dir.path()), &target));
        // Observe the committed redemption from a separate queue connection while
        // the target writer remains locked. No in-memory signal authorizes takeover.
        let start = std::time::Instant::now();
        loop {
            let spent = intent(&db).4;
            if spent.is_some() {
                expected_intent.4 = spent;
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "permit was never redeemed"
            );
            thread::sleep(Duration::from_millis(5));
        }
        let mut successor = Command::new(env::current_exe().unwrap())
            .args(["--exact", TEST])
            .env(DIR, dir.path())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        let status = loop {
            if let Some(status) = successor.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() >= Duration::from_secs(3) {
                successor.kill().unwrap();
                let status = successor.wait().unwrap();
                panic!("epoch successor timed out and was reaped: {status}");
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert!(status.success(), "epoch successor failed: {status}");
        let epoch: String = db
            .query_row("SELECT epoch FROM employee_queue_coordinator_v1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_ne!(epoch, lease.epoch);
        assert_eq!(state(&db, &lease), ("processing".into(), None));
        assert_eq!(intent(&db), expected_intent);
        blocker.execute_batch("ROLLBACK").unwrap();
        assert!(matches!(
            worker.join().unwrap(),
            Err(ClaimError::StaleEpoch)
        ));
    });
    assert_eq!(count(&target), 0);
    assert_eq!(intent(&db), expected_intent);
    drop(db);

    // Reopen twice: absence must never turn a spent intent into a retry, even
    // after the old worker has joined and there is no pending fixture write.
    for _ in 0..2 {
        let mut db = open(dir.path());
        let current = Coordinator::start_epoch(&mut db).unwrap();
        let outstanding = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap();
        assert_eq!(outstanding.lease, lease);
        blocked(&current, &mut db);
        if !outstanding.needs_reconciliation {
            current.quarantine_lost(&mut db, &lease).unwrap();
        }
        assert_eq!(
            current
                .reconcile_employee_save(&mut db, &lease, &target)
                .unwrap(),
            SaveOutcome::Attention
        );
        assert_eq!(state(&db, &lease), ("needs_reconciliation".into(), None));
        assert!(matches!(
            current.prepare_employee_save(&mut db, &lease, &target),
            Err(ClaimError::StaleLease)
        ));
        blocked(&current, &mut db);
        assert_eq!(intent(&db), expected_intent);
        assert_eq!(
            db.query_row("SELECT count(*) FROM employee_work_attempt_v1", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            1
        );
        assert_eq!(count(&target), 0);
    }
}

const STAGED_RESTORE: &str = "staging/restore.sqlite3";
const PUBLISHED_RESTORE: &str = "published/restore.sqlite3";

fn stage_pending_restore(dir: &Path) -> Lease {
    fs::create_dir(dir.join("staging")).unwrap();
    fs::create_dir(dir.join("published")).unwrap();
    let (mut db, coordinator, target) = seed_pending(dir);
    let staged = dir.join(STAGED_RESTORE);
    db.execute("VACUUM INTO ?1", [staged.to_str().unwrap()])
        .unwrap();
    let claim = coordinator
        .claim_next(&mut db, QUEUE, "worker", LIVE)
        .unwrap()
        .unwrap();
    assert_eq!(
        coordinator
            .save_employee(&mut db, &claim.lease, &target)
            .unwrap(),
        SaveOutcome::Verified {
            target_record_id: 1
        }
    );
    claim.lease
}

fn restore_epoch(db: &Connection) -> String {
    db.query_row(
        "SELECT epoch FROM employee_queue_coordinator_v1",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

fn assert_live_restore_ledger(dir: &Path, lease: &Lease, original: &[u8]) {
    assert!(
        fs::read(dir.join("queue.sqlite3")).unwrap() == original,
        "active queue bytes changed during staged restore"
    );
    assert_eq!(state(&open(dir), lease), ("succeeded".into(), Some(1)));
    assert_eq!(count(&dir.join("target.sqlite3")), 1);
}

#[test]
fn restore_preflight_stages_a_valid_snapshot_with_dispatch_blocked() {
    let dir = tempdir().unwrap();
    let lease = stage_pending_restore(dir.path());
    let snapshot = dir.path().join(STAGED_RESTORE);
    let staged = dir.path().join("staging/preflight.sqlite3");
    let original = fs::read(dir.path().join("queue.sqlite3")).unwrap();
    let original_snapshot = fs::read(&snapshot).unwrap();

    stage_queue_restore(&snapshot, &staged).unwrap();

    let mut db = Connection::open_with_flags(staged, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    assert_ne!(restore_epoch(&db), lease.epoch);
    let coordinator = Coordinator::start_epoch(&mut db).unwrap();
    assert!(matches!(
        coordinator.claim_next(&mut db, QUEUE, "worker", LIVE),
        Err(ClaimError::RestoreQuarantined)
    ));
    assert_eq!(fs::read(snapshot).unwrap(), original_snapshot);
    assert!(!dir.path().join(PUBLISHED_RESTORE).exists());
    assert_live_restore_ledger(dir.path(), &lease, &original);
}

#[test]
fn restore_preflight_rejects_unsupported_or_invalid_snapshots() {
    let dir = tempdir().unwrap();
    let lease = stage_pending_restore(dir.path());
    let snapshot = dir.path().join(STAGED_RESTORE);
    let staged = dir.path().join("staging/preflight.sqlite3");
    let original = fs::read(dir.path().join("queue.sqlite3")).unwrap();
    let original_snapshot = fs::read(&snapshot).unwrap();

    for sql in [
        "PRAGMA application_id = 1",
        "PRAGMA user_version = 2",
        "DROP TRIGGER employee_work_item_immutable_v1",
        "DROP TABLE employee_queue_restore_quarantine_v1",
    ] {
        fs::write(&snapshot, &original_snapshot).unwrap();
        Connection::open(&snapshot)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
        let before = fs::read(&snapshot).unwrap();
        assert!(
            matches!(
                stage_queue_restore(&snapshot, &staged),
                Err(RestoreError::UnsupportedSchema)
            ),
            "{sql}"
        );
        assert_eq!(fs::read(&snapshot).unwrap(), before);
        assert!(!staged.exists());
    }

    fs::write(&snapshot, &original_snapshot[..original_snapshot.len() - 1]).unwrap();
    assert!(matches!(
        stage_queue_restore(&snapshot, &staged),
        Err(RestoreError::IntegrityCheckFailed | RestoreError::Sqlite(_))
    ));
    assert!(!staged.exists());

    fs::write(&snapshot, &original_snapshot).unwrap();
    Connection::open(&snapshot)
        .unwrap()
        .execute_batch(
            "PRAGMA foreign_keys=OFF;
             INSERT INTO employee_work_attempt_v1
             VALUES (999, 1, 'fixture-epoch', 'fixture-worker', 0, 1, 'processing');",
        )
        .unwrap();
    assert!(matches!(
        stage_queue_restore(&snapshot, &staged),
        Err(RestoreError::IntegrityCheckFailed)
    ));
    assert!(!staged.exists());

    fs::write(&snapshot, b"A synthetic file unrelated to SQLite").unwrap();
    assert!(matches!(
        stage_queue_restore(&snapshot, &staged),
        Err(RestoreError::NotStandaloneSnapshot)
    ));
    assert!(!staged.exists());
    assert!(!dir.path().join(PUBLISHED_RESTORE).exists());
    assert_live_restore_ledger(dir.path(), &lease, &original);
}

#[test]
fn restore_preflight_rejects_wal_sidecars_and_occupied_destination() {
    let dir = tempdir().unwrap();
    let lease = stage_pending_restore(dir.path());
    let snapshot = dir.path().join(STAGED_RESTORE);
    let staged = dir.path().join("staging/preflight.sqlite3");
    let active = dir.path().join("queue.sqlite3");
    let original = fs::read(&active).unwrap();

    assert!(matches!(
        stage_queue_restore(&snapshot, &active),
        Err(RestoreError::Io(error)) if error.kind() == std::io::ErrorKind::AlreadyExists
    ));
    let sidecar = snapshot.with_file_name("restore.sqlite3-journal");
    fs::write(&sidecar, b"rollback sidecar fixture").unwrap();
    assert!(matches!(
        stage_queue_restore(&snapshot, &staged),
        Err(RestoreError::NotStandaloneSnapshot)
    ));
    fs::remove_file(sidecar).unwrap();

    Connection::open(&snapshot)
        .unwrap()
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    assert!(matches!(
        stage_queue_restore(&snapshot, &staged),
        Err(RestoreError::NotStandaloneSnapshot)
    ));
    assert!(!staged.exists());
    assert!(!dir.path().join(PUBLISHED_RESTORE).exists());
    assert_live_restore_ledger(dir.path(), &lease, &original);
}

#[test]
fn restored_pending_snapshot_stays_blocked_across_processes_after_later_external_save() {
    const DIR: &str = "LENSWEFT_TEST_RESTORE_DIR";
    const PHASE: &str = "LENSWEFT_TEST_RESTORE_PHASE";
    const TEST: &str =
        "restored_pending_snapshot_stays_blocked_across_processes_after_later_external_save";
    if let Some(dir) = env::var_os(DIR) {
        let dir = Path::new(&dir);
        if env::var(PHASE).unwrap() == "quarantine" {
            lensweft_queue::publish_queue_restore(
                &dir.join(STAGED_RESTORE),
                &dir.join(PUBLISHED_RESTORE),
            )
            .unwrap();
            process::exit(57);
        }
        // A fresh coordinator knows only the published path. Opening must not create it.
        let mut db = Connection::open_with_flags(
            dir.join(PUBLISHED_RESTORE),
            OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .unwrap();
        initialize(&db).unwrap();
        let coordinator = Coordinator::start_epoch(&mut db).unwrap();
        for queue in [QUEUE, "new-queue"] {
            assert!(matches!(
                coordinator.claim_next(&mut db, queue, "restarted", LIVE),
                Err(ClaimError::RestoreQuarantined)
            ));
        }
        assert_eq!(count(&dir.join("target.sqlite3")), 1);
        return;
    }
    let dir = tempdir().unwrap();
    let lease = stage_pending_restore(dir.path());
    let original = fs::read(dir.path().join("queue.sqlite3")).unwrap();
    let run = |phase| -> ExitStatus {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", TEST])
            .env(DIR, dir.path())
            .env(PHASE, phase)
            .spawn()
            .unwrap();
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            if start.elapsed() >= Duration::from_secs(5) {
                let _ = child.kill();
                let status = child.wait().unwrap();
                panic!("restore phase {phase} timed out and was reaped: {status}");
            }
            thread::sleep(Duration::from_millis(5));
        }
    };

    assert_eq!(run("quarantine").code(), Some(57));
    assert!(dir.path().join(STAGED_RESTORE).is_file());
    let snapshot = Connection::open_with_flags(
        dir.path().join(PUBLISHED_RESTORE),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    assert_ne!(restore_epoch(&snapshot), lease.epoch);
    assert_eq!(
        snapshot
            .query_row(
                "SELECT count(*) FROM employee_queue_restore_quarantine_v1",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    for _ in 0..2 {
        let status = run("reopen");
        assert!(
            status.success(),
            "published restore reopen failed: {status}"
        );
    }
    assert_eq!(
        snapshot
            .query_row("SELECT count(*) FROM employee_work_attempt_v1", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
        0
    );
    assert_eq!(
        snapshot
            .query_row("SELECT count(*) FROM employee_save_v1", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_live_restore_ledger(dir.path(), &lease, &original);
}

#[test]
fn restore_barrier_preserves_intent_dedup_and_survives_verified_reconciliation() {
    for dispatched in [false, true] {
        let dir = tempdir().unwrap();
        let (mut db, previous, claim, target) = seed(dir.path(), LIVE);
        let permit = prepare(&previous, &mut db, &claim.lease, &target);
        let receipt: String = db
            .query_row("SELECT receipt FROM employee_save_v1", [], |r| r.get(0))
            .unwrap();
        if dispatched {
            permit.dispatch(&previous, &mut db, &target).unwrap();
        } else {
            drop(permit);
        }
        let current = Coordinator::quarantine_restore(&mut db).unwrap();
        assert!(matches!(
            previous.claim_next(&mut db, QUEUE, "old", LIVE),
            Err(ClaimError::StaleEpoch)
        ));
        current.quarantine_lost(&mut db, &claim.lease).unwrap();
        assert_eq!(
            current
                .reconcile_employee_save(&mut db, &claim.lease, &target)
                .unwrap(),
            if dispatched {
                SaveOutcome::Verified {
                    target_record_id: 1,
                }
            } else {
                SaveOutcome::Attention
            }
        );
        drop(db);
        let mut db = open(dir.path());
        initialize(&db).unwrap();
        let current = Coordinator::start_epoch(&mut db).unwrap();
        assert!(matches!(
            current.claim_next(&mut db, QUEUE, "new", LIVE),
            Err(ClaimError::RestoreQuarantined)
        ));
        assert_eq!(
            db.query_row("SELECT receipt FROM employee_save_v1", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            receipt
        );
        assert_eq!(
            state(&db, &claim.lease),
            if dispatched {
                ("succeeded".into(), Some(1))
            } else {
                ("needs_reconciliation".into(), None)
            }
        );
        let binding = Binding {
            queue_id: QUEUE,
            workflow_id: "employee:v1",
            revision_hash: &"a".repeat(64),
            profile_hash: &"b".repeat(64),
        };
        let row = Employee {
            id: "002",
            name: "  Nhân \"A\"\n",
            start_month: "01/2026",
            amount: "001.50",
        };
        let admitted = admit(&mut db, &binding, &[row]).unwrap();
        assert_eq!(admitted[0].item_id, claim.lease.item_id);
        assert!(!admitted[0].inserted);
        let new_binding = Binding {
            queue_id: "later",
            ..binding
        };
        let row = Employee {
            id: "fresh",
            name: "synthetic",
            start_month: "01/2026",
            amount: "1",
        };
        assert!(admit(&mut db, &new_binding, &[row]).unwrap()[0].inserted);
        assert!(matches!(
            current.claim_next(&mut db, "later", "new", LIVE),
            Err(ClaimError::RestoreQuarantined)
        ));
        assert_eq!(count(&target), i64::from(dispatched));
    }
}

#[test]
fn restore_quarantine_fences_prepared_permit_and_cannot_reset_on_reinitialize() {
    let dir = tempdir().unwrap();
    let (mut db, previous, claim, target) = seed(dir.path(), LIVE);
    let permit = prepare(&previous, &mut db, &claim.lease, &target);
    let current = Coordinator::quarantine_restore(&mut db).unwrap();
    assert!(matches!(
        permit.dispatch(&previous, &mut db, &target),
        Err(ClaimError::StaleEpoch)
    ));
    assert!(matches!(
        current.prepare_employee_save(&mut db, &claim.lease, &target),
        Err(ClaimError::RestoreQuarantined)
    ));
    assert!(matches!(
        current.renew(&mut db, &claim.lease, LIVE),
        Err(ClaimError::RestoreQuarantined)
    ));
    initialize(&db).unwrap();
    let current = Coordinator::quarantine_restore(&mut db).unwrap();
    assert!(matches!(
        current.claim_next(&mut db, QUEUE, "new", LIVE),
        Err(ClaimError::RestoreQuarantined)
    ));
    assert_eq!(count(&target), 0);
}

#[test]
fn restore_barrier_and_epoch_commit_atomically_or_leave_staging_failed() {
    let dir = tempdir().unwrap();
    let lease = stage_pending_restore(dir.path());
    let original = fs::read(dir.path().join("queue.sqlite3")).unwrap();
    let staged = dir.path().join(STAGED_RESTORE);
    let mut db = Connection::open(&staged).unwrap();
    db.execute_batch("CREATE TABLE restore_parent(id INTEGER PRIMARY KEY);
        CREATE TABLE restore_child(id INTEGER REFERENCES restore_parent(id) DEFERRABLE INITIALLY DEFERRED);
        CREATE TRIGGER fail_restore AFTER UPDATE ON employee_queue_coordinator_v1
        BEGIN INSERT INTO restore_child VALUES(1); END;").unwrap();
    let Err(ClaimError::Storage(rusqlite::Error::SqliteFailure(error, _))) =
        Coordinator::quarantine_restore(&mut db)
    else {
        panic!("expected the staged restore to fail at COMMIT");
    };
    assert_eq!(
        error.extended_code,
        rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY
    );
    assert_eq!(
        db.pragma_query_value(None, "synchronous", |row| row.get::<_, i64>(0))
            .unwrap(),
        2
    );
    db.close().unwrap();
    assert!(!dir.path().join(PUBLISHED_RESTORE).try_exists().unwrap());
    let db = Connection::open_with_flags(staged, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(restore_epoch(&db), lease.epoch);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM employee_queue_restore_quarantine_v1",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_live_restore_ledger(dir.path(), &lease, &original);
}

#[test]
fn review_monthly_operations_on_one_target_verify_independently() {
    let dir = tempdir().unwrap();
    let mut db = open(dir.path());
    initialize(&db).unwrap();
    let target = dir.path().join("target.sqlite3");
    initialize_employee_target(&target).unwrap();
    let coord = Coordinator::start_epoch(&mut db).unwrap();
    for (queue_id, month, expected_id) in [("jan", "01/2026", 1), ("feb", "02/2026", 2)] {
        let binding = Binding {
            queue_id,
            workflow_id: "employee:v1",
            revision_hash: &"a".repeat(64),
            profile_hash: &"b".repeat(64),
        };
        let admitted = admit(
            &mut db,
            &binding,
            &[Employee {
                id: "E1",
                name: "Synthetic",
                start_month: month,
                amount: "1.00",
            }],
        )
        .unwrap();
        let lease = coord
            .claim_next(&mut db, queue_id, "worker", LIVE)
            .unwrap()
            .unwrap()
            .lease;
        let observed = coord.save_employee(&mut db, &lease, &target).unwrap();
        assert_eq!(count(&target), expected_id);
        assert_eq!(
            observed,
            SaveOutcome::Verified {
                target_record_id: expected_id
            }
        );
        drop(db);
        db = open(dir.path());
        let row = Employee {
            id: "E1",
            name: "Synthetic",
            start_month: month,
            amount: "1.00",
        };
        let replay = admit(&mut db, &binding, &[row]).unwrap();
        assert!(!replay[0].inserted);
        assert_eq!(replay[0].item_id, admitted[0].item_id);
        assert!(coord
            .claim_next(&mut db, queue_id, "again", LIVE)
            .unwrap()
            .is_none());
        assert_eq!(count(&target), expected_id);
    }
}

fn note() -> lensweft_queue::ResolutionNote<'static> {
    lensweft_queue::ResolutionNote {
        actor: "test-operator",
        evidence: "synthetic-case-17",
        reason: "reviewed target readback",
    }
}

#[test]
fn review_unspent_permit_retries_the_original_item_once_after_target_returns() {
    let dir = tempdir().unwrap();
    let (mut db, coordinator, claim, target) = seed(dir.path(), LIVE);
    let old = claim.lease;
    let permit = prepare(&coordinator, &mut db, &old, &target);
    let offline = target.with_extension("offline");
    fs::rename(&target, &offline).unwrap();
    assert!(matches!(
        permit.dispatch(&coordinator, &mut db, &target),
        Err(ClaimError::TargetUnavailable)
    ));
    fs::rename(&offline, &target).unwrap();
    assert_eq!(
        coordinator
            .verify_employee_save(&mut db, &old, &target)
            .unwrap(),
        SaveOutcome::Attention
    );
    let next = Coordinator::start_epoch(&mut db).unwrap();
    assert_eq!(
        next.reconcile_employee_save(&mut db, &old, &target)
            .unwrap(),
        SaveOutcome::Attention
    );
    next.retry_unspent_employee_save(&mut db, &old).unwrap();
    drop(db);
    let mut db = open(dir.path());
    let retry = next
        .claim_next(&mut db, QUEUE, "replacement", LIVE)
        .unwrap()
        .unwrap()
        .lease;
    assert_eq!((retry.item_id, retry.generation), (old.item_id, 2));
    let other = dir.path().join("wrong-target");
    initialize_employee_target(&other).unwrap();
    assert!(matches!(
        next.prepare_employee_save(&mut db, &retry, &other),
        Err(ClaimError::RetryUnavailable)
    ));
    assert_eq!(
        next.save_employee(&mut db, &retry, &target).unwrap(),
        SaveOutcome::Verified {
            target_record_id: 1
        }
    );
    assert_eq!(count(&target), 1);
    assert_eq!(count(&other), 0);
    let retained: (i64,i64,i64,i64) = db.query_row(
        "SELECT count(*), count(DISTINCT receipt), count(DISTINCT target_file_id), count(DISTINCT request_digest)
         FROM employee_save_v1 WHERE item_id=?1", [old.item_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
    ).unwrap();
    assert_eq!(retained, (2, 2, 1, 1));
    assert_eq!(
        next.claim_next(&mut db, QUEUE, "next", LIVE)
            .unwrap()
            .unwrap()
            .item
            .employee_id,
        "2"
    );
}

#[test]
fn resolvers_race_before_late_redeem_and_generation_two_cannot_spawn_three() {
    let dir = tempdir().unwrap();
    let (mut db, c, claim, target) = seed(dir.path(), LIVE);
    let old = claim.lease;
    let permit = prepare(&c, &mut db, &old, &target);
    c.report_uncertain(&mut db, &old).unwrap();
    let winner_count = {
        let gate = std::sync::Barrier::new(2);
        let run = || {
            let mut writer = open(dir.path());
            gate.wait();
            match c.retry_unspent_employee_save(&mut writer, &old) {
                Ok(()) => 1,
                Err(ClaimError::StaleLease) => 0,
                outcome => panic!("unexpected resolver outcome {outcome:?}"),
            }
        };
        thread::scope(|inner| {
            let first = inner.spawn(run);
            run() + first.join().unwrap()
        })
    };
    assert_eq!(winner_count, 1);
    assert!(matches!(
        permit.dispatch(&c, &mut db, &target),
        Err(ClaimError::StaleLease)
    ));
    let retry = c
        .claim_next(&mut db, QUEUE, "replacement", LIVE)
        .unwrap()
        .unwrap()
        .lease;
    assert_eq!((retry.item_id, retry.generation), (old.item_id, 2));
    drop(prepare(&c, &mut db, &retry, &target));
    c.report_uncertain(&mut db, &retry).unwrap();
    assert!(matches!(
        c.retry_unspent_employee_save(&mut db, &retry),
        Err(ClaimError::RetryUnavailable)
    ));
    blocked(&c, &mut db);
    assert_eq!(
        c.operator_verify_employee_save(&mut db, &retry, &target, note())
            .unwrap(),
        SaveOutcome::Attention
    );
    c.abandon_employee_save(&mut db, &retry, note()).unwrap();
    let audit: (String,String,String,String,String,String,bool) = db.query_row(
        "SELECT operation_id, actor, prior_state, decision, evidence, reason, decided_at IS NOT NULL
         FROM employee_resolution_v2 WHERE generation=2", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))
    ).unwrap();
    assert_eq!(
        audit,
        (
            r#"["entry","002"]"#.into(),
            "test-operator".into(),
            "needs_reconciliation".into(),
            "abandoned_unresolved".into(),
            note().evidence.into(),
            note().reason.into(),
            true
        )
    );
    assert_eq!(count(&target), 0);
    assert_eq!(
        c.claim_next(&mut db, QUEUE, "next", LIVE)
            .unwrap()
            .unwrap()
            .item
            .employee_id,
        "2"
    );
}

#[test]
fn spent_lost_ack_requires_evidence_and_operator_checkpoint_is_atomic() {
    let dir = tempdir().unwrap();
    let (mut db, c, claim, target) = seed(dir.path(), LIVE);
    let old = claim.lease;
    prepare(&c, &mut db, &old, &target)
        .dispatch(&c, &mut db, &target)
        .unwrap();
    c.report_uncertain(&mut db, &old).unwrap();
    assert!(matches!(
        c.retry_unspent_employee_save(&mut db, &old),
        Err(ClaimError::RetryUnavailable)
    ));
    db.execute_batch(
        "CREATE TRIGGER reject_audit AFTER INSERT ON employee_resolution_v2
        BEGIN SELECT RAISE(ABORT,'fixture'); END;",
    )
    .unwrap();
    assert!(matches!(
        c.operator_verify_employee_save(&mut db, &old, &target, note()),
        Err(ClaimError::Storage(_))
    ));
    assert_eq!(state(&db, &old), ("needs_reconciliation".into(), None));
    db.execute_batch("DROP TRIGGER reject_audit").unwrap();
    assert_eq!(
        c.operator_verify_employee_save(&mut db, &old, &target, note())
            .unwrap(),
        SaveOutcome::Verified {
            target_record_id: 1
        }
    );
    let n: i64 = db
        .query_row(
            "SELECT count(*) FROM employee_resolution_v2 WHERE decision='verified'
        AND actor='test-operator' AND evidence='synthetic-case-17'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(count(&target), 1);
}

#[test]
fn process_loss_on_either_side_of_successor_commit_preserves_queue_order() {
    const NAME: &str = "process_loss_on_either_side_of_successor_commit_preserves_queue_order";
    const DIR: &str = "LENSWEFT_RETRY_CRASH_DIR";
    if let Some(dir) = env::var_os(DIR) {
        let (mut db, c, claim, target) = seed(Path::new(&dir), LIVE);
        let lease = claim.lease;
        drop(prepare(&c, &mut db, &lease, &target));
        c.report_uncertain(&mut db, &lease).unwrap();
        if env::var_os("LENSWEFT_RETRY_FAIL_COMMIT").is_some() {
            db.execute_batch(
                "CREATE TABLE parent(id INTEGER PRIMARY KEY);
                CREATE TABLE child(id INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);
                CREATE TRIGGER reject_commit AFTER INSERT ON employee_resolution_v2
                BEGIN INSERT INTO child VALUES(1); END;",
            )
            .unwrap();
            assert!(matches!(
                c.retry_unspent_employee_save(&mut db, &lease),
                Err(ClaimError::Storage(_))
            ));
        } else {
            c.retry_unspent_employee_save(&mut db, &lease).unwrap();
        }
        process::exit(57);
    }
    for failed_commit in [true, false] {
        let dir = tempdir().unwrap();
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", NAME])
            .env(DIR, dir.path())
            .env_remove("LENSWEFT_RETRY_FAIL_COMMIT");
        if failed_commit {
            command.env("LENSWEFT_RETRY_FAIL_COMMIT", "1");
        }
        assert_eq!(command.output().unwrap().status.code(), Some(57));
        let mut db = open(dir.path());
        let c = Coordinator::start_epoch(&mut db).unwrap();
        if failed_commit {
            let old = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap();
            assert_eq!(
                (
                    old.lease.item_id,
                    old.lease.generation,
                    old.needs_reconciliation
                ),
                (1, 1, true)
            );
            blocked(&c, &mut db);
            db.execute_batch("DROP TRIGGER reject_commit").unwrap();
            c.retry_unspent_employee_save(&mut db, &old.lease).unwrap();
        }
        let lease = c
            .claim_next(&mut db, QUEUE, "retry", LIVE)
            .unwrap()
            .unwrap()
            .lease;
        assert_eq!((lease.item_id, lease.generation), (1, 2));
        let target = dir.path().join("target.sqlite3");
        assert_eq!(count(&target), 0);
        assert_eq!(
            c.save_employee(&mut db, &lease, &target).unwrap(),
            SaveOutcome::Verified {
                target_record_id: 1
            }
        );
        assert_eq!(count(&target), 1);
    }
}

#[test]
fn killing_resolver_holding_the_uncommitted_successor_restores_predecessor() {
    const DIR: &str = "LENSWEFT_KILL_RESOLVER";
    const NAME: &str = "killing_resolver_holding_the_uncommitted_successor_restores_predecessor";
    fn await_file(path: &Path) {
        let start = Instant::now();
        while !path.exists() {
            assert!(start.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(2));
        }
    }
    if let Some(dir) = env::var_os(DIR) {
        let dir = Path::new(&dir);
        let (mut db, c, claim, target) = seed(dir, LIVE);
        let lease = claim.lease;
        drop(prepare(&c, &mut db, &lease, &target));
        c.report_uncertain(&mut db, &lease).unwrap();
        db.busy_timeout(Duration::from_secs(15)).unwrap();
        fs::write(dir.join("ready"), []).unwrap();
        await_file(&dir.join("read-lock"));
        c.retry_unspent_employee_save(&mut db, &lease)
            .expect("parent holds a read transaction until process death");
        panic!("commit escaped the read lock");
    }
    let dir = tempdir().unwrap();
    let mut child = Command::new(env::current_exe().unwrap())
        .args(["--exact", NAME])
        .env(DIR, dir.path())
        .spawn()
        .unwrap();
    await_file(&dir.path().join("ready"));
    let mut db = open(dir.path());
    db.execute_batch("BEGIN; SELECT count(*) FROM employee_resolution_v2;")
        .unwrap();
    let probe = open(dir.path());
    probe.busy_timeout(Duration::ZERO).unwrap();
    fs::write(dir.path().join("read-lock"), []).unwrap();
    let start = Instant::now();
    loop {
        match probe.execute_batch("BEGIN IMMEDIATE") {
            Err(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => break,
            Ok(()) => probe.execute_batch("ROLLBACK").unwrap(),
            Err(e) => panic!("{e}"),
        }
        assert!(start.elapsed() < Duration::from_secs(8));
        thread::sleep(Duration::from_millis(2));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    db.execute_batch("ROLLBACK").unwrap();
    let c = Coordinator::start_epoch(&mut db).unwrap();
    let old = Coordinator::outstanding(&db, QUEUE).unwrap().unwrap().lease;
    assert_eq!((old.item_id, old.generation), (1, 1));
    blocked(&c, &mut db);
    c.retry_unspent_employee_save(&mut db, &old).unwrap();
    let retry = c
        .claim_next(&mut db, QUEUE, "replacement", LIVE)
        .unwrap()
        .unwrap()
        .lease;
    assert_eq!((retry.item_id, retry.generation), (old.item_id, 2));
    assert_eq!(count(&dir.path().join("target.sqlite3")), 0);
}

#[test]
fn migrate_single_grant_ledger_preserves_spent_evidence_and_legacy_verification() {
    let dir = tempdir().unwrap();
    let (db, _c, claim, target) = seed(dir.path(), LIVE);
    let lease = claim.lease;
    // Recreate the pre-operation queue and target shapes with a spent Save and lost ack.
    db.execute_batch(
        "DROP TRIGGER employee_require_operation_writer_v2;
        DROP TRIGGER employee_map_submission_v2; DROP TABLE employee_operation_v2;
        DROP TABLE employee_resolution_v2; DROP TABLE employee_save_v1;",
    )
    .unwrap();
    db.execute_batch(include_str!("fixtures/single_save_v1.sql"))
        .unwrap();
    let file_id = lensweft_journal::file_identity(&target).unwrap();
    db.execute("INSERT INTO employee_save_v1 (item_id,generation,target_file_id,request_digest,receipt,permit_spent_at)
        VALUES(?1,1,?2,X'899c3012174228fc9e35471e0e3838a95879e08a50d6ae647ad16486fad86def','original','2026-01-01')",
        rusqlite::params![lease.item_id,file_id]).unwrap();
    Connection::open(&target)
        .unwrap()
        .execute(
            "INSERT INTO records(business_key,payload,receipt) VALUES('002',?1,'original')",
            [r#"["  Nhân \"A\"\n","01/2026","001.50"]"#],
        )
        .unwrap();
    drop(db);
    let mut db = open(dir.path());
    initialize(&db).unwrap();
    initialize(&db).unwrap();
    let c = Coordinator::start_epoch(&mut db).unwrap();
    c.quarantine_lost(&mut db, &lease).unwrap();
    assert!(matches!(
        c.retry_unspent_employee_save(&mut db, &lease),
        Err(ClaimError::RetryUnavailable)
    ));
    assert_eq!(
        c.reconcile_employee_save(&mut db, &lease, &target).unwrap(),
        SaveOutcome::Verified {
            target_record_id: 1
        }
    );
    assert_eq!(count(&target), 1);
}

#[test]
fn missing_grant_restore_barrier_and_unknown_format_cannot_authorize_a_successor() {
    let dir = tempdir().unwrap();
    let (mut db, c, claim, target) = seed(dir.path(), LIVE);
    db.pragma_update(None, "user_version", 9).unwrap();
    assert!(matches!(
        c.prepare_employee_save(&mut db, &claim.lease, &target),
        Err(ClaimError::DurableStoreRequired)
    ));
    db.pragma_update(None, "user_version", 0).unwrap();
    c.report_uncertain(&mut db, &claim.lease).unwrap();
    assert!(matches!(
        c.retry_unspent_employee_save(&mut db, &claim.lease),
        Err(ClaimError::RetryUnavailable)
    ));
    blocked(&c, &mut db);
    let dir = tempdir().unwrap();
    let (mut db, c, claim, target) = seed(dir.path(), LIVE);
    drop(prepare(&c, &mut db, &claim.lease, &target));
    let restored = Coordinator::quarantine_restore(&mut db).unwrap();
    restored.quarantine_lost(&mut db, &claim.lease).unwrap();
    assert!(matches!(
        restored.retry_unspent_employee_save(&mut db, &claim.lease),
        Err(ClaimError::RestoreQuarantined)
    ));
    assert_eq!(count(&target), 0);
}

#[test]
#[ignore = "child of historical_queue_writer"]
fn initialize_rollback_fixture() {
    let dir = PathBuf::from(env::var_os("ROLLBACK_DIR").unwrap());
    initialize(&open(&dir)).unwrap();
}

fn historical_client(dir: &Path, action: &str) {
    assert!(Command::new(env::var_os("ROLLBACK_CLIENT").unwrap())
        .arg(action)
        .env("ROLLBACK_DIR", dir)
        .env("MIGRATOR", env::current_exe().unwrap())
        .status()
        .unwrap()
        .success());
}

#[test]
#[ignore = "ci/queue-rollback/run.sh builds the pinned historical client"]
fn historical_queue_writer() {
    let dir = tempdir().unwrap();
    historical_client(dir.path(), "redeem");
    assert_eq!(count(&dir.path().join("target.sqlite3")), 0);
    assert!(open(dir.path())
        .query_row(
            "SELECT permit_spent_at IS NULL FROM employee_save_v1",
            [],
            |r| r.get::<_, bool>(0)
        )
        .unwrap());

    let dir = tempdir().unwrap();
    let (db, _, _) = seed_pending(dir.path());
    historical_client(dir.path(), "prepare");
    assert_eq!(
        db.query_row("SELECT count(*) FROM employee_save_v1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );

    let dir = tempdir().unwrap();
    let (mut db, c, claim, target) = seed(dir.path(), LIVE);
    prepare(&c, &mut db, &claim.lease, &target)
        .dispatch(&c, &mut db, &target)
        .unwrap();
    Connection::open(&target)
        .unwrap()
        .execute("UPDATE records SET operation_id='foreign'", [])
        .unwrap();
    c.report_uncertain(&mut db, &claim.lease).unwrap();
    historical_client(dir.path(), "reconcile");
    assert_eq!(
        state(&db, &claim.lease),
        ("needs_reconciliation".into(), None)
    );

    let dir = tempdir().unwrap();
    let (mut db, c, claim, target) = seed(dir.path(), LIVE);
    let writer = Connection::open(&target).unwrap();
    writer.execute_batch("ALTER TABLE records ADD COLUMN operation_id TEXT;
        CREATE TRIGGER delay_delivery BEFORE INSERT ON records BEGIN SELECT RAISE(ABORT,'delayed'); END;").unwrap();
    assert!(matches!(
        prepare(&c, &mut db, &claim.lease, &target).dispatch(&c, &mut db, &target),
        Err(ClaimError::TargetUnavailable)
    ));
    c.report_uncertain(&mut db, &claim.lease).unwrap();
    c.abandon_employee_save(&mut db, &claim.lease, note())
        .unwrap();
    let (receipt,operation): (String,String) = db.query_row("SELECT receipt,operation_id FROM employee_save_v1 JOIN employee_operation_v2 USING(item_id)",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    writer.execute_batch("DROP TRIGGER delay_delivery").unwrap();
    let payload =
        serde_json::to_string(&[claim.item.name, claim.item.start_month, claim.item.amount])
            .unwrap();
    writer
        .execute(
            "INSERT INTO records(business_key,payload,receipt,operation_id) VALUES(?1,?2,?3,?4)",
            rusqlite::params![claim.item.employee_id, payload, receipt, operation],
        )
        .unwrap();
    historical_client(dir.path(), "abandoned");
    assert_eq!(
        state(&db, &claim.lease),
        ("needs_reconciliation".into(), None)
    );
    assert_eq!(count(&target), 1);
    assert!(db.query_row("SELECT decision='abandoned_unresolved' AND actor=?1 AND evidence=?2 AND reason=?3 FROM employee_resolution_v2",rusqlite::params![note().actor,note().evidence,note().reason],|r|r.get::<_,bool>(0)).unwrap());
}

#[test]
fn unknown_format_blocks_each_save_boundary() {
    for field in ["application_id", "user_version"] {
        let dir = tempdir().unwrap();
        let (mut db, c, claim, target) = seed(dir.path(), LIVE);
        db.pragma_update(None, field, 99).unwrap();
        assert!(initialize(&db).is_err());
        assert!(matches!(
            c.prepare_employee_save(&mut db, &claim.lease, &target),
            Err(ClaimError::DurableStoreRequired)
        ));
        db.pragma_update(None, field, 0).unwrap();
        let permit = prepare(&c, &mut db, &claim.lease, &target);
        db.pragma_update(None, field, 99).unwrap();
        assert!(matches!(
            permit.dispatch(&c, &mut db, &target),
            Err(ClaimError::DurableStoreRequired)
        ));
        assert_eq!(count(&target), 0);
        assert!(matches!(
            c.verify_employee_save(&mut db, &claim.lease, &target),
            Err(ClaimError::DurableStoreRequired)
        ));
        assert_eq!(state(&db, &claim.lease), ("processing".into(), None));
    }
}

#[test]
fn migrated_git_schemas_pass_exact_restore_preflight() {
    for schema in [
        include_str!("fixtures/schema-fa71d33.sql"),
        include_str!("fixtures/schema-ad6eb0e.sql"),
        include_str!("fixtures/schema-24894c5.sql"),
        include_str!("fixtures/schema-3e8f2a7.sql"),
    ] {
        let dir = tempdir().unwrap();
        let source = dir.path().join("queue.sqlite3");
        let db = open(dir.path());
        db.execute_batch(schema).unwrap();
        initialize(&db).unwrap();
        drop(db);
        stage_queue_restore(&source, &dir.path().join("staged.sqlite3")).unwrap();
    }
}
