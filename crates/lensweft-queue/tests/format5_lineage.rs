//! Round 4 (R4-2): binding the main file and its -wal (F4D_LINEAGE=1, WAL stores).
//! Mixed lineages are refused at open; a main file with its own -wal (any crash) opens;
//! Round 5 closes the residual window R-L1 (and its sibling R-L1b) with the lineage
//! generation: crash tests at every durability boundary of the rotation (L4a-L4f).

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
    anchor: Anchor,
}

fn setup() {
    // Read once per process (OnceLock): every test in this binary sets the same value.
    std::env::set_var("F4D_LINEAGE", "1");
    // R7: these tests build stale -wal states by hand; the WAL bound (which empties the
    // -wal after an admission) is off for this binary. tests/r7_walbound.rs covers it.
    set_wal_bound_for_tests(None);
    assert!(
        lineage_on(),
        "F4D_LINEAGE must be set before the first store call"
    );
}

fn lab(n: usize) -> Lab {
    setup();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    let prev = std::env::var("F4D_JOURNAL").ok();
    std::env::set_var("F4D_JOURNAL", "wal");
    create(&dir, "lab", 50).unwrap();
    match prev {
        Some(v) => std::env::set_var("F4D_JOURNAL", v),
        None => std::env::remove_var("F4D_JOURNAL"),
    }
    let anchor = Anchor {
        path: root.join("anchor.json"),
    };
    let mut db = open(&dir).unwrap();
    provision_anchor(&db, &anchor).unwrap();
    let (c, _) =
        DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, Some(&anchor)).unwrap();
    let mut lab = Lab {
        tmp,
        dir,
        target,
        tid,
        db,
        c,
        anchor,
    };
    for i in 0..n {
        lab.seal(&format!("Q{i:02}"));
    }
    lab
}

impl Lab {
    fn admit(&mut self, q: &str, n: usize) {
        let b = OwnedBatch::new(q, &self.tid, q, rows(&format!("{q}-"), n, "1.00"));
        let out = b
            .with(|b| self.c.admit_batch(&mut self.db, &self.target, b))
            .unwrap();
        assert!(matches!(out, BatchOutcome::Admitted(_)));
    }
    fn seal(&mut self, q: &str) {
        self.admit(q, 1);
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
        self.c
            .rotate(&mut self.db, 1000, Fault::None)
            .unwrap()
            .unwrap();
    }
    /// Process death: the connection goes away with no checkpoint (NO_CKPT_ON_CLOSE).
    fn crash(&mut self) {
        drop(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ));
    }
    fn restart(&mut self) -> Result<EpochReport, DError> {
        self.crash();
        self.db = open(&self.dir)?;
        let (c, r) = DCoordinator::start_epoch(
            &self.dir,
            &mut self.db,
            EpochCheck::Bound,
            Some(&self.anchor),
        )?;
        self.c = c;
        Ok(r)
    }
    fn main(&self) -> PathBuf {
        active_path(&self.dir)
    }
    fn wal(&self) -> PathBuf {
        PathBuf::from(format!("{}-wal", self.main().display()))
    }
    fn shm(&self) -> PathBuf {
        PathBuf::from(format!("{}-shm", self.main().display()))
    }
    fn wal_len(&self) -> u64 {
        fs::metadata(self.wal()).map(|m| m.len()).unwrap_or(0)
    }
    fn keep(&self, from: &Path, name: &str) -> PathBuf {
        let to = self.tmp.path().join(name);
        fs::copy(from, &to).unwrap();
        to
    }
    /// Files back in place with the store closed: `main` and, optionally, a -wal.
    fn put(&mut self, main: &Path, wal: Option<&Path>) {
        self.crash();
        let _ = fs::remove_file(self.wal());
        let _ = fs::remove_file(self.shm());
        fs::copy(main, self.main()).unwrap();
        if let Some(w) = wal {
            fs::copy(w, self.wal()).unwrap();
        }
    }
    fn nonce(&self) -> Vec<u8> {
        self.db
            .query_row("SELECT nonce FROM d_lineage WHERE id=1", [], |r| r.get(0))
            .unwrap()
    }
    fn gen(&self) -> (i64, i64, i64) {
        self.db
            .query_row(
                "SELECT (SELECT g FROM d_gen WHERE id=1), lineage_gen, lineage_rotating FROM d_state WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    }
    /// Keep the anchor as it is now; `back` puts it back (a control run moves it on).
    fn anchor_saved(&self, name: &str) -> PathBuf {
        self.keep(&self.anchor.path, name)
    }
    fn anchor_back(&self, saved: &Path) {
        fs::copy(saved, &self.anchor.path).unwrap();
    }
    fn lineage(&self) -> Option<Vec<u8>> {
        self.db
            .query_row("SELECT lineage FROM d_state WHERE id=1", [], |r| r.get(0))
            .unwrap()
    }
}

fn lineage_refused(r: Result<EpochReport, DError>) -> String {
    match r {
        Err(e @ DError::RollbackSuspected(_)) if e.to_string().contains("lineage") => e.to_string(),
        other => panic!("expected a lineage refusal, got {other:?}"),
    }
}

#[test]
fn a_crash_leaves_a_main_file_and_its_own_wal_which_opens() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    assert!(l.wal_len() > 0);
    assert_eq!(l.lineage(), Some(l.nonce()));
    l.restart().unwrap();
    l.seal("A00");
    let r = l.restart().unwrap();
    assert_eq!(r.segments, 4);
    eprintln!("L1 crash mid-era (main + own wal): opens, 4 segments");
}

