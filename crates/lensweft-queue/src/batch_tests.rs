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
        if ids.is_empty() {
            assert!(!db
                .prepare("SELECT 1 FROM records")
                .unwrap()
                .exists([])
                .unwrap());
            return;
        }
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
    assert_eq!(
        current
            .admit_batch(&mut db, &lab.target, &lab.batch())
            .unwrap(),
        Redelivery(vec![Admission {
            item_id: lease.item_id,
            inserted: false
        }])
    );
    assert_eq!(
        current.admit_batch(&mut db, &lab.target, &next).unwrap(),
        HoldUnresolved
    );
    current.quarantine_lost(&mut db, &lease).unwrap();
    assert!(current
        .retry_unspent_employee_save(&mut db, &lease)
        .is_err());
    assert_eq!(counts(&db), (1, 1, 1));
    lab.oracle(&["A"]);
}

// Freeze the original owned decoder and framing independently of field().
fn owned_evidence(db: &Connection, sql: &str) -> rusqlite::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        hash.update(row.get::<_, i64>(0)?.to_be_bytes());
        for index in 1..5 {
            let text: String = row.get(index)?;
            hash.update((text.len() as u64).to_be_bytes());
            hash.update(text.as_bytes());
        }
    }
    Ok(hash.finalize().into())
}

#[test]
fn evidence_matches_owned_text_and_column_errors() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE sample(id, key, payload, receipt, operation)")
        .unwrap();
    let sql = "SELECT * FROM sample ORDER BY id";
    assert_eq!(evidence(&db, sql, []), owned_evidence(&db, sql));
    db.execute(
        "INSERT INTO sample VALUES(2,?1,?2,?3,?4)",
        params!["007", "a\0b", "", "é"],
    )
    .unwrap();
    db.execute(
        "INSERT INTO sample VALUES(-1,?1,?2,?3,?4)",
        params!["7", " ", "界".repeat(65536), "e\u{301}"],
    )
    .unwrap();
    let expected = owned_evidence(&db, sql).unwrap();
    assert_eq!(evidence(&db, sql, []).unwrap(), expected);
    assert_ne!(
        evidence(&db, "SELECT * FROM sample ORDER BY id DESC", []).unwrap(),
        expected
    );

    for bad in [
        "NULL",
        "x'303037'",
        "7",
        "1.5",
        "CAST(x'61ff' AS TEXT)",
        "CAST(x'e282' AS TEXT)",
    ] {
        for index in 0..4 {
            let mut fields = ["'ok'"; 4];
            fields[index] = bad;
            let query = format!("SELECT 1,{}", fields.join(","));
            assert_eq!(
                evidence(&db, &query, []).unwrap_err(),
                owned_evidence(&db, &query).unwrap_err(),
                "{query}"
            );
        }
    }
    for query in ["SELECT 1,'a','b','c'", "SELECT '1','a','b','c','d'"] {
        assert_eq!(
            evidence(&db, query, []).unwrap_err(),
            owned_evidence(&db, query).unwrap_err()
        );
    }
}

#[test]
fn malformed_evidence_holds_target_or_reports_ledger_error_without_writes() {
    let lab = Lab::new();
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    lab.save("A");
    let next = Batch {
        binding: &B,
        intent_id: "bonus",
        ..lab.batch()
    };
    let target = Connection::open(&lab.target).unwrap();
    let mut db = lab.db();
    let operation: String = target
        .query_row("SELECT operation_id FROM records", [], |r| r.get(0))
        .unwrap();
    for bad in ["CAST(x'ff' AS TEXT)", "x'303037'", "NULL"] {
        target
            .execute(&format!("UPDATE records SET operation_id={bad}"), [])
            .unwrap();
        assert_eq!(observe(&lab.target, &lab.id), None);
        assert_eq!(
            lab.coordinator
                .admit_batch(&mut db, &lab.target, &next)
                .unwrap(),
            HoldIncomplete
        );
        assert_eq!(db.total_changes(), 0);
    }

    target
        .execute("UPDATE records SET operation_id=?1", [operation])
        .unwrap();
    lab.oracle(&["A"]);

    // Simulate a corrupt verified receipt with the guarded catalog restored.
    let writer = lab.db();
    initialize(&writer).unwrap();
    corrupt_history(
        &writer,
        "batch_redeem",
        "UPDATE employee_save_v1 SET receipt=CAST(x'ff' AS TEXT)",
    );
    let Err(AdmissionError::Storage(error)) =
        lab.coordinator.admit_batch(&mut db, &lab.target, &next)
    else {
        panic!("corrupt ledger must surface a storage error");
    };
    assert_eq!(
        error,
        owned_evidence(
            &writer,
            "SELECT 1,'a','b',receipt,'d' FROM employee_save_v1"
        )
        .unwrap_err()
    );
    assert_eq!(db.total_changes(), 0);
    assert_eq!(counts(&lab.db()), (1, 1, 1));
}

