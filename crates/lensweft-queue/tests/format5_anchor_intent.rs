//! Round 4 (R4-A3): write-ahead anchor intent. Every append and every epoch start writes
//! {confirmed: before, pending: after} to the anchor before its commit and confirms after
//! it; an operation is acknowledged only once confirmed. These tests replay the Round 3
//! crash windows (tests/anchor.rs, W1 to W4) under the intent protocol and add the
//! multi-writer and spool cases. Rollback-journal stores (the WAL lineage cases are in
//! tests/lineage.rs).

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

struct Lab {
    tmp: tempfile::TempDir,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
    integrity: Integrity,
}

fn lab(n: usize) -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    fs::create_dir_all(root.join("anchor")).unwrap();
    // Rollback-journal store whatever the caller's profile (snapshots copy the main file).
    let prev = std::env::var("F4D_JOURNAL").ok();
    std::env::set_var("F4D_JOURNAL", "delete");
    create(&dir, "lab", 50).unwrap();
    match prev {
        Some(v) => std::env::set_var("F4D_JOURNAL", v),
        None => std::env::remove_var("F4D_JOURNAL"),
    }
    let mut db = open(&dir).unwrap();
    let anchor = Anchor {
        path: root.join("anchor").join("anchor.json"),
    };
    provision_anchor(&db, &anchor).unwrap();
    let integrity = Integrity {
        anchor: Some(anchor),
        anchor_every_append: true,
        attestor: None,
        anchor_missing: AnchorMissing::Refuse,
        anchor_intent: true,
    };
    let (c, _) =
        DCoordinator::start_epoch_with(&dir, &mut db, EpochCheck::Bound, integrity.clone())
            .unwrap();
    let mut lab = Lab {
        tmp,
        dir,
        target,
        tid,
        db,
        c,
        integrity,
    };
    for i in 0..n {
        lab.seal(&format!("Q{i:02}"), Fault::None).unwrap();
    }
    lab
}

impl Lab {
    fn anchor(&self) -> &Anchor {
        self.integrity.anchor.as_ref().unwrap()
    }
    fn admit(&mut self, q: &str, n: usize) -> BatchOutcome {
        let b = OwnedBatch::new(q, &self.tid, q, rows(&format!("{q}-"), n, "1.00"));
        b.with(|b| self.c.admit_batch(&mut self.db, &self.target, b))
            .unwrap()
    }
    /// Admit, claim, save, verify, then seal with `fault` on the rotation.
    fn seal(&mut self, q: &str, fault: Fault) -> Result<(), DError> {
        self.finish(q);
        self.c.rotate(&mut self.db, 1000, fault).map(|r| {
            assert!(r.is_some());
        })
    }
    fn finish(&mut self, q: &str) {
        assert!(matches!(self.admit(q, 1), BatchOutcome::Admitted(_)));
        let claim = self
            .c
            .claim_next(&mut self.db, q, "w", 600_000)
            .unwrap()
            .unwrap();
        self.c
            .prepare_employee_save(&mut self.db, &claim.lease, &self.target)
            .unwrap()
            .dispatch(&self.c, &mut self.db, &self.target)
            .unwrap();
        assert!(matches!(
            self.c
                .verify_employee_save(&mut self.db, &claim.lease, &self.target)
                .unwrap(),
            SaveOutcome::Verified { .. }
        ));
    }
    fn close(&mut self) {
        drop(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ));
    }
    fn restart(&mut self) -> Result<EpochReport, DError> {
        self.close();
        self.db = open(&self.dir)?;
        let (c, r) = DCoordinator::start_epoch_with(
            &self.dir,
            &mut self.db,
            EpochCheck::Bound,
            self.integrity.clone(),
        )?;
        self.c = c;
        Ok(r)
    }
    fn snapshot(&mut self, name: &str) -> PathBuf {
        self.close();
        let to = self.tmp.path().join(name);
        copy_dir(&self.dir, &to);
        self.db = open(&self.dir).unwrap();
        to
    }
    fn roll_back_to(&mut self, snap: &Path) {
        self.close();
        fs::remove_dir_all(&self.dir).unwrap();
        copy_dir(snap, &self.dir);
        self.db = open(&self.dir).unwrap();
    }
    fn record(&self) -> serde_json::Value {
        serde_json::from_slice(&fs::read(&self.anchor().path).unwrap()).unwrap()
    }
    fn segments(&self) -> i64 {
        self.db
            .query_row("SELECT count(*) FROM d_segment", [], |r| r.get(0))
            .unwrap()
    }
    fn flag(&self) -> i64 {
        self.db
            .query_row("SELECT anchor_pending FROM d_state WHERE id=1", [], |r| {
                r.get(0)
            })
            .unwrap()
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

fn rollback(r: Result<EpochReport, DError>) -> String {
    match r {
        Err(e @ DError::RollbackSuspected(_)) => e.to_string(),
        other => panic!("expected RollbackSuspected, got {other:?}"),
    }
}

#[test]
fn an_acknowledged_append_is_confirmed_and_leaves_no_intent() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(2);
    let rec = l.record();
    assert_eq!(rec["segments"].as_i64(), Some(2));
    assert!(rec.get("pending").is_none(), "{rec}");
    assert_eq!(l.flag(), 0);
    let r = l.restart().unwrap();
    assert!(r.anchor_unconfirmed.is_none() && !r.anchor_confirmed_at_start);
    eprintln!("I0 acknowledged appends and starts: confirmed, no intent left");
}

