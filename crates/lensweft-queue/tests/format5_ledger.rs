//! Round 2, lane R2-C (A9): cumulative sealed ledger per target.
//!
//! The packed summary must give the bit-exact v1 root (scan of carried keys), stay
//! atomic with the seal, survive interrupted seals, and fail closed when forged.
//! Every suite in this crate runs with `LedgerMode::Check` by default, so each
//! admission there also compares the two roots. Set F4D_LEDGER_MATRIX_OUT=<csv> to
//! write the forgery matrix.

use lensweft_queue::format5::testkit::forge::*;
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

struct Lab {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    targets: Vec<(PathBuf, String)>,
    db: Connection,
    c: DCoordinator,
}

fn lab(cap: i64, targets: usize) -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let targets = (0..targets)
        .map(|i| {
            let p = root.join(format!("target{i}.sqlite"));
            let id = make_target(&p);
            (p, id)
        })
        .collect();
    let dir = root.join("queue");
    // Round 3: A9 is opt-in; this suite always creates the table.
    create_with(
        &dir,
        "lab",
        cap,
        CreateOptions {
            ledger_summary: true,
            ..CreateOptions::from_env()
        },
    )
    .unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).unwrap();
    Lab {
        _tmp: tmp,
        dir,
        targets,
        db,
        c,
    }
}

