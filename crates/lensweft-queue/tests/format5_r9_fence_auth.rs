//! Round 9 D35: authenticated checkpoint fence (fence v4) and its external witness.
//!
//! Every test sets `F4D_CKPT_FENCE=1` and `F4D_FENCE_AUTH=1` itself (this binary always
//! runs them) and serializes on one lock, since the fence key and witness are read from
//! the environment. Each case replays a real store state with real files:
//! forged and unauthenticated fences, a fence of another store, a deleted open fence, a
//! replayed older sequence or older refresh, a tampered witness, the external checkpoint
//! of R7/R8, and the crash windows between the local fence and the witness.
//! Contrasts without the witness show which attacks the tag alone does not stop.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

struct Lab {
    tmp: tempfile::TempDir,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
    anchor: Anchor,
}

/// Key file and witness for this lab (`witness`: whether the witness is configured).
fn env_for(root: &Path, witness: bool) {
    std::env::set_var("F4D_CKPT_FENCE", "1");
    std::env::set_var("F4D_FENCE_AUTH", "1");
    let key = root.join("trust").join("fence.key");
    fs::create_dir_all(key.parent().unwrap()).unwrap();
    if !key.exists() {
        fs::write(&key, [7u8; 32]).unwrap();
    }
    std::env::set_var("F4D_FENCE_KEY_FILE", &key);
    if witness {
        std::env::set_var(
            "F4D_FENCE_WITNESS",
            root.join("trust").join("fence.witness"),
        );
    } else {
        std::env::remove_var("F4D_FENCE_WITNESS");
        // These labs exercise D35 without a witness (a lab-only configuration): no witness
        // directory either, and the production requirement is switched off for them.
        std::env::remove_var("F4D_FENCE_WITNESS_DIR");
        std::env::set_var("F4D_FENCE_WITNESS_REQUIRED", "0");
    }
}

fn lab(witness: bool) -> Lab {
    std::env::set_var("F4D_LINEAGE", "1");
    set_wal_bound_for_tests(None);
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    env_for(&root, witness);
    assert!(ckpt_fence_on() && fence_auth_on() && lineage_on());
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
        path: root.join("trust").join("anchor.json"),
    };
    let mut db = open(&dir).unwrap();
    provision_anchor(&db, &anchor).unwrap();
    let (c, _) =
        DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, Some(&anchor)).unwrap();
    let mut l = Lab {
        tmp,
        dir,
        target,
        tid,
        db,
        c,
        anchor,
    };
    for i in 0..2 {
        l.seal(&format!("Q{i:02}"));
    }
    l
}

