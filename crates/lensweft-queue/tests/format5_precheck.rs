//! Round 3, R3-1 (E1): two-phase epoch start on a consistent snapshot.
//!
//! Phase 1 audits history relationally on a snapshot without the write lock; phase 2 is
//! the epoch transaction. These tests pin down that phase 2 with `Rehash` accepts and
//! rejects exactly what a `FullRelational` start accepts and rejects, whatever happens
//! between the two phases, and that `Stamp` falls back to a full check whenever a file's
//! identity changed.

use lensweft_queue::format5::testkit::forge::*;
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const SEGMENTS: i64 = 8;
const BINDS: [PrecheckBind; 2] = [PrecheckBind::Rehash, PrecheckBind::Stamp];
const SOURCES: [PrecheckSource; 2] = [PrecheckSource::Live, PrecheckSource::Copy];

struct Lab {
    tmp: tempfile::TempDir,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
    anchor: Option<Anchor>,
}

fn lab(anchored: bool) -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    create(&dir, "lab", 50).unwrap();
    let anchor = anchored.then(|| Anchor {
        path: root.join("anchor.json"),
    });
    let mut db = open(&dir).unwrap();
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
    for i in 0..SEGMENTS {
        lab.seal(&format!("Q{i:02}"));
    }
    lab.restart_full().unwrap();
    lab
}

impl Lab {
    fn seal(&mut self, q: &str) {
        let b = OwnedBatch::new(q, &self.tid, q, rows(&format!("{q}-"), 1, "1.00"));
        let out = b
            .with(|b| self.c.admit_batch(&mut self.db, &self.target, b))
            .unwrap();
        assert!(matches!(out, BatchOutcome::Admitted(_)));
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
    fn integrity(&self) -> Integrity {
        Integrity {
            anchor: self.anchor.clone(),
            ..Integrity::default()
        }
    }
    fn reopen(&mut self) {
        close_store(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ))
        .unwrap();
        self.db = open(&self.dir).unwrap();
    }
    fn restart_full(&mut self) -> Result<EpochReport, DError> {
        self.reopen();
        let integrity = self.integrity();
        let (c, r) = DCoordinator::start_epoch_with(
            &self.dir,
            &mut self.db,
            EpochCheck::FullRelational,
            integrity,
        )?;
        self.c = c;
        Ok(r)
    }
    fn precheck(&self, source: PrecheckSource) -> Precheck {
        precheck_epoch(&self.dir, &self.db, source).unwrap()
    }
    fn phase2(&mut self, pre: &Precheck, bind: PrecheckBind) -> Result<EpochReport, DError> {
        let integrity = self.integrity();
        let (c, r) =
            DCoordinator::start_epoch_prechecked(&self.dir, &mut self.db, pre, bind, integrity)?;
        self.c = c;
        Ok(r)
    }
    fn raw(&self) -> Connection {
        raw_store(&self.dir)
    }
    fn seg_path(&self, seq: i64) -> PathBuf {
        let prefix = format!("-{seq:08}-");
        fs::read_dir(segment_dir(&self.dir))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.file_name().unwrap().to_string_lossy().contains(&prefix))
            .unwrap()
    }
    fn last_seq(&self) -> i64 {
        self.raw()
            .query_row("SELECT max(seq) FROM d_segment", [], |r| r.get(0))
            .unwrap()
    }
}

fn bitrot(path: &Path) {
    let mut f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    let at = f.metadata().unwrap().len() - 100;
    let mut b = [0u8; 1];
    f.seek(SeekFrom::Start(at)).unwrap();
    f.read_exact(&mut b).unwrap();
    b[0] ^= 0x5a;
    f.seek(SeekFrom::Start(at)).unwrap();
    f.write_all(&b).unwrap();
    f.sync_all().unwrap();
}

/// Consistent unkeyed forgery of one sealed segment (ledger digest, commitment, header,
/// chain): passes Bound, caught only by a relational audit of that segment.
fn forge_binding(lab: &Lab, seq: i64) {
    let db = lab.raw();
    let q: String = db
        .query_row(
            &karch::kq(&db, "SELECT queue_id FROM d_batch_key WHERE segment_seq=?1").unwrap(),
            [seq],
            |r| r.get(0),
        )
        .unwrap();
    tamper_keys(
        &db,
        &["d_key_update"],
        "UPDATE d_batch_key SET ledger_sha256=zeroblob(32) WHERE queue_id=?1",
        rusqlite::params![&q],
    );
    let c = recommit(&db, seq);
    rewrite_segment(&lab.dir, &db, seq, |_| {}, |_, _| c.to_vec());
    rechain(&db);
    resummarize(&db);
}

#[test]
fn clean_store_two_phase_matches_full_relational() {
    for source in SOURCES {
        for bind in BINDS {
            let mut lab = lab(true);
            let pre = lab.precheck(source);
            assert_eq!(pre.through, SEGMENTS);
            assert_eq!(pre.files.len(), SEGMENTS as usize);
            lab.reopen();
            let r = lab.phase2(&pre, bind).unwrap();
            assert_eq!(r.prechecked, SEGMENTS as usize, "{source:?} {bind:?}");
            assert_eq!(r.precheck_rejected, 0);
            assert!(!r.precheck_discarded);
            assert_eq!(r.segments, SEGMENTS as usize);
            // The ordinary full start still agrees afterwards.
            lab.restart_full().unwrap();
        }
    }
}