#[test]
fn crash_windows_of_the_intent_protocol() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    // I1 (was W2): append committed, crash before the confirmation. The anchor holds the
    // intent for exactly this state: accepted, confirmed at start, reported.
    let mut l = lab(2);
    let e = l.seal("A00", Fault::AfterCommit).unwrap_err();
    assert!(matches!(e, DError::Io(_)), "{e:?}");
    assert_eq!(l.record()["pending"]["segments"].as_i64(), Some(3));
    assert_eq!(l.flag(), 1);
    let r = l.restart().unwrap();
    assert!(r.anchor_confirmed_at_start, "{r:?}");
    assert_eq!(l.segments(), 3);
    assert!(l.record().get("pending").is_none());
    assert_eq!(l.record()["segments"].as_i64(), Some(3));
    eprintln!("I1 commit, no confirmation: accepted, confirmed at start");

    // I2 (was W3, residual R-A3): the same append rolled back inside its window. The
    // append was never acknowledged (the rotate returned an error), so the start accepts
    // the older state and reports the unconfirmed intent instead of hiding it.
    let mut l = lab(2);
    let snap = l.snapshot("snap");
    let e = l.seal("A00", Fault::AfterCommit).unwrap_err();
    assert!(matches!(e, DError::Io(_)));
    l.roll_back_to(&snap);
    let r = l.restart().unwrap();
    let note = r.anchor_unconfirmed.clone().expect("reported");
    assert_eq!(l.segments(), 2);
    assert!(l.record().get("pending").is_none());
    eprintln!("I2 rollback of an unacknowledged append: accepted, reported: {note}");

    // I3 (was W3 under Round 3): the append acknowledged, then rolled back: refused. In
    // Round 3 this was accepted (one-append window); with the intent it is never.
    let mut l = lab(2);
    let snap = l.snapshot("snap");
    l.seal("A00", Fault::None).unwrap();
    l.roll_back_to(&snap);
    let e = rollback(l.restart());
    eprintln!("I3 rollback of an acknowledged append: {e}");

    // I4: an older anchor record put back (anchor rollback, outside the protocol): the
    // store is ahead of the confirmed state with no intent for it: refused. Round 3
    // accepted a lag of one append (W2).
    let mut l = lab(2);
    let before = fs::read(&l.anchor().path).unwrap();
    l.seal("A00", Fault::None).unwrap();
    fs::write(&l.anchor().path, &before).unwrap();
    let e = rollback(l.restart());
    eprintln!("I4 store ahead of the anchor, no intent: {e}");

    // I5: an intent whose pending state is not the store's (two appends ahead): refused.
    let mut l = lab(2);
    let before = fs::read(&l.anchor().path).unwrap();
    l.seal("A00", Fault::None).unwrap();
    l.seal("A01", Fault::None).unwrap();
    fs::write(&l.anchor().path, &before).unwrap();
    let e = rollback(l.restart());
    eprintln!("I5 two appends ahead of the anchor: {e}");

    // I6: torn temporary anchor file from a crash during an intent write: accepted.
    let mut l = lab(2);
    fs::write(l.anchor().path.with_extension("tmp"), b"{\"logical_q").unwrap();
    l.restart().unwrap();
    eprintln!("I6 torn temporary anchor file: accepted");

    // I7: anchor deleted under the Refuse policy: refused (kept from Round 3).
    let mut l = lab(2);
    fs::remove_file(&l.anchor().path).unwrap();
    let e = rollback(l.restart());
    eprintln!("I7 anchor missing: {e}");
}

