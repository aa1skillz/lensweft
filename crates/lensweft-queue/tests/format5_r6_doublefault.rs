//! Round 6 workstream D: the lineage residuals around a checkpoint.
//!
//! R5 documented two double-fault residuals (a main file torn by a crash during a
//! checkpoint, paired with a stale -wal prefix; and an external checkpoint with a stale
//! prefix) and closed R-L1b for step B of the rotation. These tests replay, with real
//! files, what happens around step 0 of the rotation (the TRUNCATE checkpoint that copies
//! everything since the last rotation):
//!
//! * S0: step 0 completes, the process dies before step A, and the main file is then
//!   paired with a stale strict prefix of the -wal step 0 copied (the R-L1b shape, one
//!   checkpoint earlier).
//! * T(k): step 0 is torn after it copied pages 1..=k (SQLite copies frames in page order),
//!   and the torn main file is paired with the same stale prefix, with no -wal at all, or
//!   with its own full -wal (control).
//!
//! Each case records whether the store opens and whether the acknowledged claim survives.
//! With `F4D_CKPT_FENCE=1` (Round 6 prototype) the rotation writes a checkpoint fence
//! before step 0 and every case that would lose the claim must be refused.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::{Connection, OpenFlags};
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

fn fence_on() -> bool {
    std::env::var("F4D_CKPT_FENCE").as_deref() == Ok("1")
}

fn lab(n: usize) -> Lab {
    std::env::set_var("F4D_LINEAGE", "1");
    // R7: stale -wal states are built by hand here; the WAL bound is off for this binary
    // (tests/r7_walbound.rs covers the bound).
    set_wal_bound_for_tests(None);
    assert!(lineage_on());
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
    fn fence(&self) -> PathBuf {
        checkpoint_fence_path(&self.dir)
    }
    fn keep(&self, from: &Path, name: &str) -> PathBuf {
        let to = self.tmp.path().join(name);
        fs::copy(from, &to).unwrap();
        to
    }
    /// Files back in place with the store closed: `main`, optionally a -wal, and the
    /// checkpoint fence as it stood (`fence`), or none.
    fn put(&mut self, main: &Path, wal: Option<&Path>, fence: Option<&Path>) {
        self.crash();
        let _ = fs::remove_file(self.wal());
        let _ = fs::remove_file(self.shm());
        let _ = fs::remove_file(self.fence());
        // Each case starts from the same files: no fault marker from the previous case.
        let _ = fs::remove_file(fault_marker(&self.dir));
        fs::copy(main, self.main()).unwrap();
        if let Some(w) = wal {
            fs::copy(w, self.wal()).unwrap();
        }
        if let Some(f) = fence {
            fs::copy(f, self.fence()).unwrap();
        }
    }
    /// Whether the acknowledged claim on P1 survived: a second worker gets nothing.
    fn claim_kept(&mut self) -> bool {
        self.c
            .claim_next(&mut self.db, "P1", "w2", 600_000)
            .unwrap()
            .is_none()
    }
}