#[test]
fn close_store_rotates_and_leaves_only_the_main_file_at_rest() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(2);
    let n0 = l.nonce();
    let db = std::mem::replace(&mut l.db, Connection::open_in_memory().unwrap());
    let rep = close_store(db).unwrap();
    assert!(rep.rotated && !rep.busy && !rep.exposed, "{rep:?}");
    assert!(!l.wal().exists() && !l.shm().exists());
    l.restart().unwrap();
    assert_ne!(l.nonce(), n0);
    eprintln!("L2 close_store: rotated, -wal and -shm removed, reopens");
}

#[test]
fn mixed_lineages_are_refused_and_own_lineage_falls_to_the_anchor() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    l.restart().unwrap();
    // Era 0: main file m0 and the -wal that grew on it (w0), with no checkpoint.
    l.crash();
    let m0 = l.keep(&l.main(), "m0.main");
    l.db = open(&l.dir).unwrap();
    l.restart().unwrap();
    l.seal("N1");
    l.crash();
    let w0 = l.keep(&l.wal(), "w0.wal");
    // Rotation, then era 1: main file m1 and its -wal w1.
    l.db = open(&l.dir).unwrap();
    let rep = rotate_lineage(&mut l.db).unwrap();
    assert!(rep.rotated && !rep.exposed, "{rep:?}");
    l.restart().unwrap();
    l.seal("N2");
    l.crash();
    let m1 = l.keep(&l.main(), "m1.main");
    let w1 = l.keep(&l.wal(), "w1.wal");

    // (b) old main + later-lineage wal: refused (opened in Round 3).
    l.put(&m0, Some(&w1));
    let b = lineage_refused(l.restart());
    // (d) newer main + older-lineage wal: refused.
    l.put(&m1, Some(&w0));
    let d = lineage_refused(l.restart());
    // (a) old main + its own wal: one lineage, an older state: the anchor refuses.
    l.put(&m0, Some(&w0));
    let a = l.restart();
    assert!(
        matches!(&a, Err(DError::RollbackSuspected(m)) if !m.contains("lineage")),
        "{a:?}"
    );
    // (c) old main alone: the anchor refuses.
    l.put(&m0, None);
    let c = l.restart();
    assert!(matches!(&c, Err(DError::RollbackSuspected(_))), "{c:?}");
    // (e) the current main with its own wal: opens.
    l.put(&m1, Some(&w1));
    let e = l.restart().unwrap();
    assert_eq!(e.segments, 5);
    eprintln!("L3 (b) old main + later wal: {b}\n   (d) newer main + older wal: {d}\n   (a) own wal, older state: {a:?}\n   (c) old main alone: {c:?}\n   (e) current main + own wal: opens, 5 segments");
}

/// Round 4 step-2 crash, replayed with the raw Round 4 statements: since Round 5 the
/// state they leave fails the generation check only if it is paired with another main
/// file; the main file with its own -wal still opens.
#[test]
fn l4a_crash_after_step_a_recovers_and_the_open_finishes_the_rotation() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    l.restart().unwrap();
    let n0 = l.nonce();
    let (g0, m0, _) = l.gen();
    assert_eq!(g0, m0);
    let rep = rotate_lineage_with(&mut l.db, LineageFault::AfterA).unwrap();
    assert_eq!(rep.gen, g0 + 1);
    assert_eq!(l.gen(), (g0 + 1, g0 + 1, 1));
    l.crash();
    // Main file with its own -wal (A only in the -wal): opens, rotation finished at open.
    l.restart().unwrap();
    let (g, m, rot) = l.gen();
    assert_eq!((g, m, rot), (g0 + 2, g0 + 2, 0));
    assert_ne!(l.nonce(), n0);
    l.seal("A1");
    assert_eq!(l.restart().unwrap().segments, 4);
    eprintln!("L4a crash after step A: recovers, open finishes the rotation (g {g0} -> {g})");
}