impl Lab {
    fn root(&self) -> PathBuf {
        self.tmp.path().to_path_buf()
    }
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
    fn claim(&mut self, q: &str) {
        assert!(self
            .c
            .claim_next(&mut self.db, q, "w", 600_000)
            .unwrap()
            .is_some());
    }
    fn crash(&mut self) {
        drop(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ));
    }
    fn restart(&mut self) -> Result<EpochReport, DError> {
        self.crash();
        env_for(&self.root(), std::env::var("F4D_FENCE_WITNESS").is_ok());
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
    fn fence(&self) -> PathBuf {
        checkpoint_fence_path(&self.dir)
    }
    fn witness(&self) -> PathBuf {
        self.root().join("trust").join("fence.witness")
    }
    fn keep(&self, from: &Path, name: &str) -> PathBuf {
        let to = self.tmp.path().join(name);
        fs::copy(from, &to).unwrap();
        to
    }
    /// Files back in place with the store closed.
    fn put(&mut self, main: &Path, wal: Option<&Path>, fence: Option<&Path>) {
        self.crash();
        let _ = fs::remove_file(self.wal());
        let _ = fs::remove_file(self.shm());
        let _ = fs::remove_file(self.fence());
        let _ = fs::remove_file(fault_marker(&self.dir));
        fs::copy(main, self.main()).unwrap();
        if let Some(w) = wal {
            fs::copy(w, self.wal()).unwrap();
        }
        if let Some(f) = fence {
            fs::copy(f, self.fence()).unwrap();
        }
    }
    fn count(&self, q: &str) -> i64 {
        self.db
            .query_row(
                "SELECT count(*) FROM d_batch_key WHERE queue_id=?1",
                [q],
                |r| r.get(0),
            )
            .unwrap()
    }
    /// A reader that keeps step 0 of the next rotation busy.
    fn reader(&self) -> Connection {
        let r = Connection::open(self.main()).unwrap();
        r.execute_batch("BEGIN").unwrap();
        let _: i64 = r
            .query_row("SELECT count(*) FROM d_batch_key", [], |x| x.get(0))
            .unwrap();
        r
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    OpensClaimKept,
    OpensClaimLost,
    Refused(String),
}

fn outcome(l: &mut Lab, q: &str) -> Outcome {
    match l.restart() {
        Ok(_) => {
            if l.c
                .claim_next(&mut l.db, q, "w2", 600_000)
                .unwrap()
                .is_none()
            {
                Outcome::OpensClaimKept
            } else {
                Outcome::OpensClaimLost
            }
        }
        Err(e) => Outcome::Refused(e.to_string()),
    }
}

fn refused(o: &Outcome, needle: &str) -> bool {
    matches!(o, Outcome::Refused(m) if m.contains(needle))
}

fn record(line: String) {
    if let Ok(p) = std::env::var("F4D_R9_FENCE_OUT") {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .unwrap();
        writeln!(f, "{line}").unwrap();
    }
    eprintln!("{line}");
}

fn witness_state(l: &Lab) -> String {
    fs::read_to_string(l.witness())
        .unwrap_or_default()
        .split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The file is v4, full-width and tagged; the witness follows it.
#[test]
fn fence_v4_is_tagged_full_width_and_witnessed() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut l = lab(true);
    l.restart().unwrap();
    l.admit("P1", 2);
    l.claim("P1");
    let r = l.reader();
    l.admit("P2", 2);
    assert!(
        rotate_lineage_with(&mut l.db, LineageFault::None)
            .unwrap()
            .busy
    );
    let text = fs::read_to_string(l.fence()).unwrap();
    let head = text.lines().next().unwrap().to_string();
    let page = text.lines().nth(1).unwrap().to_string();
    assert!(head.starts_with("f4d-ckpt-fence-v4 "), "{head}");
    assert_eq!(page.split_whitespace().last().unwrap().len(), 64);
    assert!(text.trim_end().lines().last().unwrap().starts_with("mac "));
    assert!(witness_state(&l).starts_with("f4d-fence-witness-v1 open "));
    drop(r);
    record(format!("d35,format,{head},{}", witness_state(&l)));
}

/// The rotation's own crash windows (after step 0, A, B, C, none) all open and keep the
/// acknowledged claim; after step B the fence is gone and the witness is closed.
#[test]
fn crash_windows_of_the_rotation_open() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for fault in [
        LineageFault::AfterStep0,
        LineageFault::AfterA,
        LineageFault::AfterB,
        LineageFault::AfterC,
        LineageFault::None,
    ] {
        let mut l = lab(true);
        l.restart().unwrap();
        l.admit("P1", 2);
        l.claim("P1");
        rotate_lineage_with(&mut l.db, fault).unwrap();
        let left = l.fence().exists();
        let w = witness_state(&l);
        l.crash();
        let o = outcome(&mut l, "P1");
        record(format!(
            "d35,window,{fault:?},fence_left={left},witness={w},{o:?}"
        ));
        assert_eq!(o, Outcome::OpensClaimKept, "{fault:?}");
        if matches!(fault, LineageFault::AfterC | LineageFault::None) {
            assert!(!left && w.contains(" closed "), "{fault:?}: {w}");
        }
    }
}

