//! Safety evidence for the Option D test-lab prototype: tamper injection,
//! rollback, crash injection at every rotation/spool/promotion transition,
//! out-of-order completion, capacity, duplicate prevention and ledger continuity.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

struct Lab {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
}

fn lab(cap: i64) -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    create(&dir, "lab", cap).unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) =
        DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, None).unwrap();
    Lab {
        _tmp: tmp,
        root,
        dir,
        target,
        tid,
        db,
        c,
    }
}

impl Lab {
    fn batch(&self, q: &str, n: usize) -> OwnedBatch {
        OwnedBatch::new(q, &self.tid, q, rows(&format!("{q}-"), n, "1.00"))
    }
    fn admit(&mut self, q: &str, n: usize) -> (BatchOutcome, bool) {
        let b = self.batch(q, n);
        b.with(|b| self.c.admit_batch_detail(&mut self.db, &self.target, b))
            .unwrap()
    }
    fn finish(&mut self, q: &str, items: usize) {
        for _ in 0..items {
            let claim = self
                .c
                .claim_next(&mut self.db, q, "w", 600_000)
                .unwrap()
                .expect("claimable");
            let permit = self
                .c
                .prepare_employee_save(&mut self.db, &claim.lease, &self.target)
                .unwrap();
            permit
                .dispatch(&self.c, &mut self.db, &self.target)
                .unwrap();
            assert!(matches!(
                self.c
                    .verify_employee_save(&mut self.db, &claim.lease, &self.target)
                    .unwrap(),
                SaveOutcome::Verified { .. }
            ));
        }
    }
    fn restart(
        &mut self,
        check: EpochCheck,
        anchor: Option<&Anchor>,
    ) -> Result<EpochReport, DError> {
        self.db = open(&self.dir).unwrap();
        let (c, r) = DCoordinator::start_epoch(&self.dir, &mut self.db, check, anchor)?;
        self.c = c;
        Ok(r)
    }
    fn segments(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(segment_dir(&self.dir))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        v.sort();
        v
    }
    fn state(&self, q: &str) -> String {
        self.db
            .query_row(
                &karch::kq(&self.db, "SELECT state FROM d_batch_key WHERE queue_id=?1").unwrap(),
                [q],
                |r| r.get(0),
            )
            .unwrap()
    }
}

fn admitted(o: &BatchOutcome) -> Vec<i64> {
    match o {
        BatchOutcome::Admitted(v) | BatchOutcome::Redelivery(v) => {
            v.iter().map(|a| a.item_id).collect()
        }
        other => panic!("not admitted: {other:?}"),
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to.join("segments")).unwrap();
    fs::copy(active_path(from), active_path(to)).unwrap();
    copy_archive(from, to);
    for e in fs::read_dir(segment_dir(from)).unwrap() {
        let e = e.unwrap();
        fs::copy(e.path(), segment_dir(to).join(e.file_name())).unwrap();
    }
}

fn replace_dir(from: &Path, to: &Path) {
    fs::remove_dir_all(to).unwrap();
    copy_dir(from, to);
}

#[test]
fn segment_schema_matches_active_columns() {
    let l = lab(100);
    let seg = Connection::open_in_memory().unwrap();
    seg.execute_batch(include_str!("../src/format5/segment.sql"))
        .unwrap();
    for t in [
        "employee_work_item_v1",
        "employee_work_attempt_v1",
        "employee_save_v1",
        "employee_operation_v2",
        "employee_resolution_v2",
        "employee_batch_v1",
    ] {
        let cols = |c: &Connection| -> Vec<(String, String)> {
            let mut s = c
                .prepare(&format!(
                    "SELECT name,type FROM pragma_table_info('{t}') ORDER BY cid"
                ))
                .unwrap();
            let v = s
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            v
        };
        assert_eq!(cols(&l.db), cols(&seg), "{t}");
    }
}