#[test]
fn l4b_crash_after_step_b_recovers_and_a_stale_wal_prefix_is_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    l.restart().unwrap();
    l.admit("P1", 1);
    l.crash();
    // A strict prefix of this generation's -wal (an acknowledged claim follows it).
    let w_pre = l.keep(&l.wal(), "w_pre.wal");
    l.db = open(&l.dir).unwrap();
    let claim = l.c.claim_next(&mut l.db, "P1", "w", 600_000).unwrap();
    assert!(claim.is_some());
    let rep = rotate_lineage_with(&mut l.db, LineageFault::AfterB).unwrap();
    assert!(!rep.busy && !rep.rotated, "{rep:?}");
    l.crash();
    assert_eq!(l.wal_len(), 0);
    let m_b = l.keep(&l.main(), "m_b.main");
    let a = l.anchor_saved("anchor.b");
    // R-L1b: checkpointed main + stale prefix of the -wal it was checkpointed from.
    l.put(&m_b, Some(&w_pre));
    let x = lineage_refused(l.restart());
    // Control: the checkpointed main alone opens, the claim is still there.
    l.anchor_back(&a);
    l.put(&m_b, None);
    l.restart().unwrap();
    assert_eq!(l.gen().2, 0, "open must clear the rotation flag");
    assert!(l
        .c
        .claim_next(&mut l.db, "P1", "w2", 600_000)
        .unwrap()
        .is_none());
    eprintln!("L4b crash after step B: main alone opens (claim kept); R-L1b pair refused: {x}");
}

#[test]
fn l4c_crash_after_step_c_recovers_and_an_older_main_is_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    l.restart().unwrap();
    l.crash();
    let m_old = l.keep(&l.main(), "m_old.main");
    l.db = open(&l.dir).unwrap();
    l.restart().unwrap();
    l.seal("C1");
    let rep = rotate_lineage_with(&mut l.db, LineageFault::AfterC).unwrap();
    assert!(rep.rotated && !rep.busy, "{rep:?}");
    l.crash();
    let w_c = l.keep(&l.wal(), "w_c.wal");
    assert!(l.wal_len() > 0);
    // Recovery: main after B with its own -wal (C) opens and the era goes on.
    l.restart().unwrap();
    l.seal("R1");
    l.crash();
    let w = l.keep(&l.wal(), "w.wal");
    let m_now = l.keep(&l.main(), "m_now.main");
    let a = l.anchor_saved("anchor.c");
    assert_eq!(l.restart().unwrap().segments, 5);
    // R-L1 (Round 4 residual): older main + the -wal that carries step C.
    l.put(&m_old, Some(&w_c));
    let x = lineage_refused(l.restart());
    l.put(&m_old, Some(&w));
    let y = lineage_refused(l.restart());
    // Control: the current main with its own -wal still opens.
    l.anchor_back(&a);
    l.put(&m_now, Some(&w));
    assert_eq!(l.restart().unwrap().segments, 5);
    eprintln!("L4c crash after step C: recovers; R-L1 older main + C wal refused: {x}\n    older main + later wal: {y}");
}

#[test]
fn l4d_a_busy_final_checkpoint_is_exposed_but_an_older_main_is_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    l.restart().unwrap();
    l.crash();
    let m_old = l.keep(&l.main(), "m_old.main");
    l.db = open(&l.dir).unwrap();
    l.restart().unwrap();
    l.seal("D1");
    let rep = rotate_lineage_with(&mut l.db, LineageFault::ReaderAtD).unwrap();
    assert!(rep.rotated && rep.exposed && !rep.busy, "{rep:?}");
    assert_eq!(l.gen().2, 0);
    l.seal("D2");
    l.crash();
    let w = l.keep(&l.wal(), "w.wal");
    let m_now = l.keep(&l.main(), "m_now.main");
    let a = l.anchor_saved("anchor.d");
    l.put(&m_old, Some(&w));
    let x = lineage_refused(l.restart());
    l.anchor_back(&a);
    l.put(&m_now, Some(&w));
    assert_eq!(l.restart().unwrap().segments, 5);
    eprintln!("L4d busy step D (exposed): own pair opens; older main + that wal refused: {x}");
}

