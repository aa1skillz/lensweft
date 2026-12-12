use super::{BatchOutcome::*, *};
use crate::{admit, initialize, initialize_employee_target, stage_queue_restore, SaveOutcome};
use std::{env, path::PathBuf, process::Command, sync::Barrier, thread};
use tempfile::{tempdir, TempDir};

const ROW: Employee<'static> = Employee {
    id: "007",
    name: "Synthetic",
    start_month: "01/2026",
    amount: "1.00",
};
const A: Binding<'static> = Binding {
    queue_id: "A",
    workflow_id: "employee:v1",
    revision_hash: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    profile_hash: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
};
const B: Binding<'static> = Binding { queue_id: "B", ..A };

struct Lab {
    _dir: TempDir,
    path: PathBuf,
    target: PathBuf,
    id: String,
    coordinator: Coordinator,
}
impl Lab {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let path = dir.path().join("queue.sqlite3");
        let target = dir.path().join("target.sqlite3");
        initialize_employee_target(&target).unwrap();
        let id = file_identity(&target).unwrap();
        let mut db = Connection::open(&path).unwrap();
        initialize(&db).unwrap();
        enable_batch_admission(&mut db).unwrap();
        initialize(&db).unwrap();
        let coordinator = Coordinator::start_epoch(&mut db).unwrap();
        Self {
            _dir: dir,
            path,
            target,
            id,
            coordinator,
        }
    }
    fn db(&self) -> Connection {
        Connection::open(&self.path).unwrap()
    }
    fn batch(&self) -> Batch<'_> {
        request(&self.id)
    }
    fn submit(&self, b: &Batch) -> BatchOutcome {
        self.coordinator
            .admit_batch(&mut self.db(), &self.target, b)
            .unwrap()
    }
    fn race(&self, left: &Batch, right: &Batch) -> [BatchOutcome; 2] {
        let start = Barrier::new(2);
        let [mut one, mut two] = [self.db(), self.db()];
        let run = |db: &mut Connection, b: &Batch| {
            let empty = db.query_row("SELECT count(*) FROM employee_batch_v1", [], |r| {
                r.get::<_, i64>(0)
            });
            start.wait();
            assert_eq!(empty.unwrap(), 0);
            self.coordinator.admit_batch(db, &self.target, b).unwrap()
        };
        thread::scope(|scope| {
            let writer = scope.spawn(|| run(&mut one, left));
            let result = run(&mut two, right);
            [writer.join().unwrap(), result]
        })
    }
    fn save(&self, queue: &str) {
        let mut db = self.db();
        let claim = self
            .coordinator
            .claim_next(&mut db, queue, "worker", 60_000)
            .unwrap()
            .unwrap();
        assert!(matches!(
            self.coordinator
                .save_employee(&mut db, &claim.lease, &self.target)
                .unwrap(),
            SaveOutcome::Verified { .. }
        ));
        assert!(self
            .coordinator
            .claim_next(&mut db, queue, "worker", 60_000)
            .unwrap()
            .is_none());
    }
    // Independent target scan. No status, receipt or queue filter.
    fn oracle(&self, ids: &[&str]) {
        let db =
            Connection::open_with_flags(&self.target, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut stmt = db
            .prepare("SELECT operation_id,business_key,payload FROM records ORDER BY operation_id")
            .unwrap();
        let actual = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let wanted: Vec<_> = ids
            .iter()
            .map(|id| {
                (
                    format!(r#"["{id}","007"]"#),
                    "007".to_owned(),
                    r#"["Synthetic","01/2026","1.00"]"#.to_owned(),
                )
            })
            .collect();
        assert_eq!(actual, wanted);
    }
}
fn request(id: &str) -> Batch<'_> {
    Batch {
        binding: &A,
        target_file_id: id,
        process_id: "payroll",
        intent_id: "regular",
        period_id: "jan",
        source_sha256: Sha256::digest(b"007,Synthetic,01/2026,1.00\n").into(),
        rows: &[ROW],
    }
}

