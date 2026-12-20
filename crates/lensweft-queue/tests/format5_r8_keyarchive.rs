//! Round 8, D30: sealed batch-key archive (lab switch, created with `key_archive`).
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

struct Lab {
    _tmp: tempfile::TempDir,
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
    let mut opts = CreateOptions::from_env();
    opts.key_archive = true;
    create_with(&dir, "lab", cap, opts).unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) =
        DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, None).unwrap();
    Lab {
        _tmp: tmp,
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
    fn batch_scope(&self, q: &str, scope: &str, n: usize) -> OwnedBatch {
        OwnedBatch::new(q, &self.tid, scope, rows(&format!("{q}-"), n, "1.00"))
    }
    fn admit(&mut self, q: &str, n: usize) -> BatchOutcome {
        let b = self.batch(q, n);
        b.with(|b| self.c.admit_batch(&mut self.db, &self.target, b))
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
    fn restart(&mut self, check: EpochCheck) -> Result<EpochReport, DError> {
        self.db = open(&self.dir)?;
        let (c, r) = DCoordinator::start_epoch(&self.dir, &mut self.db, check, None)?;
        self.c = c;
        Ok(r)
    }
    /// (active key rows, archived rows, archive mark)
    fn counts(&self) -> (i64, i64, i64) {
        self.db
            .query_row(
                "SELECT (SELECT count(*) FROM main.d_batch_key),
                        (SELECT count(*) FROM ka.k_batch_key),
                        (SELECT hw FROM main.d_key_archive)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    }
    fn counts_refreshed(&self) -> (i64, i64, i64) {
        karch::refresh(&self.db).unwrap();
        self.counts()
    }
    fn state(&self, q: &str) -> Option<String> {
        self.db
            .query_row("SELECT state FROM k_all WHERE queue_id=?1", [q], |r| {
                r.get(0)
            })
            .ok()
    }
    fn cycle(&mut self, q: &str, n: usize) {
        assert!(matches!(self.admit(q, n), BatchOutcome::Admitted(_)));
        self.finish(q, n);
        self.c
            .rotate(&mut self.db, i64::MAX, Fault::None)
            .unwrap()
            .unwrap();
    }
}

fn ids(o: &BatchOutcome) -> Vec<i64> {
    match o {
        BatchOutcome::Admitted(v) | BatchOutcome::Redelivery(v) => {
            v.iter().map(|a| a.item_id).collect()
        }
        other => panic!("not admitted: {other:?}"),
    }
}

fn crash_child(dir: &Path, fault: &str) {
    let status = run_crash_child(dir, fault);
    assert!(
        !status.success() && status.code() != Some(3),
        "{fault}: {status:?}"
    );
}

#[test]
fn active_store_holds_no_sealed_keys_and_lookups_stay_exact() {
    let mut l = lab(100);
    for i in 0..12 {
        l.cycle(&format!("B{i:02}"), 3);
    }
    let (active, archived, hw) = l.counts();
    assert_eq!(active, 0, "sealed keys left the active store");
    assert_eq!(archived, 12);
    assert!(hw >= 12);
    assert_eq!(l.state("B03").as_deref(), Some("sealed"));
    // Idempotent retry of an archived batch: same items, read from its sealed file.
    let first = ids(&l.admit("B03", 3));
    assert_eq!(first, vec![10, 11, 12]);
    // Same submission ID, different content: conflict.
    let other = OwnedBatch::new("B03", &l.tid, "B03", rows("X-", 3, "2.00"));
    let o = other
        .with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
        .unwrap();
    assert!(matches!(o, BatchOutcome::ConflictingSubmission), "{o:?}");
    // New submission ID reusing an archived business scope: review duplicate.
    let dup = l.batch_scope("NEW", "B05", 2);
    let o = dup
        .with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
        .unwrap();
    assert!(matches!(o, BatchOutcome::ReviewDuplicate), "{o:?}");
    // A fresh batch takes the next identity range after every archived one.
    assert_eq!(ids(&l.admit("FRESH", 2)), vec![37, 38]);
    // Status reads sealed history through the archive.
    assert_eq!(history(&l.dir, &l.db, "B07").unwrap().len(), 3);
    // Strict epoch over archived keys.
    l.restart(EpochCheck::FullRelational).unwrap();
    l.restart(EpochCheck::HashOnly).unwrap();
}

#[test]
fn active_file_does_not_grow_with_history() {
    let mut l = lab(100);
    let page = |l: &Lab| -> i64 {
        l.db.query_row(
            "SELECT count(*) FROM dbstat WHERE name LIKE 'd_batch_key%'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(-1)
    };
    for i in 0..10 {
        l.cycle(&format!("W{i:03}"), 2);
    }
    let early = page(&l);
    for i in 10..200 {
        l.cycle(&format!("W{i:03}"), 2);
    }
    let late = page(&l);
    let (active, archived, _) = l.counts();
    eprintln!(
        "d_batch_key pages after 10 rotations {early}, after 200 {late}; archived {archived}"
    );
    assert_eq!(active, 0);
    assert_eq!(archived, 200);
    if early >= 0 {
        assert_eq!(early, late, "active key pages bounded");
    }
}

#[test]
fn crash_after_archive_commit_leaves_ignored_orphans() {
    let mut l = lab(100);
    l.cycle("A", 2);
    assert!(matches!(l.admit("B", 2), BatchOutcome::Admitted(_)));
    l.finish("B", 2);
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    crash_child(&l.dir, "rotate-after-archive-commit");
    l.restart(EpochCheck::FullRelational).unwrap();
    // B's keys reached the archive but the active half never committed.
    let (active, archived, hw) = l.counts();
    eprintln!("after crash: active {active} archived {archived} hw {hw}");
    assert_eq!(active, 1);
    assert_eq!(archived, 2, "orphan present in the file");
    assert_eq!(l.state("B").as_deref(), Some("active"), "orphan invisible");
    // Retry of B while its orphan exists is an active redelivery, not a duplicate.
    assert!(matches!(l.admit("B", 2), BatchOutcome::Redelivery(_)));
    // The next rotation purges and re-archives.
    l.c.rotate(&mut l.db, i64::MAX, Fault::None)
        .unwrap()
        .unwrap();
    let (active, archived, _) = l.counts();
    assert_eq!((active, archived), (0, 2));
    assert_eq!(l.state("B").as_deref(), Some("sealed"));
    l.restart(EpochCheck::FullRelational).unwrap();
}

#[test]
fn every_rotation_fault_keeps_keys_exact() {
    for fault in [
        Fault::AfterTempWrite,
        Fault::AfterRename,
        Fault::AfterCommit,
    ] {
        let mut l = lab(100);
        l.cycle("A", 2);
        assert!(matches!(l.admit("B", 2), BatchOutcome::Admitted(_)));
        l.finish("B", 2);
        assert!(l.c.rotate(&mut l.db, i64::MAX, fault).is_err());
        l.restart(EpochCheck::FullRelational).unwrap();
        let want = if fault == Fault::AfterCommit {
            "sealed"
        } else {
            "active"
        };
        assert_eq!(l.state("B").as_deref(), Some(want), "{fault:?}");
        l.c.rotate(&mut l.db, i64::MAX, Fault::None).ok();
        assert_eq!(l.state("B").as_deref(), Some("sealed"), "{fault:?}");
        assert!(matches!(l.admit("B", 2), BatchOutcome::Redelivery(_)));
        l.restart(EpochCheck::FullRelational).unwrap();
    }
}

#[test]
fn archive_rollback_missing_or_swap_fails_closed() {
    let mut l = lab(100);
    l.cycle("A", 2);
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    let saved = l.dir.with_file_name("old.archive");
    fs::copy(karch::archive_path(&l.dir), &saved).unwrap();
    l.restart(EpochCheck::HashOnly).unwrap();
    l.cycle("B", 2);
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    // Roll the archive back one rotation.
    let cur = l.dir.with_file_name("cur.archive");
    fs::copy(karch::archive_path(&l.dir), &cur).unwrap();
    for s in ["-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{s}", karch::archive_path(&l.dir).display()));
    }
    fs::copy(&saved, karch::archive_path(&l.dir)).unwrap();
    let Err(e) = l.restart(EpochCheck::HashOnly) else {
        panic!("rollback refused")
    };
    eprintln!("archive rollback: {e:?}");
    // The fixture still owns the connection with the archive attached after the refusal.
    std::mem::replace(&mut l.db, Connection::open_in_memory().unwrap())
        .close()
        .unwrap();
    // Missing archive.
    fs::remove_file(karch::archive_path(&l.dir)).unwrap();
    assert!(open(&l.dir).is_err(), "missing archive refused");
    // Restore the current archive: accepted again.
    fs::copy(&cur, karch::archive_path(&l.dir)).unwrap();
    l.restart(EpochCheck::FullRelational).unwrap();
    // Another store's archive (same shape): refused.
    let mut m = lab(100);
    m.cycle("A", 2);
    m.cycle("B", 2);
    close_store(std::mem::replace(
        &mut m.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    fs::copy(karch::archive_path(&m.dir), karch::archive_path(&l.dir)).unwrap();
    let Err(e) = l.restart(EpochCheck::HashOnly) else {
        panic!("foreign archive refused")
    };
    eprintln!("foreign archive: {e:?}");
}

#[test]
fn archived_key_tamper_is_caught_at_epoch_and_by_redelivery() {
    let mut l = lab(100);
    l.cycle("A", 2);
    l.cycle("B", 2);
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    {
        let k = Connection::open(karch::archive_path(&l.dir)).unwrap();
        k.execute_batch("DROP TRIGGER k_batch_key_fixed").unwrap();
        k.execute(
            "UPDATE k_batch_key SET period_id='forged' WHERE queue_id='A'",
            [],
        )
        .unwrap();
    }
    // HashOnly skips commitments by design (as without the archive); the hash epoch
    // still opens, and the redelivery path rechecks the segment's binding.
    l.restart(EpochCheck::HashOnly).unwrap();
    let o = l
        .batch("A", 2)
        .with(|b| l.c.admit_batch(&mut l.db, &l.target, b));
    assert!(!matches!(o, Ok(BatchOutcome::Redelivery(_))), "{o:?}");
    eprintln!("archived key tamper, redelivery: {o:?}");
    let Err(e) = l.restart(EpochCheck::FullRelational) else {
        panic!("tamper caught")
    };
    eprintln!("archived key tamper, full epoch: {e:?}");
}

#[test]
fn deleted_archived_key_is_caught_per_decision() {
    let mut l = lab(100);
    l.cycle("A", 2);
    l.cycle("B", 2);
    {
        let k = Connection::open(karch::archive_path(&l.dir)).unwrap();
        k.execute("DELETE FROM k_batch_key WHERE queue_id='A'", [])
            .unwrap();
    }
    // The live coordinator refuses at its next decision (meta count disagrees).
    let b = l.batch("C", 1);
    let r = b.with(|b| l.c.admit_batch(&mut l.db, &l.target, b));
    assert!(!matches!(r, Ok(BatchOutcome::Admitted(_))), "{r:?}");
    eprintln!("deleted archived key: {r:?}");
}

#[test]
fn backup_and_restore_carry_the_archive() {
    let mut l = lab(100);
    l.cycle("A", 2);
    l.cycle("B", 2);
    let dest = l.dir.with_file_name("bk");
    backup_store(&l.dir, &l.db, &dest, true, BackupFault::None).unwrap();
    assert!(karch::archive_path(&dest).exists());
    let rdest = l.dir.with_file_name("restored");
    restore_store(&dest, &rdest, RestoreFault::None).unwrap();
    let mut db = open(&rdest).unwrap();
    let n: i64 = db
        .query_row("SELECT count(*) FROM k_all WHERE state='sealed'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 2);
    let r = verify_history_full(&rdest, &db).unwrap();
    assert!(r.leftovers.is_empty());
    let _ = &mut db;
}

#[test]
fn non_archive_store_is_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("q");
    let mut opts = CreateOptions::from_env();
    opts.key_archive = false;
    create_with(&dir, "lab", 10, opts).unwrap();
    assert!(!karch::archive_path(&dir).exists());
    let db = open(&dir).unwrap();
    assert!(!karch::on(&db).unwrap());
    // A stray archive next to a non-archive store is refused.
    drop(db);
    fs::write(karch::archive_path(&dir), b"x").unwrap();
    assert!(open(&dir).is_err());
}

/// R8 (lazy file): no archive file before the first rotation, the file appears with
/// it, a connection opened before it never answers a lookup from the empty stand-in
/// (it fails until refreshed, then reads the archive), and a stale `.new` from a crash
/// during creation is harmless.
#[test]
fn archive_file_is_made_by_the_first_rotation() {
    let mut l = lab(100);
    assert!(
        !karch::archive_path(&l.dir).exists(),
        "no file without history"
    );
    // A crash while building the file leaves at most this.
    fs::write(l.dir.join(format!("{}.new", karch::ARCHIVE_FILE)), b"junk").unwrap();
    assert!(matches!(l.admit("A", 2), BatchOutcome::Admitted(_)));
    assert_eq!(l.state("A").as_deref(), Some("active"));
    assert!(!karch::archive_path(&l.dir).exists());
    let early = open(&l.dir).unwrap();
    let q = |db: &Connection| -> rusqlite::Result<Option<String>> {
        db.query_row("SELECT state FROM k_all WHERE queue_id='A'", [], |r| {
            r.get(0)
        })
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e),
        })
    };
    assert_eq!(q(&early).unwrap().as_deref(), Some("active"));
    l.finish("A", 2);
    l.c.rotate(&mut l.db, i64::MAX, Fault::None)
        .unwrap()
        .unwrap();
    assert!(
        karch::archive_path(&l.dir).exists(),
        "first rotation made the file"
    );
    assert!(!l.dir.join(format!("{}.new", karch::ARCHIVE_FILE)).exists());
    let (active, archived, hw) = l.counts_refreshed();
    assert_eq!((active, archived), (0, 1));
    assert!(hw > 0);
    // The early connection: refused, never "not found".
    let e = q(&early).expect_err("stale stand-in must fail");
    eprintln!("stale stand-in: {e}");
    karch::refresh(&early).unwrap();
    assert_eq!(q(&early).unwrap().as_deref(), Some("sealed"));
    // Exact duplicate detection across the first rotation.
    assert!(matches!(l.admit("A", 2), BatchOutcome::Redelivery(_)));
    drop(early);
    // With history the file is required again.
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    fs::rename(karch::archive_path(&l.dir), l.dir.join("aside")).unwrap();
    assert!(
        open(&l.dir).is_err(),
        "missing archive with history refused"
    );
    fs::rename(l.dir.join("aside"), karch::archive_path(&l.dir)).unwrap();
    l.restart(EpochCheck::FullRelational).unwrap();
}

