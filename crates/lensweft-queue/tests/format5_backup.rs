//! Round 3, R3-1 (E2): crash-safe backup, quarantined restore and rollback detection,
//! under both rollback-journal (DELETE) and WAL stores.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MODES: [&str; 2] = ["delete", "wal"];

struct Lab {
    tmp: tempfile::TempDir,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
    anchor: Option<Anchor>,
}

fn lab(journal: &str, anchored: bool) -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    // Create the store in the requested mode whatever the caller's environment says (the
    // seal runs this suite again under the candidate profile, F4D_JOURNAL=wal), then put the
    // caller's value back so later tests in this binary keep the profile.
    let prev = std::env::var("F4D_JOURNAL").ok();
    std::env::set_var("F4D_JOURNAL", journal);
    create(&dir, "lab", 50).unwrap();
    match prev {
        Some(v) => std::env::set_var("F4D_JOURNAL", v),
        None => std::env::remove_var("F4D_JOURNAL"),
    }
    let anchor = anchored.then(|| Anchor {
        path: root.join("anchor.json"),
    });
    let mut db = open(&dir).unwrap();
    let mode: String = db
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, journal);
    let (c, _) =
        DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, anchor.as_ref()).unwrap();
    let mut lab = Lab {
        tmp,
        dir,
        target,
        tid,
        db,
        c,
        anchor,
    };
    for i in 0..5 {
        lab.seal(&format!("Q{i:02}"));
    }
    // Some pending work stays in the active store.
    lab.admit("P00", 3);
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
    fn close(&mut self) {
        drop(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ));
    }
    fn restart(&mut self) -> Result<EpochReport, DError> {
        self.close();
        self.db = open(&self.dir)?;
        let integrity = Integrity {
            anchor: self.anchor.clone(),
            ..Integrity::default()
        };
        let (c, r) = DCoordinator::start_epoch_with(
            &self.dir,
            &mut self.db,
            EpochCheck::FullRelational,
            integrity,
        )?;
        self.c = c;
        Ok(r)
    }
    fn backup(&self, name: &str) -> (PathBuf, BackupReport) {
        let dest = self.tmp.path().join(name);
        let r = backup_store(&self.dir, &self.db, &dest, true, BackupFault::None).unwrap();
        (dest, r)
    }
    /// Put `from` where the live queue directory is (the live one is moved aside).
    fn swap_in(&mut self, from: &Path) {
        self.close();
        let aside = self.tmp.path().join(format!(
            "aside-{}",
            fs::read_dir(self.tmp.path()).unwrap().count()
        ));
        fs::rename(&self.dir, aside).unwrap();
        fs::rename(from, &self.dir).unwrap();
    }
}

fn flip(path: &Path, from_end: u64) {
    let mut f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    let at = f.metadata().unwrap().len() - from_end;
    let mut b = [0u8; 1];
    f.seek(SeekFrom::Start(at)).unwrap();
    f.read_exact(&mut b).unwrap();
    b[0] ^= 0x5a;
    f.seek(SeekFrom::Start(at)).unwrap();
    f.write_all(&b).unwrap();
}

fn header(path: &Path) -> [u8; 2] {
    let mut h = [0u8; 100];
    fs::File::open(path).unwrap().read_exact(&mut h).unwrap();
    [h[18], h[19]]
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(segment_dir(dir))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

#[test]
fn backup_and_restore_round_trip_in_both_journal_modes() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    for mode in MODES {
        let lab = lab(mode, false);
        let (b, r) = lab.backup("bk");
        assert_eq!(r.attempts, 1);
        assert_eq!(r.segments, 5);
        assert_eq!(
            header(&active_path(&b)),
            [1, 1],
            "{mode}: backup is a standalone snapshot"
        );
        assert_eq!(names(&b), names(&lab.dir));
        let state = read_backup(&b).unwrap();
        assert_eq!(state.journal, mode);
        let dest = lab.tmp.path().join("restored");
        let (s2, _) = restore_store(&b, &dest, RestoreFault::None).unwrap();
        assert_eq!(s2, state);
        assert_eq!(names(&dest), names(&lab.dir));
        let mut db = open(&dest).unwrap();
        let m: String = db
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(m, mode, "journal mode carried over");
        assert!(restore_quarantined(&db).unwrap());
        let (c, _) =
            DCoordinator::start_epoch(&dest, &mut db, EpochCheck::FullRelational, None).unwrap();
        // The restore barrier holds across epoch starts: nothing pending can be claimed.
        let e = c.claim_next(&mut db, "P00", "w", 60_000);
        assert!(
            matches!(e, Err(ClaimError::RestoreQuarantined)),
            "{mode}: {:?}",
            e.err()
        );
        drop(c);
        drop(db);
        let mut db = open(&dest).unwrap();
        let (_c, _) =
            DCoordinator::start_epoch(&dest, &mut db, EpochCheck::FullRelational, None).unwrap();
        assert!(
            restore_quarantined(&db).unwrap(),
            "{mode}: barrier survives restarts"
        );
    }
}

