//! Round 8 workstream C: long readers and the live -wal. Bound forced to 5% in this
//! binary (as `r7_walbound.rs`). Checks: growth under a long reader and recovery after
//! it closes with no further admission (idle maintenance call); the bounded wait
//! (F4D_WAL_RETRY_MS) catches a reader that ends within it and a no-wait rotation stays
//! busy and fast under a long one; the hard cap (F4D_WAL_HARD_PCT) defers new admissions
//! before anything is written, keeps every acknowledged admission, and the deferred batch
//! is admitted once the reader closes (then answered idempotently).
#![allow(dead_code)]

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

fn out(line: &str) {
    if let Ok(p) = std::env::var("F4D_R8_WR_OUT") {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .unwrap();
        writeln!(f, "{line}").unwrap();
    }
}

fn reader(l: &Lab) -> Connection {
    let r = Connection::open(l.main()).unwrap();
    r.execute_batch("BEGIN").unwrap();
    let _: i64 = r
        .query_row("SELECT count(*) FROM d_state", [], |x| x.get(0))
        .unwrap();
    r
}

fn try_admit(l: &mut Lab, q: &str, n: usize) -> Result<BatchOutcome, AdmissionError> {
    let b = OwnedBatch::new(q, &l.tid, q, rows(&format!("{q}-"), n, "1.00"));
    b.with(|b| l.c.admit_batch(&mut l.db, &l.target, b))
}

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn long_reader_growth_then_release_recovers_without_an_admission() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    set_wal_hard_for_tests(None);
    set_wal_retry_for_tests(Some(0));
    let mut l = lab(2);
    let r = reader(&l);
    let mut worst = std::time::Duration::ZERO;
    for i in 0..30 {
        let t = std::time::Instant::now();
        l.admit(&format!("P{i:02}"), 20);
        worst = worst.max(t.elapsed());
        out(&format!(
            "growth,cycle={i},wal={},main={}",
            l.wal_len(),
            main_len(&l)
        ));
    }
    let pinned = l.wal_len();
    assert!(
        pinned * 100 > main_len(&l) * 5,
        "the reader pins the -wal past the bound ({pinned} B)"
    );
    r.execute_batch("COMMIT").unwrap();
    drop(r);
    // Idle recovery: no admission follows; the maintenance call runs the same bound.
    let rep = enforce_wal_bound(&mut l.db).unwrap().expect("bound ran");
    let after = l.wal_len();
    out(&format!(
        "growth,pinned={pinned},after_release_idle={after},main={},busy={},worst_admit_us={}",
        main_len(&l),
        rep.busy,
        worst.as_micros()
    ));
    assert!(!rep.busy);
    assert!(after * 100 <= main_len(&l) * 5, "{after} B after release");
    l.restart().unwrap();
    for i in 0..30 {
        assert_eq!(d_batches(&l, &format!("P{i:02}")), 1);
    }
}