impl Lab {
    fn admit(&mut self, q: &str, t: usize, n: usize) -> Result<BatchOutcome, AdmissionError> {
        let (path, id) = self.targets[t].clone();
        let b = OwnedBatch::new(q, &id, q, rows(&format!("{q}-"), n, "1.00"));
        b.with(|b| self.c.admit_batch(&mut self.db, &path, b))
    }
    fn finish(&mut self, q: &str, t: usize, items: usize) {
        let path = self.targets[t].0.clone();
        for _ in 0..items {
            let claim = self
                .c
                .claim_next(&mut self.db, q, "w", 600_000)
                .unwrap()
                .expect("claimable");
            self.c
                .prepare_employee_save(&mut self.db, &claim.lease, &path)
                .unwrap()
                .dispatch(&self.c, &mut self.db, &path)
                .unwrap();
            assert!(matches!(
                self.c
                    .verify_employee_save(&mut self.db, &claim.lease, &path)
                    .unwrap(),
                SaveOutcome::Verified { .. }
            ));
        }
    }
    /// Scan root == summary root == observed root for every target.
    fn check_all(&self, when: &str) {
        for (path, id) in &self.targets {
            let scan = expected_ledger(&self.db, id).unwrap();
            let summary = expected_ledger_summary(&self.db, id).unwrap();
            assert_eq!(scan, summary, "{when}: {id}");
            assert_eq!(observe(path, id), Some(scan), "{when}: observe {id}");
        }
        verify_target_ledgers(&self.db).unwrap();
    }
    fn summary(&self, t: usize) -> Option<(i64, i64)> {
        self.db
            .query_row(
                "SELECT batches, items FROM d_target_ledger WHERE target_file_id=?1",
                [&self.targets[t].1],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()
    }
    fn restart(&mut self, check: EpochCheck) -> Result<EpochReport, DError> {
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
}

#[test]
fn summary_equals_scan_through_out_of_order_seals() {
    let mut l = lab(1000, 2);
    for (q, t, n) in [
        ("A1", 0, 3),
        ("A2", 1, 2),
        ("A3", 0, 2),
        ("A4", 0, 1),
        ("A5", 1, 1),
    ] {
        assert!(matches!(
            l.admit(q, t, n).unwrap(),
            BatchOutcome::Admitted(_)
        ));
    }
    l.check_all("admitted");
    // Out of order: A3 and A2 complete while A1 is still open.
    l.finish("A3", 0, 2);
    l.finish("A2", 1, 2);
    l.check_all("A3, A2 verified");
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    l.check_all("A3, A2 sealed");
    assert_eq!(l.summary(0), Some((1, 2)));
    assert_eq!(l.summary(1), Some((1, 2)));
    // A1 seals later and lands before A3 in bucket order (merge into the middle).
    l.finish("A1", 0, 3);
    l.finish("A5", 1, 1);
    l.check_all("A1, A5 verified");
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    l.check_all("A1, A5 sealed");
    assert_eq!(l.summary(0), Some((2, 5)));
    assert_eq!(l.summary(1), Some((2, 3)));
    l.finish("A4", 0, 1);
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    l.check_all("all sealed");
    assert_eq!(l.summary(0), Some((3, 6)));
    // Admission in each mode on a target with sealed history and on one with active work.
    for (i, mode) in [LedgerMode::Scan, LedgerMode::Summary, LedgerMode::Check]
        .into_iter()
        .enumerate()
    {
        l.c.set_ledger_mode(mode).unwrap();
        let q = format!("N{i}");
        assert!(
            matches!(l.admit(&q, 0, 1).unwrap(), BatchOutcome::Admitted(_)),
            "{mode:?}"
        );
        l.finish(&q, 0, 1);
        l.check_all(&format!("{mode:?} admission"));
    }
    l.restart(EpochCheck::Bound).unwrap();
    l.restart(EpochCheck::FullRelational).unwrap();
}

#[test]
fn snapshot_races_hold_the_same_in_summary_mode() {
    let mut l = lab(1000, 1);
    l.c.set_ledger_mode(LedgerMode::Summary).unwrap();
    let _ = l.admit("A", 0, 3).unwrap();
    l.finish("A", 0, 3);
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    let _ = l.admit("B", 0, 2).unwrap();
    let path = l.targets[0].0.clone();
    let claim =
        l.c.claim_next(&mut l.db, "B", "w", 600_000)
            .unwrap()
            .unwrap();
    l.c.prepare_employee_save(&mut l.db, &claim.lease, &path)
        .unwrap()
        .dispatch(&l.c, &mut l.db, &path)
        .unwrap();
    // Target already changed, save not verified yet: unresolved, never admitted.
    assert_eq!(l.admit("C", 0, 1).unwrap(), BatchOutcome::HoldUnresolved);
    l.c.verify_employee_save(&mut l.db, &claim.lease, &path)
        .unwrap();
    assert!(matches!(
        l.admit("C", 0, 1).unwrap(),
        BatchOutcome::Admitted(_)
    ));
    // A record written outside the queue (attributed to a sealed batch or not).
    for op in [Some(r#"["A","A-00000001"]"#), None] {
        let t = Connection::open(&path).unwrap();
        t.execute("INSERT INTO records(business_key,payload,receipt,operation_id) VALUES('x','[]','r-x',?1)", [op]).unwrap();
        assert_eq!(l.admit("D", 0, 1).unwrap(), BatchOutcome::HoldIncomplete);
        t.execute("DELETE FROM records WHERE receipt='r-x'", [])
            .unwrap();
    }
    assert!(matches!(
        l.admit("D", 0, 1).unwrap(),
        BatchOutcome::Admitted(_)
    ));
}

#[test]
fn duplicate_seal_is_refused_atomically() {
    let mut l = lab(1000, 1);
    let _ = l.admit("P", 0, 1).unwrap();
    l.finish("P", 0, 1);
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    let _ = l.admit("A", 0, 2).unwrap();
    l.finish("A", 0, 2);
    // Plant A in P's summary (as if A had been sealed already), keeping the run sorted.
    let t0 = l.targets[0].1.clone();
    let digest: [u8; 32] = Sha256::digest(b"planted").into();
    edit_packed(&l.db, &t0, |p, b, i| {
        let mut planted = Vec::new();
        pack_entry(&mut planted, "A", 2, &digest);
        planted.extend_from_slice(p);
        *p = planted;
        *b += 1;
        *i += 2;
    });
    let before = l.summary(0);
    let err = l.c.rotate(&mut l.db, 1000, Fault::None).unwrap_err();
    assert!(err.to_string().contains("bucket A sealed twice"), "{err}");
    // Nothing of the seal committed: A still active, one manifest row, summary unchanged.
    let (state, rows): (String, i64) =
        l.db.query_row(
            &karch::kq(&l.db, "SELECT (SELECT state FROM d_batch_key WHERE queue_id='A'), (SELECT count(*) FROM d_segment)").unwrap(),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((state.as_str(), rows), ("active", 1));
    assert_eq!(l.summary(0), before);
    // The planted entry has no sealed carried key behind it: the bound epoch refuses
    // (and removes the rotation's orphaned segment file only once it can start).
    let e = l.restart(EpochCheck::Bound).unwrap_err();
    eprintln!("duplicate seal refused: {err}; bound epoch: {e}");
    assert!(
        e.to_string().contains("differs from the carried keys"),
        "{e}"
    );
}

fn crash_child(dir: &Path, fault: &str) {
    let status = run_crash_child(dir, fault);
    assert!(
        !status.success() && status.code() != Some(3),
        "{fault}: fault point not reached ({status:?})"
    );
}

#[test]
fn interrupted_seal_keeps_summary_and_seal_together() {
    for fault in [
        Fault::AfterTempWrite,
        Fault::AfterRename,
        Fault::BeforeCommit,
        Fault::AfterCommit,
    ] {
        let mut l = lab(1000, 1);
        let _ = l.admit("P", 0, 2).unwrap();
        l.finish("P", 0, 2);
        l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
        let _ = l.admit("A", 0, 3).unwrap();
        l.finish("A", 0, 3);
        if fault == Fault::BeforeCommit {
            l.close();
            crash_child(&l.dir, "rotate-before-commit");
        } else {
            assert!(l.c.rotate(&mut l.db, 1000, fault).is_err(), "{fault:?}");
        }
        l.restart(EpochCheck::Bound).unwrap();
        let sealed = fault == Fault::AfterCommit;
        assert_eq!(
            l.summary(0),
            Some(if sealed { (2, 5) } else { (1, 2) }),
            "{fault:?}"
        );
        l.check_all(&format!("{fault:?} recovered"));
        if !sealed {
            l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
        }
        assert_eq!(l.summary(0), Some((2, 5)), "{fault:?} retried");
        l.check_all(&format!("{fault:?} retried"));
        l.restart(EpochCheck::FullRelational).unwrap();
    }
}

// ------------------------------------------------------------ forged summaries

const PROBES: [&str; 6] = [
    "admit-summary",
    "admit-scan",
    "admit-check",
    "epoch-v1-hash",
    "epoch-r2-bound",
    "epoch-full-relational",
];

/// Expected verdict per probe: A = accepted, D = detected (fails closed as an
/// integrity fault), H = held.
const FORGERIES: [(&str, &str); 9] = [
    ("none", "AAAAAA"),
    // Packed bytes edited (packed digest recomputed): only consumers of the summary
    // see it; scan-mode admission and the v1 hash epoch do not read the summary.
    ("summary-digest-flip", "DADADD"),
    ("summary-entry-dropped", "DADADD"),
    ("summary-row-deleted", "DADADD"),
    ("summary-duplicate-entry", "DADADD"),
    // Changes that do not alter any root on the admitted target: epoch only.
    ("summary-spurious-target", "AAAADD"),
    ("summary-through-regressed", "AAAADD"),
    // Carried digest and summary forged consistently, target untouched: the root no
    // longer matches the target, and the mismatch path finds the broken commitment.
    ("summary+keys", "DDDADD"),
    // Target record rewritten and carried digest + summary forged to match it: every
    // admission accepts (the queue is internally consistent with the tampered target);
    // the bound epoch catches the carried keys against the manifest commitment.
    ("summary+keys+target", "AAAADD"),
];

/// Two sealed batches on target 0 (A, B, separate segments), one on target 1 (C), and
/// one verified-but-active batch E on target 0 (exercises the merge path).
fn forgery_lab() -> Lab {
    let mut l = lab(1000, 2);
    for (q, t, n) in [("A", 0, 2), ("B", 0, 2)] {
        let _ = l.admit(q, t, n).unwrap();
        l.finish(q, t, n);
        l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    }
    let _ = l.admit("C", 1, 1).unwrap();
    l.finish("C", 1, 1);
    l.c.rotate(&mut l.db, 1000, Fault::None).unwrap().unwrap();
    let _ = l.admit("E", 0, 1).unwrap();
    l.finish("E", 0, 1);
    l.check_all("forgery lab");
    l.close();
    l
}

const SUMMARY_TRIGGERS: [&str; 2] = ["d_target_ledger_keep", "d_target_ledger_forward"];

fn edit_packed(db: &Connection, target: &str, f: impl FnOnce(&mut Vec<u8>, &mut i64, &mut i64)) {
    let (mut packed, mut b, mut i): (Vec<u8>, i64, i64) = db
        .query_row(
            "SELECT packed, batches, items FROM d_target_ledger WHERE target_file_id=?1",
            [target],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    f(&mut packed, &mut b, &mut i);
    let sha: [u8; 32] = Sha256::digest(&packed).into();
    unlocked(db, &SUMMARY_TRIGGERS, |db| {
        db.execute(
            "UPDATE d_target_ledger SET packed=?2, packed_sha256=?3, batches=?4, items=?5 WHERE target_file_id=?1",
            params![target, packed, sha.to_vec(), b, i],
        )
        .unwrap();
    });
}

/// Per-bucket ledger digest of target records (same encoding as the lab's ledger).
fn bucket_digest(target: &Path, bucket: &str) -> (i64, [u8; 32]) {
    let t = Connection::open(target).unwrap();
    let mut h = Sha256::new();
    let mut n = 0;
    let mut stmt = t
        .prepare("SELECT id,business_key,payload,receipt,operation_id FROM records ORDER BY id")
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    while let Some(r) = rows.next().unwrap() {
        let op: Option<String> = r.get(4).unwrap();
        if bucket_of(op.as_deref()) != bucket {
            continue;
        }
        n += 1;
        h.update(r.get::<_, i64>(0).unwrap().to_be_bytes());
        for v in [
            r.get::<_, String>(1).unwrap(),
            r.get::<_, String>(2).unwrap(),
            r.get::<_, String>(3).unwrap(),
            op.unwrap_or_default(),
        ] {
            h.update((v.len() as u64).to_be_bytes());
            h.update(v.as_bytes());
        }
    }
    (n, h.finalize().into())
}

fn forge(l: &Lab, case: &str) {
    let db = l.raw();
    let t0 = l.targets[0].1.clone();
    match case {
        "none" => {}
        "summary-digest-flip" => edit_packed(&db, &t0, |p, _, _| {
            let last = p.len() - 1;
            p[last] ^= 1;
        }),
        "summary-entry-dropped" => edit_packed(&db, &t0, |p, b, i| {
            // Entries are A then B; drop B (the second entry).
            let len = u64::from_be_bytes(p[0..8].try_into().unwrap()) as usize;
            let first = 8 + len + 8 + 32;
            let n = i64::from_be_bytes(p[first + 8 + 1..first + 8 + 1 + 8].try_into().unwrap());
            p.truncate(first);
            *b -= 1;
            *i -= n;
        }),
        "summary-row-deleted" => unlocked(&db, &SUMMARY_TRIGGERS, |db| {
            db.execute("DELETE FROM d_target_ledger WHERE target_file_id=?1", [&t0])
                .unwrap();
        }),
        "summary-duplicate-entry" => edit_packed(&db, &t0, |p, b, i| {
            let len = u64::from_be_bytes(p[0..8].try_into().unwrap()) as usize;
            let first = p[..8 + len + 8 + 32].to_vec();
            p.extend_from_slice(&first);
            *b += 1;
            *i += 2;
        }),
        "summary-spurious-target" => {
            let mut packed = Vec::new();
            pack_entry(&mut packed, "ghost", 1, &[7; 32]);
            let sha: [u8; 32] = Sha256::digest(&packed).into();
            db.execute(
                "INSERT INTO d_target_ledger VALUES ('ghost-target',1,1,1,?1,?2)",
                params![packed, sha.to_vec()],
            )
            .unwrap();
        }
        "summary-through-regressed" => unlocked(&db, &SUMMARY_TRIGGERS, |db| {
            db.execute(
                "UPDATE d_target_ledger SET through_seq=1 WHERE target_file_id=?1",
                [&t0],
            )
            .unwrap();
        }),
        "summary+keys" | "summary+keys+target" => {
            let (n, d) = if case == "summary+keys+target" {
                let t = Connection::open(&l.targets[0].0).unwrap();
                t.execute(
                    "UPDATE records SET receipt='forged-receipt' WHERE id=(SELECT min(id) FROM records WHERE operation_id LIKE '[\"A\"%')",
                    [],
                )
                .unwrap();
                bucket_digest(&l.targets[0].0, "A")
            } else {
                (2, [9u8; 32])
            };
            tamper_keys(
                &db,
                &["d_key_update"],
                "UPDATE d_batch_key SET ledger_count=?1, ledger_sha256=?2 WHERE queue_id='A'",
                params![n, d.to_vec()],
            );
            resummarize(&db);
        }
        other => panic!("unknown forgery {other}"),
    }
}

fn probe(l: &mut Lab, p: &str) -> char {
    l.restart(EpochCheck::HashOnly).unwrap();
    let mode = match p {
        "admit-summary" => Some(LedgerMode::Summary),
        "admit-scan" => Some(LedgerMode::Scan),
        "admit-check" => Some(LedgerMode::Check),
        _ => None,
    };
    if let Some(mode) = mode {
        l.c.set_ledger_mode(mode).unwrap();
        return match l.admit("N", 0, 1) {
            Ok(BatchOutcome::Admitted(_)) => 'A',
            Ok(_) => 'H',
            Err(AdmissionError::Coordinator(ClaimError::IncompleteHistory)) => 'D',
            Err(e) => panic!("{p}: {e}"),
        };
    }
    let check = match p {
        "epoch-v1-hash" => EpochCheck::HashOnly,
        "epoch-r2-bound" => EpochCheck::Bound,
        _ => EpochCheck::FullRelational,
    };
    match l.restart(check) {
        Ok(_) => 'A',
        Err(DError::SegmentIntegrity(_)) => 'D',
        Err(e) => panic!("{p}: {e}"),
    }
}

#[test]
fn forged_summary_matrix() {
    let mut csv = String::from("case,probe,expected,got\n");
    let mut errors = Vec::new();
    for (case, expected) in FORGERIES {
        let mut got = String::new();
        for p in PROBES {
            let mut l = forgery_lab();
            forge(&l, case);
            got.push(probe(&mut l, p));
        }
        for (i, p) in PROBES.iter().enumerate() {
            csv += &format!("{case},{p},{},{}\n", &expected[i..i + 1], &got[i..i + 1]);
        }
        println!("{case:<28} {got}");
        if got != expected {
            errors.push(format!("{case}: got {got}, expected {expected}"));
        }
    }
    if let Ok(out) = std::env::var("F4D_LEDGER_MATRIX_OUT") {
        fs::write(out, csv).unwrap();
    }
    assert!(errors.is_empty(), "{errors:#?}");
}

/// Round 3: a store created without the A9 table runs the v1 scan, refuses the
/// summary modes, has no table and an epoch has nothing extra to compare.
#[test]
fn store_without_a9_table_runs_scan_only() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("queue");
    create_with(&dir, "lab", 10, CreateOptions::default()).unwrap();
    let mut db = open(&dir).unwrap();
    let (mut c, _) = DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).unwrap();
    assert!(!c.ledger_table());
    assert_eq!(c.ledger_mode(), LedgerMode::Scan);
    assert!(c.set_ledger_mode(LedgerMode::Summary).is_err());
    assert!(c.set_ledger_mode(LedgerMode::Check).is_err());
    c.set_ledger_mode(LedgerMode::Scan).unwrap();
    let has: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='d_target_ledger')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!has);
    // Adding the table by hand breaks the exact-catalog guard.
    db.execute_batch("CREATE TABLE d_target_ledger (x)")
        .unwrap();
    assert!(DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).is_err());
}

/// Crash-injection child entry (re-executed by `run_crash_child`; a no-op otherwise).
#[test]
fn format5_crash_child() {
    crash_child_entry();
}