#[test]
fn unauthorized_restore_is_refused_by_the_anchor() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    for mode in MODES {
        let mut lab = lab(mode, true);
        let (b, _) = lab.backup("bk");
        lab.seal("L1");
        lab.restart().unwrap();
        let dest = lab.tmp.path().join("restored");
        restore_store(&b, &dest, RestoreFault::None).unwrap();
        lab.swap_in(&dest);
        let e = lab.restart().unwrap_err();
        assert!(matches!(e, DError::RollbackSuspected(_)), "{mode}: {e:?}");
    }
}

#[test]
fn authorized_restore_starts_with_the_barrier_and_clears_the_authorization() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    for mode in MODES {
        let mut lab = lab(mode, true);
        let (b, _) = lab.backup("bk");
        lab.seal("L1");
        lab.restart().unwrap();
        let dest = lab.tmp.path().join("restored");
        let (state, _) = restore_store(&b, &dest, RestoreFault::None).unwrap();
        lab.swap_in(&dest);
        let anchor = lab.anchor.clone().unwrap();
        anchor.authorize_restore(&state.anchor_state()).unwrap();
        lab.restart().unwrap();
        assert!(!anchor.restore_authorized().unwrap(), "{mode}");
        assert!(matches!(
            lab.c.claim_next(&mut lab.db, "P00", "w", 60_000),
            Err(ClaimError::RestoreQuarantined)
        ));
        // Starts again normally; the anchor moved forward from the restored state.
        lab.restart().unwrap();
    }
}

#[test]
fn restore_authorization_never_covers_a_store_without_the_barrier() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    for mode in MODES {
        let mut lab = lab(mode, true);
        let (b, _) = lab.backup("bk");
        let state = read_backup(&b).unwrap();
        lab.seal("L1");
        lab.restart().unwrap();
        // The raw backup put in place by hand, with no restore barrier.
        let raw = lab.tmp.path().join("raw");
        fs::create_dir_all(segment_dir(&raw)).unwrap();
        fs::copy(active_path(&b), active_path(&raw)).unwrap();
        copy_archive(&b, &raw);
        for e in fs::read_dir(segment_dir(&b)).unwrap() {
            let e = e.unwrap();
            fs::copy(e.path(), segment_dir(&raw).join(e.file_name())).unwrap();
        }
        lab.swap_in(&raw);
        lab.anchor
            .as_ref()
            .unwrap()
            .authorize_restore(&state.anchor_state())
            .unwrap();
        let e = lab.restart().unwrap_err();
        assert!(
            matches!(e, DError::RollbackSuspected(ref m) if m.contains("barrier")),
            "{mode}: {e:?}"
        );
    }
}

#[test]
fn damaged_or_padded_backups_are_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let lab = lab("delete", false);
    let (b, _) = lab.backup("bk");
    let restore = |b: &Path, tag: &str| {
        restore_store(b, &lab.tmp.path().join(tag), RestoreFault::None).map(|_| ())
    };
    let copy = |tag: &str| {
        let to = lab.tmp.path().join(tag);
        fs::create_dir_all(segment_dir(&to)).unwrap();
        for e in fs::read_dir(&b).unwrap() {
            let e = e.unwrap();
            if e.path().is_file() {
                fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
        for e in fs::read_dir(segment_dir(&b)).unwrap() {
            let e = e.unwrap();
            fs::copy(e.path(), segment_dir(&to).join(e.file_name())).unwrap();
        }
        to
    };
    // Segment bit rot.
    let x = copy("x1");
    let seg = fs::read_dir(segment_dir(&x))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    flip(&seg, 100);
    assert!(restore(&x, "r1").is_err());
    // Active store changed.
    let x = copy("x2");
    flip(&active_path(&x), 10);
    assert!(restore(&x, "r2").is_err());
    // Extra segment, missing segment, sidecar.
    let x = copy("x3");
    fs::write(segment_dir(&x).join("history-99999999-00.sqlite"), b"x").unwrap();
    assert!(restore(&x, "r3").is_err());
    let x = copy("x4");
    fs::remove_file(
        fs::read_dir(segment_dir(&x))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path(),
    )
    .unwrap();
    assert!(restore(&x, "r4").is_err());
    let x = copy("x5");
    fs::write(x.join("active.sqlite-wal"), b"").unwrap();
    assert!(restore(&x, "r5").is_err());
    // The untouched backup still restores, and only into a new directory.
    restore(&b, "ok").unwrap();
    assert!(restore(&b, "ok").is_err());
}

#[test]
fn crash_at_each_backup_and_restore_step_leaves_nothing_published() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let lab = lab("wal", false);
    for f in [
        BackupFault::AfterSnapshot,
        BackupFault::AfterSegments,
        BackupFault::BeforePublish,
    ] {
        let dest = lab.tmp.path().join("bk");
        assert!(backup_store(&lab.dir, &lab.db, &dest, true, f).is_err());
        assert!(!dest.exists(), "{f:?}");
        assert_eq!(clean_staging(&dest).unwrap(), 1, "{f:?}");
    }
    let (b, _) = lab.backup("bk");
    for f in [RestoreFault::AfterStage, RestoreFault::AfterQuarantine] {
        let dest = lab.tmp.path().join("restored");
        assert!(restore_store(&b, &dest, f).is_err());
        assert!(!dest.exists(), "{f:?}");
        assert_eq!(clean_staging(&dest).unwrap(), 1, "{f:?}");
    }
    restore_store(&b, &lab.tmp.path().join("restored"), RestoreFault::None).unwrap();
}