#[test]
fn bounded_wait_catches_a_short_reader_and_no_wait_stays_fast_under_a_long_one() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    set_wal_hard_for_tests(None);
    // Control: no wait, a long reader: busy and fast.
    set_wal_retry_for_tests(Some(0));
    let mut l = lab(1);
    let r = reader(&l);
    for i in 0..5 {
        l.admit(&format!("L{i}"), 20);
    }
    let t = std::time::Instant::now();
    let rep = rotate_lineage(&mut l.db);
    let nowait_ms = t.elapsed().as_secs_f64() * 1e3;
    drop(r);
    // rotate_lineage itself waits by the connection's busy timeout; run through the
    // bound path (no-wait) instead to measure the configured wait.
    let _ = rep;
    let r = reader(&l);
    l.admit("L5", 20);
    let t = std::time::Instant::now();
    let rep = enforce_wal_bound(&mut l.db).unwrap();
    let nowait_ms_bound = t.elapsed().as_secs_f64() * 1e3;
    let nowait_busy = rep.map(|r| r.busy);
    r.execute_batch("COMMIT").unwrap();
    drop(r);
    assert_eq!(nowait_busy, Some(true));
    assert!(nowait_ms_bound < 50.0, "{nowait_ms_bound} ms");
    // Short reader, measured DURABLE_ROUNDS times on fresh stores. Every round must show the
    // bounded wait catching the reader within its wall-clock budget. The durable steps after
    // the wait (A to D: two commits and two TRUNCATE checkpoints, ten synchronous flushes when
    // traced) are storage-bound; hosted Windows runners show single flushes of 50-290 ms
    // (W1-B run 51260992491), so their budget applies to the fastest round: a regression that
    // adds durable work or CPU slows every round, a storage stall slows one.
    let mut rounds = Vec::new();
    for round in 0..DURABLE_ROUNDS {
        rounds.push(short_reader_round(
            round,
            nowait_ms,
            nowait_ms_bound,
            nowait_busy,
        ));
    }
    let durable_min = rounds.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
    let mut flushes: Vec<f64> = rounds.iter().map(|r| r.1).collect();
    flushes.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let flush_ms = flushes[flushes.len() / 2];
    let budget_ms = 20.0 + DURABLE_FLUSHES * flush_ms;
    out(&format!(
        "durable_min,rounds={DURABLE_ROUNDS},durable_min_ms={durable_min:.2},flush_ms={flush_ms:.3},budget_ms={budget_ms:.2}"
    ));
    assert!(
        durable_min < budget_ms,
        "fastest durable rotation of {DURABLE_ROUNDS} rounds {durable_min} ms over {budget_ms} ms \
         ({DURABLE_FLUSHES} flushes of {flush_ms} ms + 20 ms); rounds {rounds:?}"
    );
}

/// Rounds of the short-reader rotation; the durable budget applies to the fastest one.
const DURABLE_ROUNDS: usize = 5;

/// One short-reader rotation on a fresh store: checks the bounded wait and returns
/// (durable ms after the wait, median flush ms of this store's volume, whole call ms).
fn short_reader_round(
    round: usize,
    nowait_ms: f64,
    nowait_ms_bound: f64,
    nowait_busy: Option<bool>,
) -> (f64, f64, f64) {
    // Seed the WAL with no retry. Only the measured call uses the 40 ms reader retry; a
    // successful early bound must not make it a no-op (from PR #195, 91aba64).
    set_wal_retry_for_tests(Some(0));
    let mut l2 = lab(1);
    for i in 0..5 {
        l2.admit(&format!("S{i}"), 20);
    }
    let r = reader(&l2);
    l2.admit("S5", 20);
    let (wal, main) = (l2.wal_len(), main_len(&l2));
    let bound = wal_bound_pct().unwrap();
    assert!(
        wal * 100 > main.max(1) * bound,
        "the pinned fixture must exercise the bound: WAL {wal} B, main {main} B, bound {bound}%"
    );
    // Bounded wait of 40 ms, a reader that ends after about 5 ms: not busy.
    set_wal_retry_for_tests(Some(40));
    let h = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(5));
        r.execute_batch("COMMIT").unwrap();
        drop(r);
    });
    let t = std::time::Instant::now();
    let rep = enforce_wal_bound(&mut l2.db).unwrap();
    let waited_ms = t.elapsed().as_secs_f64() * 1e3;
    h.join().unwrap();
    out(&format!(
        "retry,round={round},nowait_rotate_ms={nowait_ms:.2},nowait_bound_ms={nowait_ms_bound:.2},nowait_busy={nowait_busy:?},bounded40_ms={waited_ms:.2},bounded40_busy={:?}",
        rep.as_ref().map(|r| r.busy)
    ));
    set_wal_retry_for_tests(Some(0));
    let r = rep.expect("the measured call must exercise the bound");
    assert!(!r.busy, "the bounded wait outlasted the short reader");
    // The bounded wait is a wall-clock budget on step 0 only: the short reader is caught
    // before the 40 ms budget runs out, measured as elapsed wall time (the sum of sleeps can
    // only be smaller).
    let wall_ms = r.step0_wait_wall_us as f64 / 1e3;
    let slept_ms = r.step0_wait_us as f64 / 1e3;
    assert!(
        slept_ms <= wall_ms,
        "slept {slept_ms} ms > wall {wall_ms} ms"
    );
    assert!(
        wall_ms < 40.0,
        "the short reader was not caught before the budget ran out: wall {wall_ms} ms, \
         whole call {waited_ms} ms, steps {:?}",
        r.steps_us
    );
    let flush_ms = median_flush_ms(l2.tmp.path());
    let durable_ms = waited_ms - wall_ms;
    out(&format!(
        "durable,round={round},whole_ms={waited_ms:.2},wait_wall_ms={wall_ms:.2},durable_ms={durable_ms:.2},flush_ms={flush_ms:.3},steps_us={:?}",
        r.steps_us
    ));
    (durable_ms, flush_ms, waited_ms)
}