#[test]
fn out_of_order_completion_seals_disjoint_ranges() {
    let mut l = lab(1000);
    let a = admitted(&l.admit("A", 3).0);
    let b = admitted(&l.admit("B", 4).0);
    let c = admitted(&l.admit("C", 2).0);
    assert_eq!((a[0], b[0], c[0]), (1, 4, 8));
    l.finish("C", 2);
    l.finish("A", 3);
    let r = l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    assert_eq!((r.batches, r.items), (2, 5));
    assert_eq!(
        (l.state("A"), l.state("B"), l.state("C")),
        ("sealed".into(), "active".into(), "sealed".into())
    );
    // Identity keeps growing past every sealed range.
    let d = admitted(&l.admit("D", 1).0);
    assert_eq!(d, vec![10]);
    l.finish("B", 4);
    l.finish("D", 1);
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    assert_eq!(active_items(&l.db).unwrap(), 0);
    // Segment 1 holds {1..3, 8..9}, segment 2 holds {4..7, 10}: interleaved, never overlapping.
    let seg_of: Vec<i64> = ["A", "B", "C", "D"]
        .iter()
        .map(|q| {
            l.db.query_row(
                &karch::kq(
                    &l.db,
                    "SELECT segment_seq FROM d_batch_key WHERE queue_id=?1",
                )
                .unwrap(),
                [q],
                |r| r.get(0),
            )
            .unwrap()
        })
        .collect();
    assert_eq!(seg_of, vec![1, 2, 1, 2]);
    for q in ["A", "B", "C", "D"] {
        assert!(history(&l.dir, &l.db, q)
            .unwrap()
            .iter()
            .all(|h| h.3.as_deref() == Some("succeeded")));
    }
    l.restart(EpochCheck::FullRelational, None).unwrap();
    // A forged overlapping or out-of-order range is refused by the allocator trigger.
    let err = l.db.execute(
        "INSERT INTO d_batch_key (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,item_lo,item_hi,state)
         VALUES ('F','x','p','i','f',zeroblob(32),zeroblob(32),2,5,6,'active')", []).unwrap_err();
    assert!(err.to_string().contains("next identity range"), "{err}");
}

#[test]
fn duplicate_prevention_across_active_spool_and_history() {
    let mut l = lab(5);
    let a = admitted(&l.admit("A", 3).0);
    let (s, spooled) = l.admit("S", 4);
    assert!(spooled);
    let s = admitted(&s);
    l.finish("A", 3);
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    assert_eq!(l.state("A"), "sealed");
    assert_eq!(l.state("S"), "spooled");
    // Exact redelivery returns the original identities from the immutable files.
    assert_eq!(admitted(&l.admit("A", 3).0), a);
    assert_eq!(admitted(&l.admit("S", 4).0), s);
    // Changed rows under a known submission ID conflict, sealed or spooled.
    for q in ["A", "S"] {
        let b = OwnedBatch::new(q, &l.tid, q, rows("other-", 2, "1.00"));
        assert_eq!(
            b.with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
                .unwrap(),
            BatchOutcome::ConflictingSubmission
        );
    }
    // Same business scope under a new submission ID is a duplicate for review.
    for scope in ["A", "S"] {
        let b = OwnedBatch::new("NEW", &l.tid, scope, rows("n-", 1, "1.00"));
        assert_eq!(
            b.with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
                .unwrap(),
            BatchOutcome::ReviewDuplicate
        );
    }
    // A tampered sealed segment cannot answer a redelivery.
    let seg = l
        .segments()
        .into_iter()
        .find(|p| p.to_string_lossy().contains("history-"))
        .unwrap();
    let mut bytes = fs::read(&seg).unwrap();
    let k = bytes.len() - 100;
    bytes[k] ^= 1;
    fs::write(&seg, bytes).unwrap();
    assert_eq!(
        l.batch("A", 3)
            .with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
            .unwrap(),
        BatchOutcome::HoldIncomplete
    );
}

#[test]
fn capacity_before_and_after_a_1000_item_admission() {
    let mut l = lab(2000);
    admitted(&l.admit("A", 1000).0);
    assert_eq!(active_items(&l.db).unwrap(), 1000);
    // 1000 + 1000 = cap: admitted into active.
    let (_, spooled) = l.admit("B", 1000);
    assert!(!spooled);
    assert_eq!(active_items(&l.db).unwrap(), 2000);
    // Full: the next 1000-item batch is admitted durably into a spool segment, active unchanged.
    let (o, spooled) = l.admit("C", 1000);
    assert!(spooled);
    assert_eq!(admitted(&o), (2001..=3000).collect::<Vec<_>>());
    assert_eq!(active_items(&l.db).unwrap(), 2000);
    // FIFO: a 1-item batch waits behind the spooled 1000-item batch even if it would fit later.
    let (_, spooled) = l.admit("D", 1);
    assert!(spooled);
    assert!(l
        .c
        .claim_next(&mut l.db, "C", "w", 600_000)
        .unwrap()
        .is_none());
    // Finishing 500 items of A frees nothing: a batch rotates only when all of it is terminal.
    l.finish("A", 500);
    assert_eq!(l.c.maintain(&mut l.db, 2000).unwrap(), (0, 0));
    l.finish("A", 500);
    // A rotates; C (1000) fits exactly; D (1) must wait: 2000 + 1 > cap.
    assert_eq!(l.c.maintain(&mut l.db, 2000).unwrap(), (1, 1));
    assert_eq!(active_items(&l.db).unwrap(), 2000);
    assert_eq!(l.state("C"), "active");
    assert_eq!(l.state("D"), "spooled");
}

#[test]
fn large_open_backlog_is_spooled_not_active() {
    // 200 batches x 1000 items = 200,000 open items; the active store stays at the cap.
    let mut l = lab(2000);
    for k in 0..200 {
        let q = format!("Q{k:03}");
        let _ = l.admit(&q, 1000);
    }
    assert_eq!(active_items(&l.db).unwrap(), 2000);
    let spooled: i64 =
        l.db.query_row(
            &karch::kq(
                &l.db,
                "SELECT count(*) FROM d_batch_key WHERE state='spooled'",
            )
            .unwrap(),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spooled, 198);
    let bytes = fs::metadata(active_path(&l.dir)).unwrap().len();
    eprintln!(
        "active store with 2,000 open + 198 spool keys: {bytes} B; directory {} B",
        dir_bytes(&l.dir).unwrap()
    );
    // Epoch start verifies every spool file by hash.
    let r = l.restart(EpochCheck::HashOnly, None).unwrap();
    assert_eq!(r.segments, 198);
}

#[test]
fn tamper_injection() {
    for case in [
        "flip",
        "truncate",
        "delete",
        "extra",
        "swap",
        "stale-copy",
        "spool-flip",
    ] {
        let mut l = lab(4);
        let _ = l.admit("A", 2);
        l.finish("A", 2);
        l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
        let before_b = fs::read(&l.segments()[0]).unwrap();
        let _ = l.admit("B", 2);
        l.finish("B", 2);
        l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
        let _ = l.admit("C", 3);
        let (_, spooled) = l.admit("S", 3);
        assert!(spooled);
        let segs = l.segments();
        let (h1, h2, sp) = (&segs[0], &segs[1], &segs[2]);
        match case {
            "flip" => {
                let mut b = fs::read(h2).unwrap();
                let k = b.len() / 2;
                b[k] ^= 0x40;
                fs::write(h2, b).unwrap();
            }
            "truncate" => fs::OpenOptions::new()
                .write(true)
                .open(h1)
                .unwrap()
                .set_len(4096)
                .unwrap(),
            "delete" => fs::remove_file(h1).unwrap(),
            "extra" => {
                fs::write(
                    segment_dir(&l.dir).join(segment_name("history", 99, &[0u8; 32])),
                    b"x",
                )
                .unwrap();
            }
            "swap" => {
                let a = fs::read(h1).unwrap();
                fs::write(h1, fs::read(h2).unwrap()).unwrap();
                fs::write(h2, a).unwrap();
            }
            "stale-copy" => fs::write(h2, &before_b).unwrap(),
            "spool-flip" => {
                let mut b = fs::read(sp).unwrap();
                let k = b.len() - 10;
                b[k] ^= 1;
                fs::write(sp, b).unwrap();
            }
            _ => unreachable!(),
        }
        // Inside the running epoch, decisions read only the active store and keep going
        // (finding 5: the fault-domain split). Only reads of the changed file fail closed.
        let c_claim = l.c.claim_next(&mut l.db, "C", "w", 600_000).unwrap();
        assert!(c_claim.is_some(), "{case}: active work continues mid-epoch");
        let hist_a = history(&l.dir, &l.db, "A");
        let hist_b = history(&l.dir, &l.db, "B");
        match case {
            "flip" | "stale-copy" => assert!(hist_b.is_err() && hist_a.is_ok(), "{case}"),
            "truncate" | "delete" => assert!(hist_a.is_err() && hist_b.is_ok(), "{case}"),
            "swap" => assert!(hist_a.is_err() && hist_b.is_err(), "{case}"),
            _ => assert!(hist_a.is_ok() && hist_b.is_ok(), "{case}"),
        }
        if case == "spool-flip" {
            // Promotion fails closed when capacity frees up.
            let lease = c_claim.unwrap().lease;
            l.c.prepare_employee_save(&mut l.db, &lease, &l.target)
                .unwrap()
                .dispatch(&l.c, &mut l.db, &l.target)
                .unwrap();
            l.c.verify_employee_save(&mut l.db, &lease, &l.target)
                .unwrap();
            l.finish("C", 2);
            l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
            assert!(
                matches!(l.c.promote(&mut l.db), Err(DError::SegmentIntegrity(_))),
                "{case}"
            );
        }
        // The next epoch refuses to start.
        let err = l.restart(EpochCheck::HashOnly, None).unwrap_err();
        assert!(
            matches!(
                err,
                DError::SegmentIntegrity(_) | DError::RollbackSuspected(_)
            ),
            "{case}: {err}"
        );
        eprintln!("tamper {case}: next epoch refused: {err}");
    }
}

#[test]
fn rollback_detection_with_and_without_anchor() {
    // Active-only rollback: indistinguishable from a crash without an anchor (same as R31 today).
    let mut l = lab(100);
    let anchor = Anchor {
        path: l.root.join("anchor.json"),
    };
    l.restart(EpochCheck::HashOnly, Some(&anchor)).unwrap();
    let _ = l.admit("A", 2);
    let snap = l.root.join("snap-active.sqlite");
    // Under a WAL journal the admitted rows are still in the -wal file; fold them into the
    // main file first so the copy is the state after admission in both journal modes.
    l.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    fs::copy(active_path(&l.dir), &snap).unwrap();
    l.finish("A", 2);
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    l.restart(EpochCheck::HashOnly, Some(&anchor)).unwrap();
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    fs::copy(&snap, active_path(&l.dir)).unwrap();
    let err = l.restart(EpochCheck::HashOnly, Some(&anchor)).unwrap_err();
    assert!(matches!(err, DError::RollbackSuspected(_)), "{err}");
    eprintln!("active-only rollback with anchor: {err}");
    // Without the anchor the restored store starts: the newer segment is the next sequence
    // number and is discarded as a crash leftover. Detection needs the external anchor.
    eprintln!("segments before: {:?}", l.segments());
    let r = l.restart(EpochCheck::HashOnly, None).unwrap();
    eprintln!("report: {r:?}");
    assert_eq!(r.orphans_removed, 1);
    assert_eq!(l.state("A"), "active");

    // Whole-directory rollback across an epoch boundary.
    let mut l = lab(100);
    let anchor = Anchor {
        path: l.root.join("anchor.json"),
    };
    l.restart(EpochCheck::HashOnly, Some(&anchor)).unwrap();
    let _ = l.admit("A", 1);
    l.finish("A", 1);
    let snap = l.root.join("snap-dir");
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    copy_dir(&l.dir, &snap);
    l.restart(EpochCheck::HashOnly, Some(&anchor)).unwrap();
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    l.restart(EpochCheck::HashOnly, Some(&anchor)).unwrap();
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    replace_dir(&snap, &l.dir);
    let err = l.restart(EpochCheck::HashOnly, Some(&anchor)).unwrap_err();
    assert!(matches!(err, DError::RollbackSuspected(_)), "{err}");
    eprintln!("whole-directory rollback with anchor: {err}");
    assert!(
        l.restart(EpochCheck::HashOnly, None).is_ok(),
        "without an anchor a consistent old directory is accepted"
    );

    // Whole-directory rollback inside one epoch (no epoch started after the snapshot):
    // the anchor only advances at epoch start, so this is not detected.
    let mut l = lab(100);
    let anchor = Anchor {
        path: l.root.join("anchor.json"),
    };
    l.restart(EpochCheck::HashOnly, Some(&anchor)).unwrap();
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    let snap = l.root.join("snap2");
    copy_dir(&l.dir, &snap);
    l.db = open(&l.dir).unwrap();
    // The same epoch keeps working; the coordinator crashes before any new epoch.
    let (c, _) = DCoordinator::start_epoch(&l.dir, &mut l.db, EpochCheck::HashOnly, None).unwrap();
    l.c = c;
    let _ = l.admit("A", 1);
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    replace_dir(&snap, &l.dir);
    let r = l.restart(EpochCheck::HashOnly, Some(&anchor));
    eprintln!(
        "rollback within one anchor interval: {:?}",
        r.as_ref().map(|_| "accepted").map_err(|e| e.to_string())
    );
}

fn crash_child(dir: &Path, fault: &str) {
    let status = run_crash_child(dir, fault);
    assert!(
        !status.success() && status.code() != Some(3),
        "{fault}: fault point not reached ({status:?})"
    );
}

#[test]
fn crash_at_every_rotation_transition() {
    for fault in [
        Fault::AfterTempWrite,
        Fault::AfterRename,
        Fault::BeforeCommit,
        Fault::AfterCommit,
    ] {
        let mut l = lab(100);
        let _ = l.admit("A", 3);
        l.finish("A", 3);
        let _ = l.admit("B", 2);
        let before_a = history(&l.dir, &l.db, "A").unwrap();
        if fault == Fault::BeforeCommit {
            close_store(std::mem::replace(
                &mut l.db,
                Connection::open_in_memory().unwrap(),
            ))
            .unwrap();
            crash_child(&l.dir, "rotate-before-commit");
        } else {
            assert!(l.c.rotate(&mut l.db, 1000, fault).is_err());
        }
        let r = l.restart(EpochCheck::FullRelational, None).unwrap();
        let expected_state = if fault == Fault::AfterCommit {
            "sealed"
        } else {
            "active"
        };
        assert_eq!(l.state("A"), expected_state, "{fault:?}");
        assert_eq!(history(&l.dir, &l.db, "A").unwrap(), before_a, "{fault:?}");
        let leftovers = l.segments().len();
        eprintln!("rotation crash {fault:?}: recovered, orphans removed {}, segments {leftovers}, A {expected_state}", r.orphans_removed);
        // Rotation completes on retry; B is unaffected and still claimable.
        l.c.rotate(&mut l.db, 1000, Fault::None).unwrap();
        assert_eq!(l.state("A"), "sealed");
        assert!(l
            .c
            .claim_next(&mut l.db, "B", "w", 600_000)
            .unwrap()
            .is_some());
        l.restart(EpochCheck::FullRelational, None).unwrap();
    }
}

#[test]
fn crash_at_every_spool_and_promotion_transition() {
    for fault in [
        Fault::SpoolAfterRename,
        Fault::PromoteBeforeCommit,
        Fault::PromoteAfterCommit,
    ] {
        let mut l = lab(3);
        let _ = l.admit("A", 3);
        if fault == Fault::SpoolAfterRename {
            INJECT.with(|i| i.set(fault));
            let b = l.batch("S", 2);
            assert!(b
                .with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
                .is_err());
            INJECT.with(|i| i.set(Fault::None));
            let r = l.restart(EpochCheck::HashOnly, None).unwrap();
            assert_eq!(r.orphans_removed, 1);
            // Not admitted: a resubmission is a fresh admission with the same identities.
            let (o, spooled) = l.admit("S", 2);
            assert!(spooled);
            assert_eq!(admitted(&o), vec![4, 5]);
            eprintln!("spool crash: leftover file removed, resubmission admitted with the same identities");
            continue;
        }
        let _ = l.admit("S", 2);
        l.finish("A", 3);
        l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
        if fault == Fault::PromoteBeforeCommit {
            close_store(std::mem::replace(
                &mut l.db,
                Connection::open_in_memory().unwrap(),
            ))
            .unwrap();
            crash_child(&l.dir, "promote-before-commit");
            l.restart(EpochCheck::HashOnly, None).unwrap();
            assert_eq!(l.state("S"), "spooled");
            assert!(l.c.promote(&mut l.db).unwrap().is_some());
        } else {
            INJECT.with(|i| i.set(fault));
            assert!(l.c.promote(&mut l.db).is_err());
            INJECT.with(|i| i.set(Fault::None));
            let r = l.restart(EpochCheck::HashOnly, None).unwrap();
            assert_eq!(r.orphans_removed, 1);
        }
        assert_eq!(l.state("S"), "active");
        l.finish("S", 2);
        l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
        l.restart(EpochCheck::FullRelational, None).unwrap();
        eprintln!("promotion crash {fault:?}: recovered");
    }
}

#[test]
fn ledger_continuity_and_snapshot_races() {
    let mut l = lab(100);
    let _ = l.admit("A", 3);
    l.finish("A", 3);
    let before = expected_ledger(&l.db, &l.tid).unwrap();
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    // The carried per-batch digest reproduces the live ledger exactly.
    assert_eq!(expected_ledger(&l.db, &l.tid).unwrap(), before);
    assert_eq!(observe(&l.target, &l.tid), Some(before));
    assert!(matches!(l.admit("B", 2).0, BatchOutcome::Admitted(_)));
    // A dispatched but unverified save changes the target first: admission holds (fail closed).
    let claim =
        l.c.claim_next(&mut l.db, "B", "w", 600_000)
            .unwrap()
            .unwrap();
    l.c.prepare_employee_save(&mut l.db, &claim.lease, &l.target)
        .unwrap()
        .dispatch(&l.c, &mut l.db, &l.target)
        .unwrap();
    assert_eq!(
        l.batch("C", 1)
            .with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
            .unwrap(),
        BatchOutcome::HoldUnresolved
    );
    l.c.verify_employee_save(&mut l.db, &claim.lease, &l.target)
        .unwrap();
    assert!(matches!(l.admit("C", 1).0, BatchOutcome::Admitted(_)));
    // A record written outside the queue, attributed or not, breaks continuity.
    for (op, label) in [
        (
            Some(r#"["A","A-00000001"]"#),
            "attributed to a sealed batch",
        ),
        (None, "unattributed"),
    ] {
        let t = Connection::open(&l.target).unwrap();
        t.execute("INSERT INTO records(business_key,payload,receipt,operation_id) VALUES('x','[]','r-x',?1)", [op]).unwrap();
        let q = format!("D{}", label.len());
        assert_eq!(
            l.batch(&q, 1)
                .with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
                .unwrap(),
            BatchOutcome::HoldIncomplete,
            "{label}"
        );
        t.execute("DELETE FROM records WHERE receipt='r-x'", [])
            .unwrap();
    }
    // A tampered carried digest (attacker with SQL access who restores the exact catalog).
    let sql: String =
        l.db.query_row(
            "SELECT sql FROM sqlite_schema WHERE name='d_key_update'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let _ = sql;
    // Round 8 (D30): through a raw connection with the archive attached read-write,
    // so the tamper also reaches A's key once it lives in the key archive.
    tamper_keys(
        &raw_store(&l.dir),
        &["d_key_update"],
        "UPDATE d_batch_key SET ledger_sha256=zeroblob(32) WHERE queue_id='A'",
        rusqlite::params![],
    );
    // Round 2 (R2-A): v1 held this admission as HoldIncomplete (unattributed). The
    // mismatch path now rechecks the carried-key commitments and fails closed as an
    // integrity fault in the carried history.
    assert!(matches!(
        l.batch("E", 1)
            .with(|b| l.c.admit_batch(&mut l.db, &l.target, b)),
        Err(AdmissionError::Coordinator(ClaimError::IncompleteHistory))
    ));
    // The v1 hash-only epoch still does not re-derive carried digests (kept as the v1
    // comparator); the Round 2 bound epoch and the full relational epoch refuse.
    assert!(l.restart(EpochCheck::HashOnly, None).is_ok());
    let bound = l.restart(EpochCheck::Bound, None).unwrap_err();
    assert!(matches!(bound, DError::SegmentIntegrity(_)), "{bound}");
    let err = l.restart(EpochCheck::FullRelational, None).unwrap_err();
    assert!(matches!(err, DError::SegmentIntegrity(_)), "{err}");
    eprintln!("tampered carried digest: admission refused as carried-history fault; hash-only epoch accepted; bound epoch refused: {bound}; full epoch refused: {err}");
}

/// Crash-injection child entry (re-executed by `run_crash_child`; a no-op otherwise).
#[test]
fn format5_crash_child() {
    crash_child_entry();
}