#[test]
fn incomplete_or_changed_evidence_holds() {
    let lab = Lab::new();
    assert!(matches!(
        lab.coordinator.admit_batch(
            &mut lab.db(),
            &lab.target,
            &Batch {
                period_id: "",
                ..lab.batch()
            }
        ),
        Err(AdmissionError::InvalidBinding)
    ));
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
            .admit_batch_inner(&mut db, &target, &request(&id), observe, || {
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

fn abandon(c: &Coordinator, db: &mut Connection, lease: &crate::Lease) {
    c.abandon_employee_save(
        db,
        lease,
        crate::ResolutionNote {
            actor: "operator",
            evidence: "fixture audit",
            reason: "retire without repeating",
        },
    )
    .unwrap();
}

fn pair(lab: &Lab) {
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    assert!(matches!(
        lab.submit(&Batch {
            binding: &B,
            intent_id: "bonus",
            ..lab.batch()
        }),
        Admitted(_)
    ));
}

fn claim(c: &Coordinator, db: &mut Connection, queue: &str) -> crate::Lease {
    c.claim_next(db, queue, "worker", 60_000)
        .unwrap()
        .unwrap()
        .lease
}

#[test]
fn abandoned_unprepared_attempt_does_not_poison_history() {
    let lab = Lab::new();
    let mut db = lab.db();
    let c = &lab.coordinator;
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    let lease = claim(c, &mut db, "A");
    c.report_uncertain(&mut db, &lease).unwrap();
    abandon(c, &mut db, &lease);
    assert!(c.retry_unspent_employee_save(&mut db, &lease).is_err());
    assert!(c
        .claim_next(&mut db, "A", "worker", 60_000)
        .unwrap()
        .is_none());
    let next = lab.submit(&Batch {
        binding: &B,
        intent_id: "bonus",
        ..lab.batch()
    });
    assert!(matches!(next, Admitted(_)), "{next:?}");
    lab.save("B");
    lab.oracle(&["B"]);
}

#[test]
fn blocked_target_refuses_claim_before_creating_an_attempt() {
    let lab = Lab::new();
    pair(&lab);
    let mut db = lab.db();
    let c = &lab.coordinator;
    let lease = claim(c, &mut db, "A");
    let _permit = c
        .prepare_employee_save(&mut db, &lease, &lab.target)
        .unwrap();
    let result = c.claim_next(&mut db, "B", "second", 60_000);
    assert_eq!(Coordinator::outstanding(&db, "B").unwrap(), None);
    assert!(matches!(result, Ok(None)));
}

#[test]
fn redelivery_returns_ordered_ids_during_save_without_state_changes() {
    let lab = Lab::new();
    let batch = Batch {
        rows: &[Employee { id: "z", ..ROW }, ROW],
        ..lab.batch()
    };
    let Admitted(mut ids) = lab.submit(&batch) else {
        panic!()
    };
    for item in &mut ids {
        item.inserted = false;
    }
    let expected = Redelivery(ids);
    let mut db = lab.db();
    let c = &lab.coordinator;
    let lease = claim(c, &mut db, "A");
    let permit = c
        .prepare_employee_save(&mut db, &lease, &lab.target)
        .unwrap();
    let mut reader = lab.db();
    let check =
        |reader: &mut Connection, spent: i64| {
            let before = reader.total_changes();
            assert_eq!(
                c.admit_batch(reader, &lab.target, &batch).unwrap(),
                expected
            );
            assert_eq!(reader.total_changes(), before);
            let snapshot = reader.query_row(
            "SELECT count(*),count(permit_spent_at),count(verified_at) FROM employee_save_v1",
            [],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))
        ).unwrap();
            assert_eq!(snapshot, (1, spent, 0));
            assert_eq!(counts(reader), (1, 2, 2));
            assert_eq!(
                Coordinator::outstanding(reader, "A")
                    .unwrap()
                    .unwrap()
                    .lease,
                lease
            );
        };
    check(&mut reader, 0);
    assert_eq!(
        lab.submit(&Batch {
            source_sha256: [9; 32],
            ..batch
        }),
        ConflictingSubmission
    );
    permit.dispatch(c, &mut db, &lab.target).unwrap();
    check(&mut reader, 1);
    let target =
        Connection::open_with_flags(&lab.target, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(
        target
            .query_row(
                "SELECT count(*),min(business_key) FROM records",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            )
            .unwrap(),
        (1, "z".into())
    );
}

#[test]
fn contended_admission_keeps_pre_writer_snapshot_after_verification() {
    contended_admission(true, HoldIncomplete);
}

#[test]
fn contended_admission_holds_unverified_save() {
    contended_admission(false, HoldUnresolved);
}

fn contended_admission(verify: bool, expected: BatchOutcome) {
    use std::{sync::mpsc::channel, time::Duration};
    const LIMIT: Duration = Duration::from_secs(15);

    let lab = Lab::new();
    let c = &lab.coordinator;
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    let mut writer = lab.db();
    let lease = claim(c, &mut writer, "A");
    let permit = c
        .prepare_employee_save(&mut writer, &lease, &lab.target)
        .unwrap();
    let next = Batch {
        binding: &B,
        intent_id: "bonus",
        ..lab.batch()
    };
    let mut admission = lab.db();
    let (busy, waiting) = channel();
    let (resume, retry) = channel();
    admission
        .busy_handler(Some(move |n| {
            n == 0 && busy.send(()).is_ok() && retry.recv_timeout(LIMIT).is_ok()
        }))
        .unwrap();

    let (release, delayed) = channel();
    let (observed, snapshot) = channel();
    let outcome = thread::scope(|scope| {
        // B can read its hint and target, but its first BEGIN IMMEDIATE must wait.
        let guard = durable_queue_tx(&mut writer).unwrap();
        let pending = scope.spawn(|| {
            let caller = thread::current().id();
            let read = move |path: &Path, id: &str| {
                // Model a worker first scheduled after A's Save. The serial
                // caller completes the real read before reaching SQLITE_BUSY.
                if thread::current().id() != caller {
                    delayed.recv_timeout(LIMIT).unwrap();
                }
                let digest = observe(path, id);
                observed.send(digest).unwrap();
                digest
            };
            c.admit_batch_inner(&mut admission, &lab.target, &next, read, || {})
                .unwrap()
        });
        waiting.recv_timeout(LIMIT).unwrap();
        guard.commit().unwrap();
        permit.dispatch(c, &mut writer, &lab.target).unwrap();
        if verify {
            assert!(matches!(
                c.verify_employee_save(&mut writer, &lease, &lab.target)
                    .unwrap(),
                SaveOutcome::Verified { .. }
            ));
        }
        let _ = release.send(()); // The serial read has dropped its receiver.
        assert!(snapshot.recv_timeout(LIMIT).unwrap().is_some());
        resume.send(()).unwrap();
        pending.join().unwrap()
    });

    assert_eq!(outcome, expected);
    assert_eq!(admission.total_changes(), 0);
    assert_eq!(counts(&writer), (1, 1, 1));
    let effects: (i64, i64, i64, i64, i64) = writer
        .query_row(
            "SELECT count(*),count(permit_spent_at),count(verified_at),
                (SELECT count(*) FROM employee_work_attempt_v1),
                (SELECT count(*) FROM employee_resolution_v2) FROM employee_save_v1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(effects, (1, 1, i64::from(verify), 1, 0));
    blocked_claim(c, &mut writer, "B");
    refused(c, &mut writer, &lease);
    lab.oracle(&["A"]);
}

fn blocked_claim(c: &Coordinator, db: &mut Connection, queue: &str) {
    let before = db.total_changes();
    assert!(c
        .claim_next(db, queue, "contender", 60_000)
        .unwrap()
        .is_none());
    assert_eq!(db.total_changes(), before);
    assert_eq!(Coordinator::outstanding(db, queue).unwrap(), None);
}

#[test]
fn concurrent_claims_have_one_owner_until_verification() {
    let lab = Lab::new();
    pair(&lab);
    race_claims(&lab, &lab.coordinator, 1, false);
}

fn race_claims(lab: &Lab, c: &Coordinator, attempts: i64, fenced: bool) {
    let [mut one, mut two] = [lab.db(), lab.db()];
    let barrier = Barrier::new(2);
    let attempt = |db: &mut Connection, q: &str| {
        barrier.wait();
        c.claim_next(db, q, "worker", 60_000).unwrap()
    };
    let (winner, loser) = thread::scope(|s| {
        let left = s.spawn(|| attempt(&mut one, "A"));
        let right = attempt(&mut two, "B");
        match (left.join().unwrap(), right) {
            (Some(a), None) => (a, "B"),
            (None, Some(b)) => (b, "A"),
            _ => panic!("expected one target owner"),
        }
    });
    if fenced {
        assert_eq!(loser, "B");
        assert_eq!(winner.lease.generation, 2);
    }
    blocked_claim(c, &mut two, loser);
    assert_eq!(
        one.query_row("SELECT count(*) FROM employee_work_attempt_v1", [], |r| r
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        attempts
    );
    let permit = c
        .prepare_employee_save(&mut one, &winner.lease, &lab.target)
        .unwrap();
    blocked_claim(c, &mut two, loser);
    permit.dispatch(c, &mut one, &lab.target).unwrap();
    blocked_claim(c, &mut two, loser);
    assert!(matches!(
        c.verify_employee_save(&mut one, &winner.lease, &lab.target)
            .unwrap(),
        SaveOutcome::Verified { .. }
    ));
    let next = claim(c, &mut two, loser);
    assert!(matches!(
        c.save_employee(&mut two, &next, &lab.target).unwrap(),
        SaveOutcome::Verified { .. }
    ));
    lab.oracle(&["A", "B"]);
}

#[test]
fn restart_unprepared_holds_until_explicit_abandonment_in_either_order() {
    for (owner, other) in [("A", "B"), ("B", "A")] {
        let lab = Lab::new();
        pair(&lab);
        let mut db = lab.db();
        let c = Coordinator::start_epoch(&mut db).unwrap();
        let lease = claim(&c, &mut db, owner);
        blocked_claim(&c, &mut db, other);
        drop(db);
        let mut db = lab.db();
        let next = Coordinator::start_epoch(&mut db).unwrap();
        blocked_claim(&next, &mut db, other);
        next.quarantine_lost(&mut db, &lease).unwrap();
        blocked_claim(&next, &mut db, other);
        abandon(&next, &mut db, &lease);
        refused(&next, &mut db, &lease);
        assert!(c
            .prepare_employee_save(&mut db, &lease, &lab.target)
            .is_err());
        blocked_claim(&next, &mut db, owner);
        let current = claim(&next, &mut db, other);
        assert!(matches!(
            next.save_employee(&mut db, &current, &lab.target).unwrap(),
            SaveOutcome::Verified { .. }
        ));
        lab.oracle(&[other]);
        let audit=db.query_row("SELECT state,prepared,decision FROM employee_work_attempt_v1 JOIN employee_resolution_v2 USING(item_id,generation)",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?))).unwrap();
        assert_eq!(
            audit,
            (
                "needs_reconciliation".into(),
                0,
                "abandoned_unresolved".into()
            )
        );
    }
}

#[test]
fn prepared_or_spent_abandonment_keeps_target_held_but_other_targets_run() {
    for spent in [false, true] {
        let lab = Lab::new();
        pair(&lab);
        let mut db = lab.db();
        let lease = claim(&lab.coordinator, &mut db, "B");
        let permit = lab
            .coordinator
            .prepare_employee_save(&mut db, &lease, &lab.target)
            .unwrap();
        if spent {
            permit
                .dispatch(&lab.coordinator, &mut db, &lab.target)
                .unwrap();
        }
        drop(db);
        let mut db = lab.db();
        let c = Coordinator::start_epoch(&mut db).unwrap();
        blocked_claim(&c, &mut db, "A");
        c.quarantine_lost(&mut db, &lease).unwrap();
        if spent {
            refused(&c, &mut db, &lease);
        }
        abandon(&c, &mut db, &lease);
        blocked_claim(&c, &mut db, "A");
        assert!(c.retry_unspent_employee_save(&mut db, &lease).is_err());
        let other = lab.path.with_file_name("other.sqlite3");
        initialize_employee_target(&other).unwrap();
        let id = file_identity(&other).unwrap();
        let binding = Binding { queue_id: "C", ..A };
        let b = Batch {
            binding: &binding,
            ..request(&id)
        };
        assert!(matches!(
            c.admit_batch(&mut db, &other, &b).unwrap(),
            Admitted(_)
        ));
        let active = claim(&c, &mut db, "C");
        assert!(matches!(
            c.save_employee(&mut db, &active, &other).unwrap(),
            SaveOutcome::Verified { .. }
        ));
        blocked_claim(&c, &mut db, "A");
        let target =
            Connection::open_with_flags(&lab.target, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert_eq!(
            target
                .query_row("SELECT count(*) FROM records", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            i64::from(spent)
        );
    }
}

#[test]
fn fenced_successor_keeps_the_target_until_verification() {
    let lab = Lab::new();
    pair(&lab);
    let mut db = lab.db();
    let first = claim(&lab.coordinator, &mut db, "A");
    let stale = lab
        .coordinator
        .prepare_employee_save(&mut db, &first, &lab.target)
        .unwrap();
    let c = Coordinator::start_epoch(&mut db).unwrap();
    c.quarantine_lost(&mut db, &first).unwrap();
    c.retry_unspent_employee_save(&mut db, &first).unwrap();
    blocked_claim(&c, &mut db, "B");
    let second = claim(&c, &mut db, "A");
    assert_eq!((second.item_id, second.generation), (first.item_id, 2));
    assert!(stale
        .dispatch(&lab.coordinator, &mut db, &lab.target)
        .is_err());
    blocked_claim(&c, &mut db, "B");
    assert!(matches!(
        c.save_employee(&mut db, &second, &lab.target).unwrap(),
        SaveOutcome::Verified { .. }
    ));
    let b = claim(&c, &mut db, "B");
    assert!(matches!(
        c.save_employee(&mut db, &b, &lab.target).unwrap(),
        SaveOutcome::Verified { .. }
    ));
    lab.oracle(&["A", "B"]);
}

#[test]
fn retained_history_cannot_be_deleted_replaced_or_reissued() {
    let lab = Lab::new();
    pair(&lab);
    let c = &lab.coordinator;
    let mut db = lab.db();
    let lease = claim(c, &mut db, "A");
    let permit = c
        .prepare_employee_save(&mut db, &lease, &lab.target)
        .unwrap();
    assert!(matches!(
        c.prepare_employee_save(&mut db, &lease, &lab.target),
        Err(ClaimError::SaveAlreadyPrepared)
    ));
    permit.dispatch(c, &mut db, &lab.target).unwrap();
    c.report_uncertain(&mut db, &lease).unwrap();
    abandon(c, &mut db, &lease);
    for recursive in [true, false] {
        db.pragma_update(None, "recursive_triggers", recursive)
            .unwrap();
        for table in [
            "employee_save_v1",
            "employee_work_attempt_v1",
            "employee_resolution_v2",
            "employee_operation_v2",
        ] {
            for sql in [
                format!("DELETE FROM {table}"),
                format!("INSERT OR REPLACE INTO {table} SELECT * FROM {table}"),
            ] {
                assert!(db.execute(&sql, []).is_err(), "{sql}");
            }
        }
    }
    for sql in [
        "UPDATE employee_work_attempt_v1 SET prepared=0",
        "UPDATE employee_save_v1 SET permit_spent_at=NULL",
        "UPDATE employee_save_v1 SET receipt='replacement'",
        "UPDATE employee_resolution_v2 SET decision='retry_unspent'",
        "UPDATE employee_operation_v2 SET operation_id='other'",
    ] {
        assert!(db.execute(sql, []).is_err(), "{sql}");
    }
    assert!(c
        .prepare_employee_save(&mut db, &lease, &lab.target)
        .is_err());
    blocked_claim(c, &mut db, "B");
    lab.oracle(&["A"]);
}

// Fault injection outside the trusted writer. Restore the exact DDL so the
// data checks themselves must catch the loss, even on a fresh connection.
fn remove_history(db: &Connection, trigger: &str, table: &str) {
    corrupt_history(db, trigger, &format!("DELETE FROM {table}"));
}

fn corrupt_history(db: &Connection, trigger: &str, sql: &str) {
    let ddl: String = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name=?1",
            [trigger],
            |r| r.get(0),
        )
        .unwrap();
    db.execute_batch(&format!("DROP TRIGGER {trigger}; {sql}; {ddl};"))
        .unwrap();
    assert!(restore::matches_queue_schema(db, true).unwrap());
}

#[test]
fn lost_permit_is_not_an_unprepared_attempt() {
    let lab = Lab::new();
    pair(&lab);
    let c = &lab.coordinator;
    let mut db = lab.db();
    let lease = claim(c, &mut db, "A");
    let stale = c
        .prepare_employee_save(&mut db, &lease, &lab.target)
        .unwrap();
    remove_history(&db, "batch_keep_save", "employee_save_v1");
    assert_eq!(lab.submit(&lab.batch()), HoldIncomplete);
    assert!(matches!(
        c.prepare_employee_save(&mut db, &lease, &lab.target),
        Err(ClaimError::IncompleteHistory)
    ));
    assert!(stale.dispatch(c, &mut db, &lab.target).is_err());
    c.report_uncertain(&mut db, &lease).unwrap();
    refused(c, &mut db, &lease);
    assert!(matches!(
        c.claim_next(&mut db, "B", "other", 60_000),
        Err(ClaimError::IncompleteHistory)
    ));
    assert_eq!(Coordinator::outstanding(&db, "B").unwrap(), None);
}

#[test]
fn membership_or_catalog_loss_blocks_redelivery_and_restore() {
    let lab = Lab::new();
    pair(&lab);
    let mut db = lab.db();
    remove_history(&db, "batch_keep_operation", "employee_operation_v2");
    assert_eq!(lab.submit(&lab.batch()), HoldIncomplete);
    db.execute_batch("DROP TRIGGER batch_keep_attempt").unwrap();
    assert!(initialize(&db).is_err());
    assert!(lab
        .coordinator
        .admit_batch(&mut db, &lab.target, &lab.batch())
        .is_err());
    assert!(lab
        .coordinator
        .claim_next(&mut db, "A", "worker", 60_000)
        .is_err());
    drop(db);
    assert!(stage_queue_restore(&lab.path, &lab.path.with_file_name("invalid.sqlite3")).is_err());
}

#[test]
fn same_count_wrong_member_and_incomplete_set_both_refuse_redelivery() {
    let lab = Lab::new();
    let db = lab.db();
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    let sql: String = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name='employee_work_item_immutable_v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    db.execute_batch(&format!(
        "DROP TRIGGER employee_work_item_immutable_v1;
        UPDATE employee_work_item_v1 SET amount='2.00'; {sql};"
    ))
    .unwrap();
    assert_eq!(lab.submit(&lab.batch()), HoldIncomplete);
    db.pragma_update(None, "foreign_keys", false).unwrap();
    remove_history(&db, "batch_no_item_delete", "employee_work_item_v1");
    assert_eq!(lab.submit(&lab.batch()), HoldIncomplete);
}

#[test]
fn unprepared_release_advances_to_the_next_item_without_reissuing() {
    let lab = Lab::new();
    let mut db = lab.db();
    let c = &lab.coordinator;
    let batch = Batch {
        rows: &[Employee { id: "first", ..ROW }, ROW],
        ..lab.batch()
    };
    let Admitted(ids) = lab.submit(&batch) else {
        panic!()
    };
    let lease = claim(c, &mut db, "A");
    c.report_uncertain(&mut db, &lease).unwrap();
    assert!(c
        .claim_next(&mut db, "A", "worker", 60_000)
        .unwrap()
        .is_none());
    assert!(c
        .prepare_employee_save(&mut db, &lease, &lab.target)
        .is_err());
    abandon(c, &mut db, &lease);
    let next = claim(c, &mut db, "A");
    assert_eq!((next.item_id, next.generation), (ids[1].item_id, 1));
    assert!(matches!(
        c.save_employee(&mut db, &next, &lab.target).unwrap(),
        SaveOutcome::Verified { .. }
    ));
    blocked_claim(c, &mut db, "A");
    lab.oracle(&["A"]);
}

#[test]
fn redelivery_refuses_another_target_and_a_downgraded_format() {
    let lab = Lab::new();
    let mut db = lab.db();
    let c = &lab.coordinator;
    assert!(matches!(lab.submit(&lab.batch()), Admitted(_)));
    let other = lab.path.with_file_name("other.sqlite3");
    initialize_employee_target(&other).unwrap();
    assert_eq!(
        c.admit_batch(&mut db, &other, &lab.batch()).unwrap(),
        HoldIncomplete
    );
    db.pragma_update(None, "user_version", 0).unwrap();
    assert!(c.admit_batch(&mut db, &lab.target, &lab.batch()).is_err());
    assert!(c.claim_next(&mut db, "A", "worker", 60_000).is_err());
    assert_eq!(Coordinator::outstanding(&db, "A").unwrap(), None);
}

fn never_prepared(lab: &Lab, db: &mut Connection) -> (Coordinator, crate::Lease) {
    let first = claim(&lab.coordinator, db, "A");
    let current = Coordinator::start_epoch(db).unwrap();
    current.quarantine_lost(db, &first).unwrap();
    (current, first)
}

#[test]
fn explicit_never_issued_successor_verifies_once_and_preserves_identity() {
    let lab = Lab::new();
    let Admitted(mut original) = lab.submit(&lab.batch()) else {
        panic!()
    };
    let mut db = lab.db();
    let (c, first) = never_prepared(&lab, &mut db);
    c.retry_unspent_employee_save(&mut db, &first).unwrap();
    let second = claim(&c, &mut db, "A");
    assert_eq!((second.item_id, second.generation), (first.item_id, 2));
    let other = lab.path.with_file_name("other.sqlite3");
    initialize_employee_target(&other).unwrap();
    assert!(c.prepare_employee_save(&mut db, &second, &other).is_err());
    assert!(matches!(
        c.save_employee(&mut db, &second, &lab.target).unwrap(),
        SaveOutcome::Verified { .. }
    ));
    blocked_claim(&c, &mut db, "A");
    original[0].inserted = false;
    assert_eq!(
        c.admit_batch(&mut db, &lab.target, &lab.batch()).unwrap(),
        Redelivery(original)
    );
    lab.oracle(&["A"]);
    let audit = Connection::open_with_flags(&lab.path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert!(audit
        .prepare(
            "SELECT 1 FROM employee_resolution_v2 r
        JOIN employee_operation_v2 o USING(item_id,operation_id)
        JOIN employee_work_attempt_v1 a USING(item_id,generation)
        WHERE a.prepared=0 AND a.generation=1 AND r.decision='retry_unspent'
          AND r.actor='coordinator' AND r.evidence='no permit issued (prepared=0)'"
        )
        .unwrap()
        .exists([])
        .unwrap());
    assert_eq!(
        audit
            .query_row(
                "SELECT count(*),min(generation),count(verified_at) FROM employee_save_v1",
                [],
                |r| Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?
                ))
            )
            .unwrap(),
        (1, 2, 1)
    );
}