/// A completed checkpoint of `main` + `wal`, computed on copies with plain SQLite.
fn checkpointed(main: &Path, wal: &Path, tmp: &Path, name: &str) -> Vec<u8> {
    let d = tmp.join(name);
    fs::create_dir_all(&d).unwrap();
    let m = d.join("m.sqlite");
    fs::copy(main, &m).unwrap();
    fs::copy(wal, d.join("m.sqlite-wal")).unwrap();
    let c = Connection::open_with_flags(&m, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    let (busy, _, _): (i64, i64, i64) = c
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(busy, 0);
    drop(c);
    fs::read(&m).unwrap()
}

fn page_size(b: &[u8]) -> usize {
    match u16::from_be_bytes([b[16], b[17]]) {
        1 => 65536,
        p => p as usize,
    }
}

/// A main file torn after the checkpoint wrote pages 1..=k: those pages from `after`,
/// the rest from `before` (SQLite's checkpoint writes frames in ascending page order).
fn torn(before: &[u8], after: &[u8], k: usize) -> Vec<u8> {
    let ps = page_size(after);
    let n = before.len().max(k.min(after.len() / ps) * ps);
    let mut out = vec![0u8; n];
    out[..before.len()].copy_from_slice(before);
    let cut = (k * ps).min(after.len());
    out[..cut].copy_from_slice(&after[..cut]);
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    OpensClaimKept,
    OpensClaimLost,
    Refused(String),
}

fn outcome(l: &mut Lab) -> Outcome {
    match l.restart() {
        Ok(_) => {
            if l.claim_kept() {
                Outcome::OpensClaimKept
            } else {
                Outcome::OpensClaimLost
            }
        }
        Err(e) => Outcome::Refused(e.to_string()),
    }
}

fn out_file() -> Option<PathBuf> {
    std::env::var("F4D_R6_DF_OUT").ok().map(PathBuf::from)
}

fn record(lines: &[String]) {
    if let Some(p) = out_file() {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .unwrap();
        for l in lines {
            writeln!(f, "{l}").unwrap();
        }
    }
}

/// Runs to the moment before step 0 with an acknowledged claim in the -wal and returns
/// (stale prefix without the claim, full -wal, main before step 0, fence after the fence
/// write or None when the fence is off).
fn before_step0(l: &mut Lab) -> (PathBuf, PathBuf, PathBuf, Option<PathBuf>) {
    l.restart().unwrap();
    l.admit("P1", 2);
    l.crash();
    let w_pre = l.keep(&l.wal(), "w_pre.wal");
    l.db = open(&l.dir).unwrap();
    let claim = l.c.claim_next(&mut l.db, "P1", "w", 600_000).unwrap();
    assert!(claim.is_some(), "acknowledged claim");
    let f = if fence_on() {
        write_checkpoint_fence(&l.dir, &l.db).unwrap();
        Some(l.keep(&l.fence(), "fence.saved"))
    } else {
        None
    };
    l.crash();
    let w_full = l.keep(&l.wal(), "w_full.wal");
    let m_pre = l.keep(&l.main(), "m_pre.main");
    (w_pre, w_full, m_pre, f)
}

#[test]
fn s0_completed_step0_then_stale_prefix() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    let (w_pre, w_full, m_pre, f) = before_step0(&mut l);
    let a = l.keep(&l.anchor.path, "anchor.s0");
    let m_ck = checkpointed(&m_pre, &w_full, l.tmp.path(), "ck");
    let m_ck_path = l.tmp.path().join("m_ck.main");
    fs::write(&m_ck_path, &m_ck).unwrap();
    // Control: step 0 done, crash before A. R5 step 0 is TRUNCATE (main alone); the
    // fenced step 0 is RESTART, which leaves the copied -wal in place.
    let own = if fence_on() {
        Some(w_full.as_path())
    } else {
        None
    };
    l.put(&m_ck_path, own, f.as_deref());
    let control = outcome(&mut l);
    // S0: checkpointed main + stale prefix of the -wal step 0 copied.
    fs::copy(&a, &l.anchor.path).unwrap();
    l.put(&m_ck_path, Some(&w_pre), f.as_deref());
    let s0 = outcome(&mut l);
    let mode = if fence_on() { "fence" } else { "r5" };
    record(&[
        format!("{mode},S0-control,main_after_step0_alone,{control:?}"),
        format!("{mode},S0,main_after_step0+stale_prefix,{s0:?}"),
    ]);
    eprintln!("S0 control: {control:?}\nS0 stale prefix: {s0:?}");
    if fence_on() {
        assert_eq!(
            control,
            Outcome::OpensClaimKept,
            "fence must not refuse the legit state"
        );
        assert!(matches!(s0, Outcome::Refused(_)), "{s0:?}");
    } else {
        assert_eq!(control, Outcome::OpensClaimKept);
    }
}