#[test]
fn l4e_a_busy_step_b_aborts_cleanly_and_writers_go_on() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(2);
    l.restart().unwrap();
    let n0 = l.nonce();
    let (g0, _, _) = l.gen();
    let rep = rotate_lineage_with(&mut l.db, LineageFault::ReaderAtB).unwrap();
    assert!(rep.busy && !rep.rotated, "{rep:?}");
    assert_eq!(l.nonce(), n0);
    assert_eq!(l.gen(), (g0 + 1, g0 + 1, 0));
    l.seal("E1");
    l.crash();
    assert_eq!(l.restart().unwrap().segments, 3);
    let rep = rotate_lineage(&mut l.db).unwrap();
    assert!(rep.rotated && !rep.exposed, "{rep:?}");
    assert_eq!(l.gen(), (g0 + 2, g0 + 2, 0));
    l.restart().unwrap();
    eprintln!("L4e busy step B: aborted (flag cleared, generation {g0} -> {}), writers go on, next rotation completes", g0 + 1);
}

#[test]
fn l4f_writers_wait_while_a_rotation_is_between_steps_a_and_c() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(2);
    l.restart().unwrap();
    rotate_lineage_with(&mut l.db, LineageFault::AfterA).unwrap();
    let t = std::time::Instant::now();
    let b = OwnedBatch::new("F1", &l.tid, "F1", rows("F1-", 1, "1.00"));
    let out = b.with(|b| l.c.admit_batch(&mut l.db, &l.target, b));
    let waited = t.elapsed();
    assert!(
        format!("{out:?}").contains("lineage rotation in progress"),
        "{out:?}"
    );
    assert!(
        waited >= std::time::Duration::from_millis(1900),
        "{waited:?}"
    );
    // The next open finishes the rotation; the write then goes through.
    l.restart().unwrap();
    l.admit("F1", 1);
    eprintln!("L4f writer during steps A..C: waited {waited:?}, then refused as busy; after the open it admits");
}

/// The Round 4 R-L1 reproduction with the raw Round 4 step-2 statements (no generation
/// step): the older main file + that -wal is now refused (it was opened in Round 4).
#[test]
fn l4g_round4_rl1_reproduction_is_now_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    l.restart().unwrap();
    let ck: (i64, i64, i64) =
        l.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(ck.0, 0);
    l.crash();
    let m_old = l.keep(&l.main(), "m_old.main");
    l.db = open(&l.dir).unwrap();
    // A rotation from Round 4 would not have moved the generation; Round 5 step A does.
    rotate_lineage_with(&mut l.db, LineageFault::AfterC).unwrap();
    l.crash();
    l.restart().unwrap();
    l.seal("R1");
    l.crash();
    let w = l.keep(&l.wal(), "w.wal");
    assert_eq!(l.restart().unwrap().segments, 4);
    l.seal("R2");
    l.crash();
    l.put(&m_old, Some(&w));
    let x = lineage_refused(l.restart());
    eprintln!("L4g Round 4 R-L1 pair (older main + wal after a step-C crash): refused: {x}");
}

#[test]
fn an_uncontrolled_close_is_followed_by_a_rotation_at_open() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(2);
    l.restart().unwrap();
    let n0 = l.nonce();
    l.crash();
    // Another program opens the store with SQLite defaults: its close checkpoints and
    // removes the -wal, so the main file now carries `d_state.lineage`.
    {
        let raw = Connection::open(l.main()).unwrap();
        let _: i64 = raw
            .query_row("SELECT count(*) FROM d_segment", [], |r| r.get(0))
            .unwrap();
    }
    assert!(!l.wal().exists());
    l.db = open(&l.dir).unwrap();
    assert_ne!(l.nonce(), n0, "open must start a new lineage");
    assert_eq!(l.lineage(), None);
    assert_eq!(l.wal_len(), 0);
    l.restart().unwrap();
    eprintln!("L5 uncontrolled close: rotated at the next open");
}

#[test]
fn maintenance_rotates_the_lineage() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(2);
    l.admit("M00", 1);
    let n0 = l.nonce();
    assert!(l.wal_len() > 0);
    l.c.maintain(&mut l.db, 1000).unwrap();
    assert_ne!(l.nonce(), n0);
    assert_eq!(l.wal_len(), 0);
    assert_eq!(checkpoint_policy(), CheckpointPolicy::MaintenanceTruncate);
    eprintln!("L6 maintain: lineage rotated, -wal truncated");
}