#[test]
fn bitrot_between_phases_is_detected_by_both_bindings() {
    for bind in BINDS {
        let mut lab = lab(false);
        let pre = lab.precheck(PrecheckSource::Copy);
        bitrot(&lab.seg_path(3));
        lab.reopen();
        let e = lab.phase2(&pre, bind).unwrap_err();
        assert!(e.to_string().contains("content changed"), "{bind:?}: {e}");
        // A FullRelational start sees the same fault.
        assert!(lab.restart_full().is_err());
    }
}

#[test]
fn consistent_forgery_between_phases_discards_the_precheck() {
    for bind in BINDS {
        let mut lab = lab(false);
        let pre = lab.precheck(PrecheckSource::Live);
        forge_binding(&lab, 2);
        lab.reopen();
        // Chain heads changed below `through`: nothing from phase 1 is used and the
        // relational audit of segment 2 runs in phase 2.
        let e = lab.phase2(&pre, bind).unwrap_err();
        assert!(e.to_string().contains("segment 2"), "{bind:?}: {e}");
        assert!(lab.restart_full().is_err());
    }
}

#[test]
fn forgery_before_phase_one_fails_phase_one() {
    let lab = lab(false);
    forge_binding(&lab, 5);
    for source in SOURCES {
        let e = precheck_epoch(&lab.dir, &lab.db, source).unwrap_err();
        assert!(e.to_string().contains("segment 5"), "{source:?}: {e}");
    }
}

#[test]
fn carried_key_edit_between_phases_is_detected() {
    for bind in BINDS {
        let mut lab = lab(false);
        let pre = lab.precheck(PrecheckSource::Copy);
        let db = lab.raw();
        tamper_keys(
            &db,
            &["d_key_update"],
            "UPDATE d_batch_key SET request_sha256=zeroblob(32) WHERE segment_seq=4",
            rusqlite::params![],
        );
        drop(db);
        lab.reopen();
        assert!(lab.phase2(&pre, bind).is_err(), "{bind:?}");
        assert!(lab.restart_full().is_err());
    }
}

#[test]
fn delta_sealed_between_phases_is_verified_in_full() {
    for bind in BINDS {
        let mut lab = lab(false);
        let pre = lab.precheck(PrecheckSource::Copy);
        lab.seal("NEW1");
        lab.seal("NEW2");
        let r = lab.phase2(&pre, bind).unwrap();
        assert_eq!(r.prechecked, SEGMENTS as usize);
        assert_eq!(r.segments, SEGMENTS as usize + 2);
        // A forged segment sealed after the snapshot keeps the prefix but fails phase 2.
        let pre = lab.precheck(PrecheckSource::Copy);
        lab.seal("NEW3");
        let seq = lab.last_seq();
        forge_binding(&lab, seq);
        lab.reopen();
        let e = lab.phase2(&pre, bind).unwrap_err();
        assert!(e.to_string().contains(&format!("segment {seq}")), "{e}");
    }
}

#[test]
fn stamp_change_falls_back_to_a_full_check() {
    let mut lab = lab(false);
    let pre = lab.precheck(PrecheckSource::Live);
    // Same bytes, new file identity (copy over itself through a temporary name).
    let p = lab.seg_path(6);
    let tmp = p.with_extension("copy");
    fs::copy(&p, &tmp).unwrap();
    fs::rename(&tmp, &p).unwrap();
    lab.reopen();
    let r = lab.phase2(&pre, PrecheckBind::Stamp).unwrap();
    assert_eq!(r.precheck_rejected, 1);
    assert_eq!(r.prechecked, SEGMENTS as usize - 1);
}

#[test]
fn rollback_between_phases_is_caught_by_the_anchor() {
    let mut lab = lab(true);
    let old = lab.tmp.path().join("old-active.sqlite");
    // The store as it was before two more seals, copied while closed.
    close_store(std::mem::replace(
        &mut lab.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    fs::copy(active_path(&lab.dir), &old).unwrap();
    lab.db = open(&lab.dir).unwrap();
    lab.restart_full().unwrap();
    lab.seal("R1");
    lab.seal("R2");
    lab.restart_full().unwrap();
    let pre = lab.precheck(PrecheckSource::Copy);
    // Unauthorized rollback of the active store between the phases.
    close_store(std::mem::replace(
        &mut lab.db,
        Connection::open_in_memory().unwrap(),
    ))
    .unwrap();
    fs::copy(&old, active_path(&lab.dir)).unwrap();
    // ... together with the segment files it does not know (a whole-directory rollback),
    // so only the external anchor can tell.
    let old_max: i64 = Connection::open(&old)
        .unwrap()
        .query_row("SELECT max(seq) FROM d_segment", [], |r| r.get(0))
        .unwrap();
    for seq in old_max + 1..=old_max + 2 {
        fs::remove_file(lab.seg_path(seq)).unwrap();
    }
    lab.db = open(&lab.dir).unwrap();
    for bind in BINDS {
        let e = lab.phase2(&pre, bind).unwrap_err();
        assert!(
            matches!(e, DError::RollbackSuspected(ref m) if m.contains("anchor")),
            "{bind:?}: {e:?}"
        );
    }
}