/// R8 (lazy file): a store with no history keeps no archive files, at rest or open.
#[test]
fn store_without_history_has_no_archive_files() {
    let mut l = lab(100);
    assert!(matches!(l.admit("A", 3), BatchOutcome::Admitted(_)));
    let names = |d: &Path| -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("keys."))
            .collect();
        v.sort();
        v
    };
    assert!(names(&l.dir).is_empty(), "open: {:?}", names(&l.dir));
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    assert!(names(&l.dir).is_empty(), "at rest: {:?}", names(&l.dir));
    l.restart(EpochCheck::FullRelational).unwrap();
    assert_eq!(l.state("A").as_deref(), Some("active"));
}

/// R8 (lazy file): power loss right after the first archive commit (the file was just
/// made). The active half never committed (`hw` = 0, `n` = 0), the file holds only an
/// orphan, the next open attaches it, and the next rotation purges and re-archives.
#[test]
fn crash_after_first_archive_commit_is_recovered() {
    let mut l = lab(100);
    assert!(matches!(l.admit("A", 2), BatchOutcome::Admitted(_)));
    l.finish("A", 2);
    close_store(std::mem::replace(
        &mut l.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    assert!(!karch::archive_path(&l.dir).exists());
    crash_child(&l.dir, "rotate-after-archive-commit");
    assert!(karch::archive_path(&l.dir).exists());
    l.restart(EpochCheck::FullRelational).unwrap();
    let (active, archived, hw) = l.counts();
    assert_eq!((active, archived, hw), (1, 1, 0));
    assert_eq!(l.state("A").as_deref(), Some("active"), "orphan invisible");
    assert!(matches!(l.admit("A", 2), BatchOutcome::Redelivery(_)));
    l.c.rotate(&mut l.db, i64::MAX, Fault::None)
        .unwrap()
        .unwrap();
    let (active, archived, _) = l.counts();
    assert_eq!((active, archived), (0, 1));
    assert_eq!(l.state("A").as_deref(), Some("sealed"));
    l.restart(EpochCheck::FullRelational).unwrap();
}

/// R8 final-suite regression (found by the integrated suite after the lazy-file fix):
/// the connection that runs the first rotation, and any connection open before it,
/// must read the archive through the library's read paths without an explicit
/// refresh. Raw SQL on `k_all` from a stale connection still fails closed.
#[test]
fn first_rotation_swaps_stand_in_for_library_reads() {
    let mut l = lab(100);
    assert!(matches!(l.admit("A", 2), BatchOutcome::Admitted(_)));
    let early = open(&l.dir).unwrap();
    l.finish("A", 2);
    l.c.rotate(&mut l.db, i64::MAX, Fault::None)
        .unwrap()
        .unwrap();
    assert!(karch::archive_path(&l.dir).exists());
    // Rotating connection: no refresh call, no stand-in left.
    assert_eq!(l.state("A").as_deref(), Some("sealed"));
    let via_lib = |db: &Connection| -> String {
        db.query_row(
            &karch::kq(db, "SELECT state FROM d_batch_key WHERE queue_id='A'").unwrap(),
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(via_lib(&l.db), "sealed");
    // Early connection: the library read path swaps the stand-in itself.
    assert_eq!(via_lib(&early), "sealed");
    assert_eq!(
        expected_ledger(&early, &l.tid).unwrap(),
        expected_ledger(&l.db, &l.tid).unwrap()
    );
}

/// Crash-injection child entry (re-executed by `run_crash_child`; a no-op otherwise).
#[test]
fn format5_crash_child() {
    crash_child_entry();
}