/// Flush allowance of the durable rotation steps: the ten synchronous flushes traced on Linux
/// (fence off, as in this binary). No extra headroom: the budget applies to the fastest of
/// DURABLE_ROUNDS rotations, and on hosted Windows ten flushes left at least 21 ms of margin in
/// 90 clean rounds while ten added 4 KiB durable writes (mutant M8) failed 15 of 15.
const DURABLE_FLUSHES: f64 = 10.0;

/// Median wall time of one small write + full flush on the volume of `dir` (seven
/// samples): the unit the durable-step budget is expressed in.
fn median_flush_ms(dir: &Path) -> f64 {
    use std::io::Write;
    let path = dir.join("flush-probe.bin");
    let mut f = fs::File::create(&path).unwrap();
    let mut samples: Vec<f64> = (0..7)
        .map(|i| {
            f.write_all(&[i as u8; 4096]).unwrap();
            let t = std::time::Instant::now();
            f.sync_all().unwrap();
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    drop(f);
    let _ = fs::remove_file(&path);
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    samples[samples.len() / 2]
}
/// Negative control for the bounded wait: a reader that outlives the 40 ms budget. Step 0
/// must give up (busy, no durable step runs) once the budget has elapsed in wall-clock
/// time, however the OS rounds short sleeps. The busy path does no storage work, so its
/// whole duration is bounded too: budget + one 16 ms timer tick + 10 ms for the fence
/// read and the single checkpoint attempt.
#[test]
fn bounded_wait_gives_up_on_a_long_reader_within_its_wall_clock_budget() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    set_wal_hard_for_tests(None);
    set_wal_retry_for_tests(Some(0));
    let mut l = lab(1);
    for i in 0..5 {
        l.admit(&format!("G{i}"), 20);
    }
    let r = reader(&l);
    l.admit("G5", 20);
    set_wal_retry_for_tests(Some(40));
    let t = std::time::Instant::now();
    let rep = enforce_wal_bound(&mut l.db).unwrap();
    let whole_ms = t.elapsed().as_secs_f64() * 1e3;
    set_wal_retry_for_tests(Some(0));
    r.execute_batch("COMMIT").unwrap();
    drop(r);
    let rep = rep.expect("the reader pins the -wal past the bound");
    let wall_ms = rep.step0_wait_wall_us as f64 / 1e3;
    let slept_ms = rep.step0_wait_us as f64 / 1e3;
    out(&format!(
        "giveup,whole_ms={whole_ms:.2},wait_wall_ms={wall_ms:.2},slept_ms={slept_ms:.2},polls={},busy={},steps_us={:?}",
        rep.step0_polls, rep.busy, rep.steps_us
    ));
    assert!(
        rep.busy,
        "a reader that outlives the budget leaves the rotation busy"
    );
    assert!(!rep.rotated);
    assert!(
        rep.step0_polls >= 2,
        "the wait polled the reader: {} polls",
        rep.step0_polls
    );
    assert!(
        slept_ms <= wall_ms,
        "slept {slept_ms} ms > wall {wall_ms} ms"
    );
    // Premature exit: the wall-clock wait ends only once the budget has elapsed.
    assert!(wall_ms >= 40.0, "gave up before the budget: {wall_ms} ms");
    // Excessive waiting: at most one late wake-up (one 16 ms timer tick) past the budget.
    assert!(
        wall_ms <= 40.0 + 16.0,
        "waited past the budget: {wall_ms} ms"
    );
    assert!(
        whole_ms < 40.0 + 16.0 + 10.0,
        "{whole_ms} ms (wait {wall_ms} ms)"
    );
}

#[test]
fn hard_cap_defers_before_writing_and_admits_after_release() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    set_wal_retry_for_tests(Some(0));
    set_wal_hard_for_tests(Some(50));
    let mut l = lab(2);
    // Start from a bounded -wal (the lab's last rotation leaves frames behind).
    enforce_wal_bound(&mut l.db).unwrap();
    assert!(l.wal_len() * 100 <= main_len(&l) * 5);
    let r = reader(&l);
    let mut deferred = None;
    let mut acked = Vec::new();
    let mut max_ratio: f64 = 0.0;
    let mut max_step: f64 = 0.0;
    for i in 0..400 {
        let before = l.wal_len();
        let q = format!("H{i:03}");
        match try_admit(&mut l, &q, 20) {
            Ok(BatchOutcome::Admitted(_)) => acked.push(q),
            Err(AdmissionError::Storage(e)) if e.to_string().contains("pinned") => {
                deferred = Some(q);
                break;
            }
            other => panic!("{q}: {other:?}"),
        }
        max_ratio = max_ratio.max(l.wal_len() as f64 * 100.0 / main_len(&l) as f64);
        max_step =
            max_step.max((l.wal_len().saturating_sub(before)) as f64 * 100.0 / main_len(&l) as f64);
    }
    let q = deferred.expect("the hard cap deferred an admission");
    assert!(
        !acked.is_empty(),
        "admissions under the cap are acknowledged"
    );
    assert!(
        max_ratio <= 50.0 + max_step,
        "at most one admission past the cap: {max_ratio} (one admission {max_step})"
    );
    assert_eq!(d_batches(&l, &q), 0, "a deferred admission writes nothing");
    let wal_at_cap = l.wal_len();
    let ratio_at_cap = wal_at_cap as f64 * 100.0 / main_len(&l) as f64;
    // Still deferred while the reader stays open (no reader is interrupted).
    assert!(matches!(
        try_admit(&mut l, &q, 20),
        Err(AdmissionError::Storage(_))
    ));
    assert_eq!(l.wal_len(), wal_at_cap, "a deferral does not grow the -wal");
    r.execute_batch("COMMIT").unwrap();
    drop(r);
    assert!(matches!(
        try_admit(&mut l, &q, 20).unwrap(),
        BatchOutcome::Admitted(_)
    ));
    assert!(matches!(
        try_admit(&mut l, &q, 20).unwrap(),
        BatchOutcome::Redelivery(_)
    ));
    let after = l.wal_len();
    out(&format!(
        "hardcap,acked_before_cap={},max_ratio_pct={max_ratio:.2},max_one_admission_pct={max_step:.2},ratio_at_cap_pct={ratio_at_cap:.2},wal_after_release={after},main={}",
        acked.len(),
        main_len(&l)
    ));
    assert!(after * 100 <= main_len(&l) * 5);
    set_wal_hard_for_tests(None);
    l.restart().unwrap();
    for a in acked.iter().chain([&q]) {
        assert_eq!(d_batches(&l, a), 1, "{a}");
    }
}
