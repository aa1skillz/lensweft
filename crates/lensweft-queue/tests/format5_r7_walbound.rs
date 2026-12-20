//! Round 7 (R7-B): the size bound on the live -wal (F4D_WAL_BOUND_PCT), forced on for
//! this binary whatever the profile. The bound runs the existing fenced lineage rotation
//! after an admission commits; these tests check that admissions survive a crash, that a
//! stale -wal prefix from before a bounded rotation is refused, and that a reader does not stall admission.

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
    // R7-B: the bound is on for this binary.
    set_wal_bound_for_tests(Some(5));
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
    /// Keep the anchor as it is now; `back` puts it back (a control run moves it on).
    fn anchor_saved(&self, name: &str) -> PathBuf {
        self.keep(&self.anchor.path, name)
    }
    fn anchor_back(&self, saved: &Path) {
        fs::copy(saved, &self.anchor.path).unwrap();
    }
}

fn d_batches(l: &Lab, q: &str) -> i64 {
    l.db.query_row(
        "SELECT count(*) FROM d_batch_key WHERE queue_id=?1",
        [q],
        |r| r.get(0),
    )
    .unwrap()
}

fn main_len(l: &Lab) -> u64 {
    fs::metadata(l.main()).map(|m| m.len()).unwrap()
}

#[test]
fn bound_keeps_the_live_wal_small_and_admissions_survive_a_crash() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    l.restart().unwrap();
    let runs0 = WAL_BOUND_RUNS.load(std::sync::atomic::Ordering::Relaxed);
    for i in 0..6 {
        l.admit(&format!("P{i}"), 3);
        let (w, m) = (l.wal_len(), main_len(&l));
        assert!(w * 100 <= m * 5, "after admit {i}: wal {w} main {m}");
    }
    assert!(WAL_BOUND_RUNS.load(std::sync::atomic::Ordering::Relaxed) > runs0);
    l.restart().unwrap();
    for i in 0..6 {
        assert_eq!(d_batches(&l, &format!("P{i}")), 1, "admission P{i} kept");
    }
}

#[test]
fn a_stale_wal_prefix_from_before_a_bounded_rotation_is_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    l.restart().unwrap();
    l.admit("P1", 2);
    assert_eq!(l.wal_len(), 0, "the bound emptied the -wal");
    l.crash();
    l.db = open(&l.dir).unwrap();
    // An acknowledged claim: claims do not run the bound, so the -wal holds it.
    assert!(l
        .c
        .claim_next(&mut l.db, "P1", "w", 600_000)
        .unwrap()
        .is_some());
    l.crash();
    let w_pre = l.keep(&l.wal(), "w_pre.wal");
    assert!(fs::metadata(&w_pre).unwrap().len() > 0);
    l.db = open(&l.dir).unwrap();
    // An admission after it: the bound rotates (new generation) and empties the -wal.
    l.admit("P2", 2);
    assert_eq!(l.wal_len(), 0);
    l.crash();
    let m = l.keep(&l.main(), "m.main");
    let a = l.anchor_saved("anchor.m");
    // The main file with the stale -wal of the previous generation.
    l.put(&m, Some(&w_pre));
    match l.restart() {
        Err(DError::RollbackSuspected(_)) => {}
        other => panic!("stale prefix must be refused, got {other:?}"),
    }
    // Control: the main file alone opens with the claim and both admissions.
    l.anchor_back(&a);
    l.put(&m, None);
    l.restart().unwrap();
    assert_eq!(d_batches(&l, "P1"), 1);
    assert_eq!(d_batches(&l, "P2"), 1);
    assert!(l
        .c
        .claim_next(&mut l.db, "P1", "w2", 600_000)
        .unwrap()
        .is_none());
}

#[test]
fn a_reader_does_not_stall_admission_under_the_bound() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(2);
    l.restart().unwrap();
    l.admit("P0", 2);
    let reader = Connection::open(l.main()).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM d_batch_key", [], |r| r.get(0))
        .unwrap();
    let mut worst = std::time::Duration::ZERO;
    for i in 1..4 {
        let t = std::time::Instant::now();
        l.admit(&format!("P{i}"), 2);
        worst = worst.max(t.elapsed());
    }
    let pinned = l.wal_len();
    assert!(pinned > 0, "the reader pins the -wal");
    assert!(
        worst < std::time::Duration::from_millis(1000),
        "admission waited for the reader: {worst:?}"
    );
    reader.execute_batch("COMMIT").unwrap();
    drop(reader);
    l.admit("P4", 2);
    assert!(l.wal_len() < pinned, "the next admission rotates");
    l.restart().unwrap();
    for i in 0..5 {
        assert_eq!(d_batches(&l, &format!("P{i}")), 1);
    }
    eprintln!("R7-B reader: worst admit {worst:?}, pinned -wal {pinned} B");
}