#[test]
fn t_torn_step0_at_every_page() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut l = lab(3);
    let (w_pre, w_full, m_pre, f) = before_step0(&mut l);
    let a = l.keep(&l.anchor.path, "anchor.t");
    let before = fs::read(&m_pre).unwrap();
    let after = checkpointed(&m_pre, &w_full, l.tmp.path(), "ck");
    let ps = page_size(&after);
    let pages = after.len() / ps;
    let changed: Vec<usize> = (1..=pages)
        .filter(|&p| {
            let r = (p - 1) * ps..p * ps;
            before.get(r.clone()) != after.get(r)
        })
        .collect();
    let mode = if fence_on() { "fence" } else { "r5" };
    let mut lines = vec![format!(
        "{mode},T-info,pages={pages},changed={}",
        changed
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    )];
    let mut lost = 0;
    // Cuts: nothing copied yet, after each changed page, everything copied.
    let mut cuts = vec![0];
    cuts.extend(changed.iter().copied());
    for k in cuts {
        let m = l.tmp.path().join(format!("torn{k}.main"));
        fs::write(&m, torn(&before, &after, k)).unwrap();
        for (name, wal) in [
            ("own_wal", Some(w_full.as_path())),
            ("stale_prefix", Some(w_pre.as_path())),
            ("no_wal", None),
        ] {
            fs::copy(&a, &l.anchor.path).unwrap();
            l.put(&m, wal, f.as_deref());
            let o = outcome(&mut l);
            if name == "own_wal" {
                assert_eq!(o, Outcome::OpensClaimKept, "torn at {k} with its own -wal");
            }
            if o == Outcome::OpensClaimLost {
                lost += 1;
            }
            // R7-C (fence v2): a main file holding every fenced page image with no -wal
            // proves a complete checkpoint and opens with the claim; any torn cut is refused.
            let complete = changed.last() == Some(&k) && name == "no_wal";
            if fence_on() && name != "own_wal" && k > 0 && !complete {
                assert!(
                    matches!(o, Outcome::Refused(_)),
                    "fence: torn at {k} + {name}: {o:?}"
                );
            }
            if fence_on() && complete {
                assert_eq!(
                    o,
                    Outcome::OpensClaimKept,
                    "fence v2: complete copy, no -wal"
                );
            }
            lines.push(format!("{mode},T,{k},{name},{o:?}"));
        }
    }
    lines.push(format!("{mode},T-summary,claim_lost_cases={lost}"));
    eprintln!("{}", lines.join("\n"));
    record(&lines);
}

/// With the fence on: a crash at every step of the fenced rotation leaves a state that
/// opens and keeps the claim (no false refusal), and the fence file is gone once the
/// rotation's step B finished.
#[test]
fn fenced_rotation_crash_windows_open() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    if !fence_on() {
        return;
    }
    for fault in [
        LineageFault::AfterStep0,
        LineageFault::AfterA,
        LineageFault::AfterB,
        LineageFault::AfterC,
        LineageFault::None,
    ] {
        let mut l = lab(2);
        l.restart().unwrap();
        l.admit("P1", 2);
        assert!(l
            .c
            .claim_next(&mut l.db, "P1", "w", 600_000)
            .unwrap()
            .is_some());
        rotate_lineage_with(&mut l.db, fault).unwrap();
        let fence_left = l.fence().exists();
        l.crash();
        let o = outcome(&mut l);
        record(&[format!(
            "fence,W,{fault:?},fence_file_after_step={fence_left},{o:?}"
        )]);
        assert_eq!(o, Outcome::OpensClaimKept, "{fault:?}");
        if matches!(fault, LineageFault::AfterC | LineageFault::None) {
            assert!(!fence_left, "{fault:?}: fence must be gone after step B");
        }
    }
}