/// WAL-specific file-level rollbacks. (a) The old main file with the -wal that grew on
/// top of it rebuilds an older committed state, which the anchor refuses. (b) The old
/// main file with a -wal written after a later checkpoint mixes two lineages (outcome
/// recorded, see below). (c) The old main file alone after a checkpoint.
#[test]
fn wal_file_level_rollbacks_against_the_anchor() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut lab = lab("wal", true);
    lab.restart().unwrap();
    lab.close();
    let main = active_path(&lab.dir);
    let wal = PathBuf::from(format!("{}-wal", main.display()));
    let shm = PathBuf::from(format!("{}-shm", main.display()));
    let old_main = lab.tmp.path().join("old-main.sqlite");
    fs::copy(&main, &old_main).unwrap();
    lab.db = open(&lab.dir).unwrap();
    lab.restart().unwrap();
    lab.seal("N1");
    let own_wal = lab.tmp.path().join("own.wal");
    fs::copy(&wal, &own_wal).unwrap();
    let _: (i64, i64, i64) = lab
        .db
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    lab.seal("N2");
    let later_wal = lab.tmp.path().join("later.wal");
    fs::copy(&wal, &later_wal).unwrap();
    lab.close();
    let s1_main = lab.tmp.path().join("s1-main.sqlite");
    if let Ok(d) = std::env::var("F4D_WAL_PROBE") {
        let d = PathBuf::from(d);
        fs::create_dir_all(&d).unwrap();
        for (f, n) in [
            (&old_main, "s0.main"),
            (&later_wal, "later.wal"),
            (&own_wal, "own.wal"),
        ] {
            fs::copy(f, d.join(n)).unwrap();
        }
        fs::copy(&main, d.join("s2.main")).unwrap();
    }
    let _ = s1_main;
    let put = |main_from: &Path, wal_from: Option<&Path>| {
        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(&shm);
        fs::copy(main_from, &main).unwrap();
        if let Some(w) = wal_from {
            fs::copy(w, &wal).unwrap();
        }
    };
    // (b) two lineages.
    put(&old_main, Some(&later_wal));
    let b = lab.restart();
    lab.close();
    // (c) old main alone.
    put(&old_main, None);
    let c = lab.restart();
    lab.close();
    eprintln!("old main + later-lineage wal: {b:?}\nold main alone: {c:?}");
    // Measured, not a guarantee: SQLite does not bind a -wal to the main file's lineage,
    // so the mix opens. Here every page the anchored state lives on came from the later
    // WAL, so the start sees the newest manifest and counter (no anchored rollback); the
    // only stale row was the coordinator epoch token, which the start replaces. A mix can
    // also leave older rows in pages the anchor does not cover (reported as OPEN).
    if let Ok(r) = &b {
        assert_eq!(
            r.segments, 7,
            "an accepted mix must carry the anchored manifest"
        );
    }
    assert!(matches!(c, Err(DError::RollbackSuspected(_))), "{c:?}");
    // (a) old main + its own wal: the state after N1, which the anchor (at N2) still
    // refuses as a rollback.
    put(&old_main, Some(&own_wal));
    let a = lab.restart();
    eprintln!("old main + own wal: {a:?}");
    assert!(matches!(a, Err(DError::RollbackSuspected(_))), "{a:?}");
}