/// Crash windows between the two files: the local fence written but the witness still
/// at the previous state (first fence and a later one), and the witness closed but the
/// local fence not yet removed. All open and keep the claim.
#[test]
fn crash_windows_between_fence_and_witness_open() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // (a) First fence of the store: no witness yet.
    let mut l = lab(true);
    l.restart().unwrap();
    let before = fs::read(l.witness()).ok();
    l.admit("P1", 2);
    l.claim("P1");
    rotate_lineage_with(&mut l.db, LineageFault::AfterStep0).unwrap();
    l.crash();
    match &before {
        Some(b) => fs::write(l.witness(), b).unwrap(),
        None => {
            let _ = fs::remove_file(l.witness());
        }
    }
    let o = outcome(&mut l, "P1");
    record(format!("d35,local-ahead,first={},{o:?}", before.is_none()));
    assert_eq!(o, Outcome::OpensClaimKept);

    // (b) A later fence: the witness still says the previous fence is closed.
    let mut l = lab(true);
    l.restart().unwrap();
    l.admit("P1", 2);
    l.claim("P1");
    rotate_lineage_with(&mut l.db, LineageFault::None).unwrap();
    let closed = fs::read(l.witness()).unwrap();
    assert!(witness_state(&l).contains(" closed "));
    l.admit("P2", 2);
    rotate_lineage_with(&mut l.db, LineageFault::AfterStep0).unwrap();
    l.crash();
    fs::write(l.witness(), &closed).unwrap();
    let o = outcome(&mut l, "P1");
    record(format!("d35,local-ahead,later,{o:?}"));
    assert_eq!(o, Outcome::OpensClaimKept);

    // (c) Witness closed, local fence not yet removed.
    let mut l = lab(true);
    l.restart().unwrap();
    l.admit("P1", 2);
    l.claim("P1");
    rotate_lineage_with(&mut l.db, LineageFault::AfterStep0).unwrap();
    let f = l.keep(&l.fence(), "fence.open");
    rotate_lineage_with(&mut l.db, LineageFault::None).unwrap();
    assert!(!l.fence().exists() && witness_state(&l).contains(" closed "));
    l.crash();
    fs::copy(&f, l.fence()).unwrap();
    let o = outcome(&mut l, "P1");
    let removed = !l.fence().exists();
    record(format!(
        "d35,witness-closed-local-left,{o:?},removed={removed}"
    ));
    assert_eq!(o, Outcome::OpensClaimKept);
    assert!(removed, "a stale local fence is removed at open");
}

/// An external checkpoint (another program's TRUNCATE after a busy step 0, the R7/R8
/// case) opens through the full-width page proof, and the fence is closed afterwards.
#[test]
fn external_checkpoint_after_busy_step0_opens() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut l = lab(true);
    l.restart().unwrap();
    l.admit("P1", 2);
    l.claim("P1");
    let r = l.reader();
    l.admit("P2", 2);
    assert!(
        rotate_lineage_with(&mut l.db, LineageFault::None)
            .unwrap()
            .busy
    );
    l.admit("P3", 2);
    drop(r);
    let b: i64 =
        l.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
            .unwrap();
    assert_eq!(b, 0);
    l.crash();
    let o = outcome(&mut l, "P1");
    let p3 = l.count("P3");
    record(format!(
        "d35,external-checkpoint,{o:?},p3={p3},fence_left={},witness={}",
        l.fence().exists(),
        witness_state(&l)
    ));
    assert_eq!(o, Outcome::OpensClaimKept);
    assert_eq!(p3, 1);
    assert!(!l.fence().exists() && witness_state(&l).contains(" closed "));
}