/// Round 6 residual (false refusal): a checkpoint run outside the rotation, after a
/// fenced step 0 that a reader made busy, empties the -wal the fence still names. Round 6
/// refused this start. R7-C (fence v2): the main file holds every fenced page image, so
/// the start proves a complete checkpoint, opens, keeps the claim and closes the fence.
#[test]
fn fenced_busy_step0_then_external_truncate_opens() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    if !fence_on() {
        return;
    }
    let mut l = lab(2);
    l.restart().unwrap();
    l.admit("P1", 2);
    assert!(l
        .c
        .claim_next(&mut l.db, "P1", "w", 600_000)
        .unwrap()
        .is_some());
    let reader = rusqlite::Connection::open(l.main()).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM d_batch_key", [], |r| r.get(0))
        .unwrap();
    l.admit("P2", 2);
    let r = rotate_lineage_with(&mut l.db, LineageFault::None).unwrap();
    let busy = r.busy;
    let fence_left = l.fence().exists();
    reader.execute_batch("COMMIT").unwrap();
    drop(reader);
    let (b, _, _): (i64, i64, i64) =
        l.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    l.crash();
    let o = outcome(&mut l);
    record(&[format!(
        "fence,X,busy_step0={busy},fence_left={fence_left},external_truncate_busy={b},{o:?}"
    )]);
    assert!(busy && fence_left && b == 0);
    assert_eq!(o, Outcome::OpensClaimKept, "{o:?}");
    assert!(
        !l.fence().exists(),
        "the start rotates and closes the fence"
    );
}

/// R7-C: busy step 0, then an acknowledged admission of this process (the fence follows
/// it), then another program's TRUNCATE checkpoint, then a crash: opens, keeps the claim
/// and the later admission.
#[test]
fn r7_busy_step0_claim_then_external_truncate_opens() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    if !fence_on() {
        return;
    }
    let mut l = lab(2);
    l.restart().unwrap();
    l.admit("P1", 2);
    assert!(l
        .c
        .claim_next(&mut l.db, "P1", "w", 600_000)
        .unwrap()
        .is_some());
    let reader = rusqlite::Connection::open(l.main()).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM d_batch_key", [], |r| r.get(0))
        .unwrap();
    l.admit("P2", 2);
    let r = rotate_lineage_with(&mut l.db, LineageFault::None).unwrap();
    assert!(r.busy && l.fence().exists());
    let fence_before = fs::read_to_string(l.fence()).unwrap();
    // The later write: an admission acknowledged after the busy step 0.
    l.admit("P3", 2);
    let fence_after = fs::read_to_string(l.fence()).unwrap();
    reader.execute_batch("COMMIT").unwrap();
    drop(reader);
    let b: i64 =
        l.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
            .unwrap();
    l.crash();
    let o = outcome(&mut l);
    let p3_kept = o == Outcome::OpensClaimKept
        && l.db
            .query_row(
                "SELECT count(*) FROM d_batch_key WHERE queue_id='P3'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
            == 1;
    record(&[format!(
        "fence,X2,refreshed={},external_truncate_busy={b},{o:?},p3_admission_kept={p3_kept}",
        fence_before != fence_after
    )]);
    assert_ne!(fence_before, fence_after, "the commit refreshed the fence");
    assert_eq!(b, 0);
    assert_eq!(o, Outcome::OpensClaimKept);
    assert!(p3_kept);
}