#[test]
fn reservation_replace_cannot_change_submission_or_business_tuple() {
    let lab = Lab::new();
    let retained = [None, Some(4), Some(5), Some(6)].map(|protocol| {
        let db = lab.db();
        db.pragma_update(None, "recursive_triggers", false).unwrap();
        if let Some(version) = protocol {
            db.create_scalar_function(
                "employee_writer_protocol",
                0,
                rusqlite::functions::FunctionFlags::SQLITE_INNOCUOUS,
                move |_| Ok(version),
            )
            .unwrap();
        }
        assert_eq!(counts(&db), (0, 0, 0));
        (protocol, db)
    });
    pair(&lab);
    for (protocol, db) in retained {
        if protocol != Some(6) {
            assert!(db.execute("INSERT INTO employee_batch_v1
                SELECT 'C',target_file_id,process_id,'new',period_id,source_sha256,request_sha256,item_count,admitted_at
                FROM employee_batch_v1 WHERE queue_id='A'", []).is_err());
        }
        for (queue, intent) in [("A", "new"), ("C", "regular"), ("B", "regular")] {
            let result = db.execute(
                "INSERT OR REPLACE INTO employee_batch_v1
                SELECT ?1,target_file_id,process_id,?2,period_id,source_sha256,request_sha256,item_count,admitted_at
                FROM employee_batch_v1 WHERE queue_id='A'",
                [queue, intent],
            );
            assert!(result.is_err(), "{protocol:?} {queue} {intent}");
        }
        assert!(db.execute("INSERT OR REPLACE INTO employee_batch_v1(rowid,queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count)
            SELECT 1,'C',target_file_id,process_id,'new',period_id,source_sha256,request_sha256,item_count FROM employee_batch_v1 WHERE queue_id='A'",[]).is_err());
        assert_eq!(db.total_changes(), 0);
    }
    assert_eq!(counts(&lab.db()), (2, 2, 2));
    assert!(matches!(lab.submit(&lab.batch()), Redelivery(_)));
}

fn refused(c: &Coordinator, db: &mut Connection, lease: &crate::Lease) {
    let writes = db.total_changes();
    assert!(c.retry_unspent_employee_save(db, lease).is_err());
    assert_eq!(db.total_changes(), writes);
}

#[test]
fn never_issued_requires_current_quarantine_and_exact_catalog() {
    let lab = Lab::new();
    pair(&lab);
    let mut db = lab.db();
    let first = claim(&lab.coordinator, &mut db, "A");
    refused(&lab.coordinator, &mut db, &first);
    let c = Coordinator::start_epoch(&mut db).unwrap();
    c.quarantine_lost(&mut db, &first).unwrap();
    refused(&lab.coordinator, &mut db, &first);
    db.execute_batch("DROP TRIGGER batch_witness").unwrap();
    refused(&c, &mut db, &first);
    assert!(Coordinator::start_epoch(&mut db).is_err());
    assert!(stage_queue_restore(&lab.path, &lab.path.with_file_name("bad.sqlite3")).is_err());
}

#[test]
fn lost_second_attempt_can_only_be_abandoned() {
    let lab = Lab::new();
    pair(&lab);
    let mut db = lab.db();
    let (c, first) = never_prepared(&lab, &mut db);
    c.retry_unspent_employee_save(&mut db, &first).unwrap();
    refused(&c, &mut db, &first);
    let second = claim(&c, &mut db, "A");
    let c = Coordinator::start_epoch(&mut db).unwrap();
    c.quarantine_lost(&mut db, &second).unwrap();
    refused(&c, &mut db, &second);
    blocked_claim(&c, &mut db, "B");
    abandon(&c, &mut db, &second);
    blocked_claim(&c, &mut db, "A");
    assert!(matches!(
        c.admit_batch(&mut db, &lab.target, &lab.batch()).unwrap(),
        Redelivery(_)
    ));
    let audit = Connection::open_with_flags(&lab.path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(
        audit
            .query_row(
                "SELECT decision FROM employee_resolution_v2 WHERE generation=2",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "abandoned_unresolved"
    );
    lab.oracle(&[]);
    claim(&c, &mut db, "B");
}

#[test]
fn never_issued_pending_slot_only_occupies_target_on_claim() {
    for order in [Some(("A", "B")), Some(("B", "A")), None] {
        let lab = Lab::new();
        pair(&lab);
        let mut db = lab.db();
        let (c, first) = never_prepared(&lab, &mut db);
        c.retry_unspent_employee_save(&mut db, &first).unwrap();
        let c = Coordinator::start_epoch(&mut db).unwrap();
        if let Some((winner, loser)) = order {
            let lease = claim(&c, &mut db, winner);
            blocked_claim(&c, &mut lab.db(), loser);
            assert!(matches!(
                c.save_employee(&mut db, &lease, &lab.target).unwrap(),
                SaveOutcome::Verified { .. }
            ));
            let other = claim(&c, &mut db, loser);
            assert!(matches!(
                c.save_employee(&mut db, &other, &lab.target).unwrap(),
                SaveOutcome::Verified { .. }
            ));
            lab.oracle(&["A", "B"]);
        } else {
            race_claims(&lab, &c, 2, false);
        }
    }
}

#[test]
fn retry_and_abandon_serialize_to_one_resolution() {
    let lab = Lab::new();
    pair(&lab);
    let (c, first) = never_prepared(&lab, &mut lab.db());
    let barrier = Barrier::new(2);
    let mut one = lab.db();
    let mut two = lab.db();
    let retried = thread::scope(|scope| {
        let retry = scope.spawn(|| {
            barrier.wait();
            c.retry_unspent_employee_save(&mut one, &first)
        });
        barrier.wait();
        let abandoned = c.abandon_employee_save(
            &mut two,
            &first,
            crate::ResolutionNote {
                actor: "operator",
                evidence: "fixture audit",
                reason: "retire without repeating",
            },
        );
        let retried = retry.join().unwrap().is_ok();
        assert_ne!(retried, abandoned.is_ok());
        retried
    });
    assert_eq!(
        one.query_row(
            "SELECT count(*),min(decision) FROM employee_resolution_v2",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        )
        .unwrap(),
        (
            1,
            if retried {
                "retry_unspent"
            } else {
                "abandoned_unresolved"
            }
            .into()
        )
    );
    assert_eq!(
        c.claim_next(&mut one, "A", "worker", 60_000)
            .unwrap()
            .is_some(),
        retried
    );
    lab.oracle(&[]);
}

#[test]
fn pending_never_issued_successor_stays_blocked_on_restore() {
    let lab = Lab::new();
    pair(&lab);
    let (c, first) = never_prepared(&lab, &mut lab.db());
    c.retry_unspent_employee_save(&mut lab.db(), &first)
        .unwrap();
    let path = lab.path.with_file_name("restore.sqlite3");
    stage_queue_restore(&lab.path, &path).unwrap();
    let mut db = Connection::open(path).unwrap();
    let current = Coordinator::start_epoch(&mut db).unwrap();
    let writes = db.total_changes();
    assert!(matches!(
        current.claim_next(&mut db, "A", "worker", 60000),
        Err(ClaimError::RestoreQuarantined)
    ));
    assert_eq!(db.total_changes(), writes);
    assert!(db
        .prepare("SELECT 1 FROM employee_resolution_v2 WHERE decision='retry_unspent'")
        .unwrap()
        .exists([])
        .unwrap());
    lab.oracle(&[]);
}

#[test]
fn successor_commit_boundary() {
    const PATH: &str = "LENSWEFT_SUCCESSOR_CRASH_DB";
    if let Some(path) = env::var_os(PATH) {
        let mut db = Connection::open(PathBuf::from(path)).unwrap();
        let c = Coordinator::start_epoch(&mut db).unwrap();
        let lost = Coordinator::outstanding(&db, "A").unwrap().unwrap();
        c.retry_before_commit(&mut db, &lost.lease, || {
            if env::var_os("EXIT_BEFORE_COMMIT").is_some() {
                std::process::exit(41);
            }
        })
        .unwrap();
        std::process::exit(42);
    }
    for before in [true, false] {
        let lab = Lab::new();
        pair(&lab);
        let (_, first) = never_prepared(&lab, &mut lab.db());
        let mut child = Command::new(env::current_exe().unwrap());
        child
            .args(["--exact", "batch::tests::successor_commit_boundary"])
            .env(PATH, &lab.path)
            .env_remove("EXIT_BEFORE_COMMIT");
        if before {
            child.env("EXIT_BEFORE_COMMIT", "1");
        }
        assert_eq!(
            child.status().unwrap().code(),
            Some(if before { 41 } else { 42 })
        );
        let mut db = lab.db();
        let c = Coordinator::start_epoch(&mut db).unwrap();
        assert_eq!(
            Coordinator::outstanding(&db, "A").unwrap().is_some(),
            before
        );
        if before {
            assert!(c
                .claim_next(&mut db, "A", "worker", 60000)
                .unwrap()
                .is_none());
            c.retry_unspent_employee_save(&mut db, &first).unwrap();
        }
        refused(&c, &mut db, &first);
        let next = claim(&c, &mut db, "A");
        assert_eq!(next.generation, 2);
        assert!(matches!(
            c.save_employee(&mut db, &next, &lab.target).unwrap(),
            SaveOutcome::Verified { .. }
        ));
        blocked_claim(&c, &mut db, "A");
        lab.oracle(&["A"]);
    }
}

#[test]
fn invalid_scope_is_rejected_and_preexisting_evidence_is_held() {
    let lab = Lab::new();
    let mut db = lab.db();
    for bad in [" ", &"x".repeat(257), "a\0b"] {
        assert!(matches!(
            lab.coordinator.admit_batch(
                &mut db,
                &lab.target,
                &Batch {
                    intent_id: bad,
                    ..lab.batch()
                }
            ),
            Err(AdmissionError::InvalidBinding)
        ));
    }
    Connection::open(&lab.target)
        .unwrap()
        .execute(
            "INSERT INTO records(business_key,payload,receipt) VALUES('existing','[]','old')",
            [],
        )
        .unwrap();
    assert_eq!(
        lab.coordinator
            .admit_batch(&mut db, &lab.target, &lab.batch())
            .unwrap(),
        HoldIncomplete
    );
    assert_eq!(db.total_changes(), 0);
}

#[test]
fn prepared_successor_wins_concurrent_claims_even_after_restart() {
    let lab = Lab::new();
    pair(&lab);
    let mut db = lab.db();
    let c = &lab.coordinator;
    let lease = claim(c, &mut db, "A");
    drop(
        c.prepare_employee_save(&mut db, &lease, &lab.target)
            .unwrap(),
    );
    c.report_uncertain(&mut db, &lease).unwrap();
    c.retry_unspent_employee_save(&mut db, &lease).unwrap();
    let restarted = Coordinator::start_epoch(&mut db).unwrap();
    race_claims(&lab, &restarted, 2, true);
}

#[test]
fn legacy_absence_of_save_is_insufficient() {
    let dir = tempdir().unwrap();
    let mut db = Connection::open(dir.path().join("legacy.sqlite3")).unwrap();
    initialize(&db).unwrap();
    admit(&mut db, &A, &[ROW]).unwrap();
    let c = Coordinator::start_epoch(&mut db).unwrap();
    let lease = claim(&c, &mut db, "A");
    c.report_uncertain(&mut db, &lease).unwrap();
    refused(&c, &mut db, &lease);
}