/// Forged or unauthenticated fences: a changed digest or frame count with the old tag,
/// a fence tagged under another key, and a v3 fence while authentication is on. Each is
/// refused, including the one whose forged digests would otherwise prove a checkpoint.
#[test]
fn forged_and_unauthenticated_fences_are_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut l = lab(true);
    l.restart().unwrap();
    l.admit("P1", 2);
    l.claim("P1");
    let r = l.reader();
    l.admit("P2", 2);
    assert!(
        rotate_lineage_with(&mut l.db, LineageFault::None)
            .unwrap()
            .busy
    );
    drop(r);
    l.crash();
    let main = l.keep(&l.main(), "m");
    let wal = l.keep(&l.wal(), "w");
    let good = fs::read_to_string(l.fence()).unwrap();
    let mut cases: Vec<(&str, String)> = Vec::new();
    // A changed page digest (one hex digit), tag kept.
    let mut lines: Vec<String> = good.lines().map(String::from).collect();
    let last = lines[1].pop().unwrap();
    lines[1].push(if last == '0' { '1' } else { '0' });
    cases.push(("digest", lines.join("\n") + "\n"));
    // A lower frame count, tag kept (would weaken the prefix check).
    let mut lines: Vec<String> = good.lines().map(String::from).collect();
    let mut h: Vec<String> = lines[0].split(' ').map(String::from).collect();
    h[3] = "1".into();
    lines[0] = h.join(" ");
    cases.push(("frames", lines.join("\n") + "\n"));
    // The same body tagged under another key.
    let other = l.root().join("trust").join("other.key");
    fs::write(&other, [9u8; 32]).unwrap();
    // The v3 rendering of the same fence (no tag).
    let body: String = good
        .lines()
        .filter(|x| !x.starts_with("mac "))
        .map(|x| format!("{x}\n"))
        .collect();
    let mut v3 = body.replacen("f4d-ckpt-fence-v4", "f4d-ckpt-fence-v3", 1);
    let head: Vec<&str> = v3.lines().next().unwrap().split(' ').take(7).collect();
    let head = head.join(" ");
    let first = v3.lines().next().unwrap().to_string();
    v3 = v3.replacen(&first, &head, 1);
    cases.push(("v3-unauthenticated", v3));
    for (name, text) in &cases {
        let f = l.root().join(format!("forged.{name}"));
        fs::write(&f, text).unwrap();
        l.put(&main, Some(&wal), Some(&f));
        let o = outcome(&mut l, "P1");
        record(format!("d35,forged,{name},{o:?}"));
        assert!(refused(&o, "not authentic"), "{name}: {o:?}");
    }
    // Tagged under another key: the store's key does not verify it.
    let key = std::env::var("F4D_FENCE_KEY_FILE").unwrap();
    let saved = fs::read(&key).unwrap();
    fs::write(&key, fs::read(&other).unwrap()).unwrap();
    let w_saved = fs::read(l.witness()).unwrap();
    let _ = fs::remove_file(l.witness());
    l.put(&main, Some(&wal), None);
    let _ = l.restart();
    // A fence written under the other key: open a busy step 0 again.
    let r = l.reader();
    l.admit("P4", 1);
    let _ = rotate_lineage_with(&mut l.db, LineageFault::None).unwrap();
    drop(r);
    l.crash();
    let foreign = l.keep(&l.fence(), "fence.otherkey");
    fs::write(&key, &saved).unwrap();
    fs::write(l.witness(), &w_saved).unwrap();
    l.put(&main, Some(&wal), Some(&foreign));
    let o = outcome(&mut l, "P1");
    record(format!("d35,forged,other-key,{o:?}"));
    assert!(refused(&o, "not authentic"), "other key: {o:?}");
}

/// The R7-C adversarial page cases (a fenced page put back to its pre-copy image, or
/// foreign bytes) after an external TRUNCATE stay refused under v4.
#[test]
fn pre_and_foreign_page_images_are_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for variant in ["pre", "foreign"] {
        let mut l = lab(true);
        l.restart().unwrap();
        l.admit("P1", 2);
        l.claim("P1");
        let r = l.reader();
        l.admit("P2", 2);
        let pre_main = fs::read(l.main()).unwrap();
        assert!(
            rotate_lineage_with(&mut l.db, LineageFault::None)
                .unwrap()
                .busy
        );
        drop(r);
        let _: i64 =
            l.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
                .unwrap();
        l.crash();
        let fence = l.keep(&l.fence(), "fence.adv");
        let main = fs::read(l.main()).unwrap();
        let ps = match u16::from_be_bytes([main[16], main[17]]) {
            1 => 65536,
            p => p as usize,
        };
        let p = (1..=pre_main.len() / ps)
            .find(|&p| pre_main[(p - 1) * ps..p * ps] != main[(p - 1) * ps..p * ps])
            .expect("a changed page");
        let mut bad = main.clone();
        match variant {
            "pre" => bad[(p - 1) * ps..p * ps].copy_from_slice(&pre_main[(p - 1) * ps..p * ps]),
            _ => bad[(p - 1) * ps + 100] ^= 0x5a,
        }
        let m = l.root().join("adv.main");
        fs::write(&m, &bad).unwrap();
        l.put(&m, None, Some(&fence));
        let o = outcome(&mut l, "P1");
        record(format!("d35,page-image,{variant},page={p},{o:?}"));
        assert!(matches!(o, Outcome::Refused(_)), "{variant}: {o:?}");
    }
}