/// R8 workstream C (R7 residual): busy step 0, a later admission, the reader closes, a
/// complete checkpoint of this process (PASSIVE, all frames), the next admission restarts
/// the -wal (salt-1 + 1), then another program's TRUNCATE checkpoint, then a crash. R7
/// refused this store (the fence still named the old salts and the fenced pages held newer
/// images). R8 rebases the open fence onto the restarted -wal at the restarting commit:
/// opens, keeps the claim and both later admissions.
#[test]
fn r8_busy_step0_restart_then_external_truncate_opens() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    if !fence_on() {
        return;
    }
    let mut l = lab(2);
    l.restart().unwrap();
    l.admit("P1", 2);
    assert!(l
        .c
        .claim_next(&mut l.db, "P1", "w", 600_000)
        .unwrap()
        .is_some());
    let reader = rusqlite::Connection::open(l.main()).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM d_state", [], |r| r.get(0))
        .unwrap();
    l.admit("P2", 2);
    let r = rotate_lineage_with(&mut l.db, LineageFault::None).unwrap();
    assert!(r.busy && l.fence().exists());
    l.admit("P3", 2);
    reader.execute_batch("COMMIT").unwrap();
    drop(reader);
    let wal_salt1 = |l: &Lab| -> u32 {
        let mut w = l.main().into_os_string();
        w.push("-wal");
        let b = fs::read(w).unwrap();
        u32::from_be_bytes(b[16..20].try_into().unwrap())
    };
    let s_before = wal_salt1(&l);
    let (busy, _, _): (i64, i64, i64) =
        l.db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(busy, 0);
    let fence_before = fs::read_to_string(l.fence()).unwrap();
    l.admit("P4", 2);
    let s_after = wal_salt1(&l);
    let fence_after = fs::read_to_string(l.fence()).unwrap();
    let ext = rusqlite::Connection::open(l.main()).unwrap();
    let b: i64 = ext
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .unwrap();
    drop(ext);
    l.crash();
    let o = outcome(&mut l);
    let kept = |q: &str, l: &Lab| -> bool {
        l.db.query_row(
            "SELECT count(*) FROM d_batch_key WHERE queue_id=?1",
            [q],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            == 1
    };
    let later_kept = o == Outcome::OpensClaimKept && kept("P3", &l) && kept("P4", &l);
    record(&[format!(
        "fence,X3,restarted={},rebased={},external_truncate_busy={b},{o:?},later_admissions_kept={later_kept}",
        s_after == s_before.wrapping_add(1),
        fence_before != fence_after
    )]);
    assert_eq!(
        s_after,
        s_before.wrapping_add(1),
        "the admission restarted the -wal"
    );
    assert_eq!(b, 0);
    assert_eq!(o, Outcome::OpensClaimKept);
    assert!(later_kept);
}

/// R7-C adversarial: after the external TRUNCATE of X, one fenced page in the main file
/// is put back to its image from before the copy (a torn copy whose -wal was lost) or
/// overwritten with other bytes. Both starts are refused.
#[test]
fn r7_fence_v2_refuses_pre_and_foreign_page_images() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    if !fence_on() {
        return;
    }
    for variant in ["pre", "foreign"] {
        let mut l = lab(2);
        l.restart().unwrap();
        l.admit("P1", 2);
        assert!(l
            .c
            .claim_next(&mut l.db, "P1", "w", 600_000)
            .unwrap()
            .is_some());
        let reader = rusqlite::Connection::open(l.main()).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let _: i64 = reader
            .query_row("SELECT count(*) FROM d_batch_key", [], |r| r.get(0))
            .unwrap();
        l.admit("P2", 2);
        let pre_main = fs::read(l.main()).unwrap();
        let r = rotate_lineage_with(&mut l.db, LineageFault::None).unwrap();
        assert!(r.busy);
        reader.execute_batch("COMMIT").unwrap();
        drop(reader);
        let _: i64 =
            l.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
                .unwrap();
        l.crash();
        let fence = l.keep(&l.fence(), "fence.adv");
        let main = fs::read(l.main()).unwrap();
        let ps = page_size(&main);
        // A page the fenced frames changed and that existed before the copy.
        let p = (1..=pre_main.len() / ps)
            .find(|&p| pre_main[(p - 1) * ps..p * ps] != main[(p - 1) * ps..p * ps])
            .expect("a changed page");
        let mut bad = main.clone();
        match variant {
            "pre" => bad[(p - 1) * ps..p * ps].copy_from_slice(&pre_main[(p - 1) * ps..p * ps]),
            _ => bad[(p - 1) * ps + 100] ^= 0x5a,
        }
        let m = l.tmp.path().join("adv.main");
        fs::write(&m, &bad).unwrap();
        l.put(&m, None, Some(&fence));
        let o = outcome(&mut l);
        record(&[format!("fence,X-adv,{variant},page={p},{o:?}")]);
        assert!(matches!(o, Outcome::Refused(_)), "{variant}: {o:?}");
    }
}
