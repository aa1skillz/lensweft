//! Round 2, lane R2-B (assumption A8): incremental epoch verification.
//!
//! An incremental start re-verifies in full (hash, header, relational audit) only the
//! segments sealed since the previous start plus a round-robin slice; every other live
//! segment is checked by chain, name and size. These tests pin down exactly when each
//! kind of corruption becomes observable, that the schedule cannot be steered by the
//! advisory cursor, that a failed start stays failed, and that full-history
//! verification (the reference comparator) still sees everything at once.
//! Set F4D_EPOCH_LATENCY_OUT=<csv> to write the detection-latency table.

use lensweft_queue::format5::testkit::forge::*;
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const SEGMENTS: i64 = 12;
/// The production routine start: every live segment hashed in full plus the carried-key
/// binding (Format 5 has no sampled start).
const START: EpochCheck = EpochCheck::Bound;

struct Lab {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
}

/// 12 history segments (one 1-item batch each), then a Bound start so that the
/// cursor covers all of them (steady state: nothing new since the last start).
fn lab() -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    create(&dir, "lab", 50).unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).unwrap();
    let mut lab = Lab {
        _tmp: tmp,
        dir,
        target,
        tid,
        db,
        c,
    };
    for i in 0..SEGMENTS {
        lab.seal(&format!("Q{i:02}"));
    }
    lab.restart(EpochCheck::Bound).unwrap();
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
    fn restart(&mut self, check: EpochCheck) -> Result<EpochReport, DError> {
        self.close();
        self.db = open(&self.dir).unwrap();
        let (c, r) = DCoordinator::start_epoch(&self.dir, &mut self.db, check, None)?;
        self.c = c;
        Ok(r)
    }
    fn close(&mut self) {
        drop(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ));
    }
    fn raw(&self) -> Connection {
        raw_store(&self.dir)
    }
    fn counter(&self) -> i64 {
        self.raw()
            .query_row("SELECT epoch_counter FROM d_state", [], |r| r.get(0))
            .unwrap()
    }
    fn seg_path(&self, seq: i64) -> PathBuf {
        let prefix = format!("-{seq:08}-");
        fs::read_dir(segment_dir(&self.dir))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.file_name().unwrap().to_string_lossy().contains(&prefix))
            .unwrap()
    }
}

/// Bit rot at rest: flip one byte in the last page, same size, same name.
fn bitrot(path: &Path) {
    let mut f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    let len = f.metadata().unwrap().len();
    let at = len - 100;
    let mut b = [0u8; 1];
    f.seek(SeekFrom::Start(at)).unwrap();
    f.read_exact(&mut b).unwrap();
    b[0] ^= 0x5a;
    f.seek(SeekFrom::Start(at)).unwrap();
    f.write_all(&b).unwrap();
    f.sync_all().unwrap();
}

/// Unkeyed consistent forgery of one sealed segment's carried ledger digest, its
/// manifest commitment, its file header and the target summary ("ledger-digest+
/// commitment+header" of R2-A, summary rebuilt). The bound check accepts it; only a
/// relational audit of that segment (or a key or anchor) catches it.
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
fn routine_start_verifies_every_live_segment() {
    let mut lab = lab();
    let before = lab.counter();
    let r = lab.restart(START).unwrap();
    assert_eq!(
        r.segments, SEGMENTS as usize,
        "every live file is listed and sized"
    );
    assert_eq!(
        r.verified, SEGMENTS as usize,
        "every live file is hashed in full"
    );
    assert_eq!(r.size_only, 0);
    assert_eq!(lab.counter(), before + 1);
    assert_eq!(verify_cursor(&lab.raw()).unwrap(), SEGMENTS);
    lab.seal("NEW");
    let r = lab.restart(START).unwrap();
    assert_eq!(r.verified, SEGMENTS as usize + 1);
    assert_eq!(r.size_only, 0);
}

#[test]
fn new_segment_corruption_is_seen_at_the_next_start() {
    let mut lab = lab();
    lab.seal("NEW");
    let seq = SEGMENTS + 1;
    lab.close();
    bitrot(&lab.seg_path(seq));
    let err = lab.restart(START).unwrap_err().to_string();
    assert!(err.contains("content changed"), "{err}");
}

#[test]
fn missing_resized_or_unknown_files_are_seen_at_the_first_start() {
    for case in ["missing", "grown", "unknown"] {
        let mut lab = lab();
        lab.close();
        let p = lab.seg_path(3);
        match case {
            "missing" => fs::remove_file(&p).unwrap(),
            "grown" => {
                let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
                f.write_all(&[0u8; 4096]).unwrap();
            }
            _ => {
                fs::copy(
                    &p,
                    segment_dir(&lab.dir).join("history-00000003-ffff.sqlite"),
                )
                .unwrap();
            }
        }
        let err = lab.restart(START).unwrap_err().to_string();
        assert!(
            err.contains("missing")
                || err.contains("size changed")
                || err.contains("not in the manifest"),
            "{case}: {err}"
        );
    }
}

#[test]
fn carried_key_tampering_is_seen_at_the_first_start() {
    // Carried keys drive decisions: the routine start runs the full key audit,
    // commitments and target ledgers. An unkeyed digest edit (summary rebuilt) of the
    // oldest segment is caught at once.
    let mut lab = lab();
    lab.close();
    let db = lab.raw();
    tamper_keys(
        &db,
        &["d_key_update"],
        "UPDATE d_batch_key SET ledger_sha256=zeroblob(32) WHERE segment_seq=1",
        rusqlite::params![],
    );
    resummarize(&db);
    drop(db);
    let err = lab.restart(START).unwrap_err().to_string();
    assert!(
        err.contains("commitment") || err.contains("carried"),
        "{err}"
    );
}