/// A fence that names another store (same key, another lineage nonce) is refused while
/// its generation is current. Without a witness, so the nonce binding alone decides.
#[test]
fn fence_of_another_store_is_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut b = lab(false);
    b.restart().unwrap();
    b.admit("P1", 2);
    b.claim("P1");
    let r = b.reader();
    b.admit("P2", 2);
    assert!(
        rotate_lineage_with(&mut b.db, LineageFault::None)
            .unwrap()
            .busy
    );
    drop(r);
    b.crash();
    let foreign = b.keep(&b.fence(), "fence.b");

    let mut a = lab(false);
    // Same key file bytes in both labs (env_for writes the same key).
    a.restart().unwrap();
    a.admit("P1", 2);
    a.claim("P1");
    let r = a.reader();
    a.admit("P2", 2);
    assert!(
        rotate_lineage_with(&mut a.db, LineageFault::None)
            .unwrap()
            .busy
    );
    drop(r);
    a.crash();
    let main = a.keep(&a.main(), "m");
    let wal = a.keep(&a.wal(), "w");
    let gen_of = |p: &Path| -> String {
        fs::read_to_string(p)
            .unwrap()
            .split_whitespace()
            .nth(4)
            .unwrap()
            .to_string()
    };
    let same_gen = gen_of(&foreign) == gen_of(&a.fence());
    // Empty -wal (another program truncated it): only the fence decides.
    a.put(&main, None, Some(&foreign));
    let o = outcome(&mut a, "P1");
    record(format!("d35,wrong-store,same_gen={same_gen},{o:?}"));
    assert!(
        same_gen,
        "both labs must be at the same generation for this case"
    );
    assert!(refused(&o, "another store or lineage"), "{o:?}");
    let _ = wal;
}

/// Deleting an open fence (busy step 0) and pairing the main file with a stale -wal
/// prefix that lacks the acknowledged claim. With the witness: refused. Without it (the
/// R6 "lost fence file" residual): opens and the claim is lost.
#[test]
fn deleted_open_fence_is_refused_with_the_witness() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for witness in [true, false] {
        let mut l = lab(witness);
        l.restart().unwrap();
        l.admit("P1", 2);
        l.crash();
        let w_pre = l.keep(&l.wal(), "w_pre");
        l.db = open(&l.dir).unwrap();
        l.restart().unwrap();
        l.claim("P1");
        let r = l.reader();
        assert!(
            rotate_lineage_with(&mut l.db, LineageFault::None)
                .unwrap()
                .busy
        );
        drop(r);
        l.crash();
        let main = l.keep(&l.main(), "m");
        l.put(&main, Some(&w_pre), None);
        let o = outcome(&mut l, "P1");
        record(format!("d35,deleted-open-fence,witness={witness},{o:?}"));
        if witness {
            assert!(refused(&o, "fence file is missing"), "{o:?}");
        } else {
            assert_ne!(
                o,
                Outcome::OpensClaimKept,
                "contrast: the tag alone cannot help"
            );
        }
    }
}