#[test]
fn another_writer_settles_the_open_intent_before_acknowledging_anything() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    // The append commits and its confirmation is lost; the next writer (a claim) confirms
    // it under the write lock before it commits, so nothing is acknowledged on top of an
    // unconfirmed append.
    let mut l = lab(2);
    let snap = l.snapshot("snap");
    l.seal("A00", Fault::AfterCommit).unwrap_err();
    assert_eq!(l.flag(), 1);
    assert!(matches!(l.admit("B00", 1), BatchOutcome::Admitted(_)));
    assert_eq!(l.flag(), 0);
    let rec = l.record();
    assert!(rec.get("pending").is_none(), "{rec}");
    assert_eq!(rec["segments"].as_i64(), Some(3));
    // From here a rollback of the append is a rollback of acknowledged work: refused.
    l.roll_back_to(&snap);
    let e = rollback(l.restart());
    eprintln!("S1 writer settled the intent; later rollback: {e}");

    // A claim settles too (every DCoordinator write transaction does).
    let mut l2 = lab(2);
    assert!(matches!(l2.admit("C00", 1), BatchOutcome::Admitted(_)));
    l2.seal("A00", Fault::AfterCommit).unwrap_err();
    assert_eq!(l2.flag(), 1);
    let claim = l2.c.claim_next(&mut l2.db, "C00", "w", 600_000).unwrap();
    assert!(claim.is_some());
    assert_eq!(l2.flag(), 0);
    assert!(l2.record().get("pending").is_none());
    eprintln!("S2 a claim settled the intent");
}

#[test]
fn spooled_admission_is_an_anchored_append_under_the_intent() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(1);
    let snap = l.snapshot("snap");
    // active_cap is 50: 51 rows go to the spool, which appends a manifest segment.
    assert!(matches!(l.admit("S00", 51), BatchOutcome::Admitted(_)));
    let rec = l.record();
    assert_eq!(rec["segments"].as_i64(), Some(2), "{rec}");
    assert!(rec.get("pending").is_none());
    l.roll_back_to(&snap);
    let e = rollback(l.restart());
    eprintln!("P1 rollback of an acknowledged spooled admission: {e}");
}

#[test]
fn an_epoch_start_is_confirmed_through_the_intent() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(1);
    let snap = l.snapshot("snap");
    l.restart().unwrap();
    let rec = l.record();
    assert!(rec.get("pending").is_none());
    // Roll back to before that start: the anchor's confirmed counter is ahead: refused.
    l.roll_back_to(&snap);
    let e = rollback(l.restart());
    eprintln!("E1 rollback of an acknowledged start: {e}");
}

#[test]
fn dispatch_settles_an_open_intent_before_spending_the_permit() {
    let _env = env_lock();
    for missing in [true, false] {
        let mut l = lab(0);
        l.finish("A00");
        assert!(matches!(l.admit("B00", 1), BatchOutcome::Admitted(_)));
        let claim =
            l.c.claim_next(&mut l.db, "B00", "w", 600_000)
                .unwrap()
                .unwrap();
        let permit =
            l.c.prepare_employee_save(&mut l.db, &claim.lease, &l.target)
                .unwrap();

        // Another batch rotates while this worker holds the permit.
        l.c.rotate(&mut l.db, 1000, Fault::AfterCommit).unwrap_err();
        assert_eq!(l.flag(), 1);
        let (_, pending) = l.anchor().read_record().unwrap().unwrap();
        let pending = pending.unwrap();
        if missing {
            fs::remove_file(&l.anchor().path).unwrap();
        }
        let result = permit.dispatch(&l.c, &mut l.db, &l.target);
        if missing {
            let records: i64 = Connection::open(&l.target)
                .unwrap()
                .query_row("SELECT count(*) FROM records", [], |r| r.get(0))
                .unwrap();
            assert_eq!(records, 1, "only A00 should have reached the target");
            let spent: bool =
                l.db.query_row(
                    "SELECT permit_spent_at IS NOT NULL FROM employee_save_v1 WHERE item_id=?1",
                    [claim.lease.item_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(!spent);
            assert!(matches!(result, Err(ClaimError::Storage(_))));
            assert_eq!(l.flag(), 1);
        } else {
            result.unwrap();
            assert_eq!(l.flag(), 0);
            assert_eq!(l.anchor().read_record().unwrap(), Some((pending, None)));
            assert!(matches!(
                l.c.verify_employee_save(&mut l.db, &claim.lease, &l.target)
                    .unwrap(),
                SaveOutcome::Verified { .. }
            ));
        }
    }
}