/// When each at-rest corruption of an already verified segment becomes observable, per
/// segment position, for the routine start (Bound) and the full relational reference.
#[test]
fn old_segment_corruption_detection_per_start_mode() {
    let mut csv =
        String::from("case,segment,bound_first_start,full_relational,full_history,detail\n");
    for case in ["bitrot", "forged-binding"] {
        for seq in 1..=SEGMENTS {
            let mut lab = lab();
            lab.close();
            match case {
                "bitrot" => bitrot(&lab.seg_path(seq)),
                _ => forge_binding(&lab, seq),
            }
            // Reference comparator first: full-history verification, no state change.
            let db = open(&lab.dir).unwrap();
            let counter = lab.counter();
            let full = verify_history_full(&lab.dir, &db)
                .map(|_| ())
                .map_err(|e| e.to_string());
            drop(db);
            assert!(full.is_err(), "{case} {seq}: full verification must detect");
            assert_eq!(lab.counter(), counter, "full verification changes nothing");
            // Bound: bit rot is seen at the first start (every file hashed); the
            // consistent unkeyed forgery is accepted (R2-A finding: it needs the fence
            // key, the anchor or the full relational start).
            let bound_first = start_on_copy(&lab, START).is_err();
            assert_eq!(bound_first, case == "bitrot", "{case} {seq}: bound");
            let detail = lab
                .restart(EpochCheck::FullRelational)
                .expect_err("full relational start must detect")
                .to_string();
            assert!(
                lab.restart(START).is_err(),
                "{case} {seq}: must stay failed"
            );
            csv.push_str(&format!(
                "{case},{seq},{},DETECT,DETECT,\"{}\"\n",
                if bound_first { "DETECT" } else { "ACCEPT" },
                detail.replace('"', "'")
            ));
        }
    }
    if let Ok(out) = std::env::var("F4D_EPOCH_LATENCY_OUT") {
        fs::write(out, &csv).unwrap();
    } else {
        eprintln!("{csv}");
    }
}

/// Start an epoch on a byte copy of the lab's queue directory (the lab is untouched).
fn start_on_copy(lab: &Lab, check: EpochCheck) -> Result<EpochReport, DError> {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("queue");
    fs::create_dir_all(segment_dir(&dir)).unwrap();
    fs::copy(active_path(&lab.dir), active_path(&dir)).unwrap();
    copy_archive(&lab.dir, &dir);
    for e in fs::read_dir(segment_dir(&lab.dir)).unwrap() {
        let e = e.unwrap();
        fs::copy(e.path(), segment_dir(&dir).join(e.file_name())).unwrap();
    }
    let mut db = open(&dir).unwrap();
    DCoordinator::start_epoch(&dir, &mut db, check, None).map(|(_, r)| r)
}

#[test]
fn the_advisory_cursor_cannot_hide_a_segment() {
    // The cursor is advisory: raising it (claiming nothing is new) or clearing it does
    // not change what the routine start verifies.
    let mut lab = lab();
    lab.seal("NEW");
    lab.close();
    bitrot(&lab.seg_path(SEGMENTS + 1));
    lab.raw()
        .execute("UPDATE d_state SET verify_through=1000000", [])
        .unwrap();
    let err = lab.restart(START).unwrap_err().to_string();
    assert!(err.contains("content changed"), "{err}");

    let mut fresh = self::lab();
    fresh.close();
    fresh
        .raw()
        .execute_batch("UPDATE d_state SET verify_through=NULL")
        .unwrap();
    let r = fresh.restart(START).unwrap();
    assert_eq!(r.verified, SEGMENTS as usize);
    assert_eq!(r.size_only, 0);
}

#[test]
fn a_detected_fault_fails_closed_for_every_later_start() {
    let mut lab = lab();
    lab.close();
    let original = fs::read(lab.seg_path(2)).unwrap();
    bitrot(&lab.seg_path(2));
    assert!(lab.restart(START).is_err());
    let counter = lab.counter();
    // Repair is not enough for a cheaper start: the recorded fault blocks it.
    fs::write(lab.seg_path(2), &original).unwrap();
    for check in [START, EpochCheck::HashOnly, START] {
        assert!(
            lab.restart(check).is_err(),
            "{check:?} accepted a store with a recorded fault"
        );
    }
    assert_eq!(lab.counter(), counter, "failed starts change nothing");
    let r = lab.restart(EpochCheck::FullRelational).unwrap();
    assert!(r.fault_cleared);
    assert!(!fault_marker(&lab.dir).exists());
    lab.restart(START).unwrap();
}

#[test]
fn full_history_verification_is_read_only_and_complete() {
    let lab = lab();
    let r = verify_history_full(&lab.dir, &lab.db).unwrap();
    assert_eq!(r.segments, SEGMENTS as usize);
    assert_eq!(r.verified, SEGMENTS as usize);
    assert_eq!(r.size_only, 0);
    assert!(r.relational_us > 0);
    // It does not start an epoch or move the cursor.
    let db = lab.raw();
    let cursor: i64 = db
        .query_row("SELECT verify_through FROM d_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(cursor, SEGMENTS);
}