fn counts(db: &Connection) -> (i64, i64, i64) {
    db.query_row(
        "SELECT (SELECT count(*) FROM employee_batch_v1),
                (SELECT count(*) FROM employee_work_item_v1),
                (SELECT count(*) FROM employee_operation_v2)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

#[test]
fn competing_submissions_reserve_once_even_with_another_digest() {
    for same_bytes in [true, false] {
        let lab = Lab::new();
        let other = Batch {
            binding: &B,
            source_sha256: if same_bytes {
                lab.batch().source_sha256
            } else {
                [1; 32]
            },
            ..lab.batch()
        };
        let results = lab.race(&lab.batch(), &other);
        let winner = results
            .iter()
            .position(|r| matches!(r, Admitted(_)))
            .unwrap();
        assert_eq!(results[1 - winner], ReviewDuplicate);
        assert_eq!(counts(&lab.db()), (1, 1, 1));
        let id = ["A", "B"][winner];
        lab.save(id);
        lab.oracle(&[id]);
    }
}

#[test]
fn same_id_redelivers_or_conflicts_without_mutation() {
    let lab = Lab::new();
    let results = lab.race(&lab.batch(), &lab.batch());
    let winner = results
        .iter()
        .position(|r| matches!(r, Admitted(_)))
        .unwrap();
    let Admitted(items) = &results[winner] else {
        unreachable!()
    };
    let replay = Redelivery(vec![Admission {
        item_id: items[0].item_id,
        inserted: false,
    }]);
    assert_eq!(results[1 - winner], replay);
    for changed in [
        Batch {
            source_sha256: [2; 32],
            ..lab.batch()
        },
        Batch {
            period_id: "feb",
            ..lab.batch()
        },
        Batch {
            rows: &[Employee {
                amount: "2.00",
                ..ROW
            }],
            ..lab.batch()
        },
        Batch {
            rows: &[ROW, Employee { id: "7", ..ROW }],
            ..lab.batch()
        },
    ] {
        assert_eq!(lab.submit(&changed), ConflictingSubmission);
    }
    assert!(admit(&mut lab.db(), &A, &[Employee { id: "7", ..ROW }]).is_err());
    lab.save("A");
    assert_eq!(lab.submit(&lab.batch()), replay);
    lab.oracle(&["A"]);
}

#[test]
fn same_bytes_distinct_intent_or_period_are_independent() {
    for (intent_id, period_id) in [("bonus", "jan"), ("regular", "feb")] {
        let lab = Lab::new();
        let other = Batch {
            binding: &B,
            intent_id,
            period_id,
            ..lab.batch()
        };
        assert!(lab
            .race(&lab.batch(), &other)
            .iter()
            .all(|r| matches!(r, Admitted(_))));
        lab.save("A");
        lab.save("B");
        lab.oracle(&["A", "B"]);
    }
}

#[test]
fn exact_keys_and_atomic_failure_on_second_item() {
    let lab = Lab::new();
    let batch = Batch {
        rows: &[
            ROW,
            Employee { id: "7", ..ROW },
            Employee { id: "007 ", ..ROW },
        ],
        ..lab.batch()
    };
    let mut db = lab.db();
    db.execute_batch(
        "CREATE TEMP TRIGGER inject BEFORE INSERT ON main.employee_work_item_v1
        WHEN NEW.employee_id='7' BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;",
    )
    .unwrap();
    assert!(matches!(
        lab.coordinator.admit_batch(&mut db, &lab.target, &batch),
        Err(AdmissionError::Storage(_))
    ));
    assert_eq!(counts(&lab.db()), (0, 0, 0));
    assert!(matches!(lab.submit(&batch), Admitted(_)));
    assert_eq!(counts(&db), (1, 3, 3));
}

#[test]
fn stale_epoch_lost_ack_and_wrong_target_fail_closed() {
    let lab = Lab::new();
    let mut db = lab.db();
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    let lease = lab
        .coordinator
        .claim_next(&mut db, "A", "worker", 60_000)
        .unwrap()
        .unwrap()
        .lease;
    let other = lab.path.with_file_name("other.sqlite3");
    initialize_employee_target(&other).unwrap();
    assert!(lab
        .coordinator
        .prepare_employee_save(&mut db, &lease, &other)
        .is_err());
    lab.coordinator
        .prepare_employee_save(&mut db, &lease, &lab.target)
        .unwrap()
        .dispatch(&lab.coordinator, &mut db, &lab.target)
        .unwrap();
    let current = Coordinator::start_epoch(&mut db).unwrap();
    assert!(matches!(
        lab.coordinator
            .admit_batch(&mut db, &lab.target, &lab.batch()),
        Err(AdmissionError::Coordinator(ClaimError::StaleEpoch))
    ));
    let next = Batch {
        binding: &B,
        period_id: "feb",
        ..lab.batch()
    };
    for batch in [&lab.batch(), &next] {
        assert_eq!(
            current.admit_batch(&mut db, &lab.target, batch).unwrap(),
            HoldUnresolved
        );
    }
    current.quarantine_lost(&mut db, &lease).unwrap();
    assert!(current
        .retry_unspent_employee_save(&mut db, &lease)
        .is_err());
    assert_eq!(counts(&db), (1, 1, 1));
    lab.oracle(&["A"]);
}

#[test]
fn incomplete_or_changed_evidence_holds() {
    let lab = Lab::new();
    assert_eq!(
        lab.submit(&Batch {
            period_id: "",
            ..lab.batch()
        }),
        HoldIncomplete
    );
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    lab.save("A");
    Connection::open(&lab.target)
        .unwrap()
        .execute("UPDATE records SET payload='changed'", [])
        .unwrap();
    assert_eq!(
        lab.submit(&Batch {
            binding: &B,
            intent_id: "bonus",
            ..lab.batch()
        }),
        HoldIncomplete
    );
    assert_eq!(counts(&lab.db()), (1, 1, 1));
}

#[test]
fn migration_is_explicit_and_legacy_history_is_never_inferred() {
    let lab = Lab::new();
    let mut db = Connection::open(lab.path.with_file_name("legacy.sqlite3")).unwrap();
    initialize(&db).unwrap();
    let coord = Coordinator::start_epoch(&mut db).unwrap();
    assert_eq!(
        coord
            .admit_batch(&mut db, &lab.target, &lab.batch())
            .unwrap(),
        HoldIncomplete
    );
    let original = admit(&mut db, &A, &[ROW]).unwrap();
    assert!(matches!(
        enable_batch_admission(&mut db),
        Err(ClaimError::IncompleteHistory)
    ));
    assert!(!enabled(&db).unwrap());
    assert_eq!(
        original[0].item_id,
        admit(&mut db, &A, &[ROW]).unwrap()[0].item_id
    );
}

#[test]
fn restored_store_retains_audit_but_blocks_admission_and_successor() {
    let lab = Lab::new();
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    let mut db = lab.db();
    let lease = lab
        .coordinator
        .claim_next(&mut db, "A", "worker", 60_000)
        .unwrap()
        .unwrap()
        .lease;
    drop(
        lab.coordinator
            .prepare_employee_save(&mut db, &lease, &lab.target)
            .unwrap(),
    );
    drop(db);
    let path = lab.path.with_file_name("restored.sqlite3");
    stage_queue_restore(&lab.path, &path).unwrap();
    let mut db = Connection::open(path).unwrap();
    let current = Coordinator::start_epoch(&mut db).unwrap();
    current.quarantine_lost(&mut db, &lease).unwrap();
    assert!(matches!(
        current.retry_unspent_employee_save(&mut db, &lease),
        Err(ClaimError::RestoreQuarantined)
    ));
    assert!(matches!(
        current.admit_batch(&mut db, &lab.target, &lab.batch()),
        Err(AdmissionError::Coordinator(ClaimError::RestoreQuarantined))
    ));
    assert_eq!(counts(&db), (1, 1, 1));
    assert!(
        Coordinator::outstanding(&db, "A")
            .unwrap()
            .unwrap()
            .needs_reconciliation
    );
}

#[test]
fn process_exit_at_commit_boundary() {
    const DIR: &str = "LENSWEFT_BATCH_CRASH_FIXTURE";
    if let Some(dir) = env::var_os(DIR) {
        let path = PathBuf::from(dir);
        let mut db = Connection::open(path.join("queue.sqlite3")).unwrap();
        let target = path.join("target.sqlite3");
        let id = file_identity(&target).unwrap();
        let coord = Coordinator::start_epoch(&mut db).unwrap();
        let result = coord
            .admit_batch_inner(&mut db, &target, &request(&id), || {
                if env::var_os("BATCH_BEFORE_COMMIT").is_some() {
                    std::process::exit(41);
                }
            })
            .unwrap();
        assert!(matches!(result, Admitted(_)));
        std::process::exit(42);
    }
    for before in [true, false] {
        let lab = Lab::new();
        let mut child = Command::new(env::current_exe().unwrap());
        child
            .args(["--exact", "batch::tests::process_exit_at_commit_boundary"])
            .env(DIR, lab._dir.path())
            .env_remove("BATCH_BEFORE_COMMIT");
        if before {
            child.env("BATCH_BEFORE_COMMIT", "1");
        }
        assert_eq!(
            child.status().unwrap().code(),
            Some(if before { 41 } else { 42 })
        );
        let mut db = lab.db();
        initialize(&db).unwrap();
        assert_eq!(counts(&db), if before { (0, 0, 0) } else { (1, 1, 1) });
        let current = Coordinator::start_epoch(&mut db).unwrap();
        let result = current
            .admit_batch(&mut db, &lab.target, &lab.batch())
            .unwrap();
        assert!(matches!(
            (before, result),
            (true, Admitted(_)) | (false, Redelivery(_))
        ));
        assert_eq!(counts(&db), (1, 1, 1));
    }
}

#[test]
fn interrupted_migration_preserves_original_format_and_epoch() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("migration.sqlite3");
    let mut db = Connection::open(&path).unwrap();
    initialize(&db).unwrap();
    let original = Coordinator::start_epoch(&mut db).unwrap();
    db.execute_batch(
        "CREATE TEMP TRIGGER fail_migration BEFORE DELETE ON main.employee_queue_coordinator_v1
        BEGIN SELECT RAISE(ABORT,'fixture interruption'); END;",
    )
    .unwrap();
    assert!(enable_batch_admission(&mut db).is_err());
    drop(db);
    let mut db = Connection::open(path).unwrap();
    assert!(restore::matches_queue_schema(&db, false).unwrap());
    assert!(original
        .claim_next(&mut db, "A", "worker", 60_000)
        .unwrap()
        .is_none());
    enable_batch_admission(&mut db).unwrap();
    assert!(matches!(
        original.claim_next(&mut db, "A", "worker", 60_000),
        Err(ClaimError::StaleEpoch)
    ));
}

#[test]
fn old_protocol_cannot_extend_a_batch_or_spend_an_existing_permit() {
    let lab = Lab::new();
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    let mut db = lab.db();
    let lease = lab
        .coordinator
        .claim_next(&mut db, "A", "worker", 60_000)
        .unwrap()
        .unwrap()
        .lease;
    drop(
        lab.coordinator
            .prepare_employee_save(&mut db, &lease, &lab.target)
            .unwrap(),
    );
    db.create_scalar_function(
        "employee_writer_protocol",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_INNOCUOUS,
        |_| Ok(3_i64),
    )
    .unwrap();
    assert!(db
        .execute(
            "UPDATE employee_save_v1 SET permit_spent_at=CURRENT_TIMESTAMP",
            []
        )
        .is_err());
    assert!(db.execute("INSERT INTO employee_work_item_v1(queue_id,employee_id,name,start_month,amount,workflow_id,revision_hash,profile_hash)
        SELECT 'B', employee_id,name,start_month,amount,workflow_id,revision_hash,profile_hash FROM employee_work_item_v1",[]).is_err());
    assert_eq!(counts(&db), (1, 1, 1));
    assert_eq!(
        db.query_row(
            "SELECT count(permit_spent_at) FROM employee_save_v1",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn conflicting_requests_racing_under_one_id_have_one_winner() {
    let lab = Lab::new();
    let changed = Batch {
        rows: &[Employee {
            amount: "2.00",
            ..ROW
        }],
        ..lab.batch()
    };
    let results = lab.race(&lab.batch(), &changed);
    let winner = results
        .iter()
        .position(|r| matches!(r, Admitted(_)))
        .unwrap();
    assert_eq!(results[1 - winner], ConflictingSubmission);
    assert_eq!(counts(&lab.db()), (1, 1, 1));
    assert_eq!(
        lab.db()
            .query_row("SELECT amount FROM employee_work_item_v1", [], |r| r
                .get::<_, String>(0))
            .unwrap(),
        ["1.00", "2.00"][winner]
    );
}