/// Replays: an older refresh of the open fence (fewer frames) with the -wal cut back to
/// it drops an acknowledged admission; an older closed sequence put back over an open
/// one. With the witness both are refused; without it the older refresh opens and the
/// admission is lost (contrast).
#[test]
fn replayed_older_fences_are_refused_with_the_witness() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for witness in [true, false] {
        let mut l = lab(witness);
        l.restart().unwrap();
        l.admit("P1", 2);
        l.claim("P1");
        let r = l.reader();
        l.admit("P2", 2);
        assert!(
            rotate_lineage_with(&mut l.db, LineageFault::None)
                .unwrap()
                .busy
        );
        let old_fence = l.keep(&l.fence(), "fence.old");
        let old_wal = l.keep(&l.wal(), "wal.old");
        l.admit("P3", 2);
        drop(r);
        l.crash();
        let main = l.keep(&l.main(), "m");
        assert_ne!(
            fs::read(&old_fence).unwrap(),
            fs::read(l.fence()).unwrap(),
            "the admission refreshed the fence"
        );
        l.put(&main, Some(&old_wal), Some(&old_fence));
        let o = outcome(&mut l, "P1");
        let p3 = if matches!(o, Outcome::Refused(_)) {
            -1
        } else {
            l.count("P3")
        };
        record(format!(
            "d35,replay-old-refresh,witness={witness},{o:?},p3={p3}"
        ));
        if witness {
            assert!(refused(&o, "older refresh"), "{o:?}");
        } else {
            assert!(
                !matches!(o, Outcome::Refused(_)) && p3 == 0,
                "contrast: without the witness the replay opens and drops P3 ({o:?}, {p3})"
            );
        }
    }

    // An older closed sequence put back over an open later one.
    let mut l = lab(true);
    l.restart().unwrap();
    l.admit("P1", 2);
    l.claim("P1");
    let r = l.reader();
    assert!(
        rotate_lineage_with(&mut l.db, LineageFault::None)
            .unwrap()
            .busy
    );
    let seq1 = l.keep(&l.fence(), "fence.seq1");
    drop(r);
    rotate_lineage_with(&mut l.db, LineageFault::None).unwrap();
    l.admit("P2", 2);
    let r = l.reader();
    assert!(
        rotate_lineage_with(&mut l.db, LineageFault::None)
            .unwrap()
            .busy
    );
    drop(r);
    l.crash();
    fs::copy(&seq1, l.fence()).unwrap();
    let o = outcome(&mut l, "P1");
    record(format!("d35,replay-old-sequence,{o:?}"));
    assert!(refused(&o, "is not the fence its witness names"), "{o:?}");
}

/// The witness itself: tampered (tag kept) or replaced by another store's witness.
#[test]
fn tampered_witness_is_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut l = lab(true);
    l.restart().unwrap();
    l.admit("P1", 2);
    l.claim("P1");
    let r = l.reader();
    assert!(
        rotate_lineage_with(&mut l.db, LineageFault::None)
            .unwrap()
            .busy
    );
    drop(r);
    l.crash();
    let text = fs::read_to_string(l.witness()).unwrap();
    let mut parts: Vec<String> = text.split(' ').map(String::from).collect();
    parts[2] = "99".into();
    fs::write(l.witness(), parts.join(" ")).unwrap();
    let o = outcome(&mut l, "P1");
    record(format!("d35,witness-tampered,{o:?}"));
    assert!(refused(&o, "witness unreadable or not authentic"), "{o:?}");
    // Witness removed while the fence is past sequence 1.
    fs::write(l.witness(), &text).unwrap();
    let seq: u64 = text.split(' ').nth(2).unwrap().parse().unwrap();
    fs::remove_file(l.witness()).unwrap();
    let o = outcome(&mut l, "P1");
    record(format!("d35,witness-removed,seq={seq},{o:?}"));
    if seq > 1 {
        assert!(refused(&o, "has no witness record"), "{o:?}");
    } else {
        assert_eq!(o, Outcome::OpensClaimKept);
    }
}

/// Configuration: authentication without a key file fails closed at open; a v4 fence
/// with authentication off is unreadable (no key to check it).
#[test]
fn configuration_fails_closed() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut l = lab(true);
    l.restart().unwrap();
    l.admit("P1", 2);
    l.claim("P1");
    let r = l.reader();
    assert!(
        rotate_lineage_with(&mut l.db, LineageFault::None)
            .unwrap()
            .busy
    );
    drop(r);
    l.crash();
    let key = std::env::var("F4D_FENCE_KEY_FILE").unwrap();
    std::env::remove_var("F4D_FENCE_KEY_FILE");
    let e = open(&l.dir)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    record(format!("d35,no-key,{e}"));
    assert!(e.contains("F4D_FENCE_KEY_FILE"), "{e}");
    std::env::set_var("F4D_FENCE_KEY_FILE", &key);
    std::env::set_var("F4D_FENCE_AUTH", "0");
    let e = open(&l.dir)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    record(format!("d35,auth-off-v4,{e}"));
    assert!(e.contains("checkpoint fence file unreadable"), "{e}");
    std::env::set_var("F4D_FENCE_AUTH", "1");
}
