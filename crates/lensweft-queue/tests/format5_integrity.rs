//! Round 2, lane R2-A: detection matrix. For every tamper case and every detector a
//! fresh fixture is built, tampered and probed once, so each cell says exactly which
//! operation first observes the corruption and how (accepted, held, refused).
//!
//! Fixture (logical queue "lab", active cap 5):
//!   A (2 items) sealed in history segment 1, B (2 items) sealed in segment 2,
//!   C (3 items) active, S (3 items) spooled in spool segment 3.
//!   Snapshots of the active store and of the whole directory are taken after C is
//!   admitted and before S is spooled (for the rollback cases).
//! Set F4D_MATRIX_OUT=<file.csv> to write the matrix.

use lensweft_queue::format5::testkit::forge::*;
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::{params, Connection};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AnchorMode {
    EveryAppend,
    EpochOnly,
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
    integrity: Integrity,
}

fn attestor() -> Attestor {
    Attestor::new("lab-key-1", &[0x5a; 32])
}

fn fixture(logical: &str, attested: bool, mode: AnchorMode) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    fs::create_dir_all(root.join("anchor")).unwrap();
    create(&dir, logical, 5).unwrap();
    let integrity = Integrity {
        anchor: Some(Anchor {
            path: root.join("anchor").join("anchor.json"),
        }),
        anchor_every_append: mode == AnchorMode::EveryAppend,
        attestor: attested.then(attestor),
        ..Integrity::default()
    };
    let mut db = open(&dir).unwrap();
    let (c, _) = DCoordinator::start_epoch_with(
        &dir,
        &mut db,
        EpochCheck::FullRelational,
        integrity.clone(),
    )
    .unwrap();
    let mut fx = Fx {
        _tmp: tmp,
        root,
        dir,
        target,
        tid,
        db,
        c,
        integrity,
    };
    let _ = fx.admit("A", 2).unwrap();
    fx.finish("A", 2);
    fx.c.rotate(&mut fx.db, 1000, Fault::None).unwrap().unwrap();
    let _ = fx.admit("B", 2).unwrap();
    fx.finish("B", 2);
    fx.c.rotate(&mut fx.db, 1000, Fault::None).unwrap().unwrap();
    let _ = fx.admit("C", 3).unwrap();
    fx.close();
    fs::copy(active_path(&fx.dir), fx.root.join("snap-active.sqlite")).unwrap();
    copy_dir(&fx.dir, &fx.root.join("snap-dir"));
    fx.reopen();
    let (out, spooled) = fx.admit("S", 3).unwrap();
    assert!(matches!(out, BatchOutcome::Admitted(_)) && spooled);
    fx.close();
    fx.reopen();
    fx
}

impl Fx {
    fn batch(&self, q: &str, n: usize) -> OwnedBatch {
        OwnedBatch::new(q, &self.tid, q, rows(&format!("{q}-"), n, "1.00"))
    }
    fn admit(&mut self, q: &str, n: usize) -> Result<(BatchOutcome, bool), AdmissionError> {
        let b = self.batch(q, n);
        b.with(|b| self.c.admit_batch_detail(&mut self.db, &self.target, b))
    }
    fn finish(&mut self, q: &str, items: usize) {
        self.try_finish(q, items).unwrap()
    }
    fn try_finish(&mut self, q: &str, items: usize) -> Result<(), String> {
        for _ in 0..items {
            let claim = self
                .c
                .claim_next(&mut self.db, q, "w", 600_000)
                .map_err(|e| format!("claim: {e}"))?
                .ok_or("claim: nothing claimable")?;
            let permit = self
                .c
                .prepare_employee_save(&mut self.db, &claim.lease, &self.target)
                .map_err(|e| format!("prepare: {e}"))?;
            permit
                .dispatch(&self.c, &mut self.db, &self.target)
                .map_err(|e| format!("dispatch: {e}"))?;
            match self
                .c
                .verify_employee_save(&mut self.db, &claim.lease, &self.target)
                .map_err(|e| format!("verify: {e}"))?
            {
                SaveOutcome::Verified { .. } => {}
                other => return Err(format!("verify: {other:?}")),
            }
        }
        Ok(())
    }
    fn close(&mut self) {
        close_store(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ))
        .unwrap();
    }
    fn reopen(&mut self) {
        self.db = open(&self.dir).unwrap();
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

fn replace_dir(from: &Path, to: &Path) {
    fs::remove_dir_all(to).unwrap();
    copy_dir(from, to);
}

const CASES: [&str; 16] = [
    "none",
    "ledger-digest",
    "ledger-digest+commitment",
    "ledger-digest+commitment+header",
    "full-forgery",
    "carried-target",
    "spooled-key",
    "missing-segment",
    "substituted-segment",
    "substituted-segment+recatalogued",
    "segment-swap",
    "catalog-truncate",
    "active-rollback",
    "dir-rollback",
    "ledger-digest+commitment+header/stale-summary",
    "full-forgery/stale-summary",
];

/// Apply a tamper case to a closed fixture. `other` is a sealed segment 1 file of
/// another logical queue built by the same steps.
fn tamper(fx: &mut Fx, case: &str, other: &Path) {
    fx.close();
    let db = fx.raw();
    // Round 2 lane C: the attacker of the R2-A cases also rebuilds the per-target
    // sealed-ledger summaries; the "/stale-summary" variants leave them as they were.
    let (case, stale) = match case.strip_suffix("/stale-summary") {
        Some(c) => (c, true),
        None => (case, false),
    };
    if !stale
        && matches!(
            case,
            "ledger-digest"
                | "ledger-digest+commitment"
                | "ledger-digest+commitment+header"
                | "full-forgery"
                | "carried-target"
        )
    {
        tamper_inner(fx, db, case, other);
        resummarize(&fx.raw());
        return;
    }
    tamper_inner(fx, db, case, other);
}

fn tamper_inner(fx: &mut Fx, db: Connection, case: &str, other: &Path) {
    match case {
        "none" => {}
        "ledger-digest" => {
            tamper_keys(
                &db,
                &["d_key_update"],
                "UPDATE d_batch_key SET ledger_sha256=zeroblob(32) WHERE queue_id='A'",
                params![],
            );
        }
        "ledger-digest+commitment" | "ledger-digest+commitment+header" => {
            tamper_keys(
                &db,
                &["d_key_update"],
                "UPDATE d_batch_key SET ledger_sha256=zeroblob(32) WHERE queue_id='A'",
                params![],
            );
            let c = recommit(&db, 1);
            if case.ends_with("header") {
                rewrite_segment(&fx.dir, &db, 1, |_| {}, |_, _| c.to_vec());
            }
            rechain(&db);
        }
        "full-forgery" => {
            // Change a receipt inside sealed segment 1, carry the matching ledger digest,
            // commit to it in the header and the manifest, re-chain. Self-consistent.
            let dir = fx.dir.clone();
            rewrite_segment(
                &dir,
                &db,
                1,
                |seg| {
                    seg.execute(
                        "UPDATE employee_save_v1 SET receipt='forged-receipt' WHERE item_id=1",
                        [],
                    )
                    .unwrap();
                },
                |seg, active| {
                    let derived = derived_keys(seg, "history").unwrap();
                    let a = derived.iter().find(|k| k.queue_id == "A").unwrap();
                    let (n, d) = a.ledger.clone().unwrap();
                    tamper_keys(active, &["d_key_update"], "UPDATE d_batch_key SET ledger_count=?1, ledger_sha256=?2 WHERE queue_id='A'", params![n, d]);
                    let mut keys = carried_keys(active, 1).unwrap();
                    keys_commitment("lab", 1, "history", &mut keys).to_vec()
                },
            );
            recommit(&db, 1);
            rechain(&db);
        }
        "carried-target" => {
            tamper_keys(
                &db,
                &["d_key_update"],
                "UPDATE d_batch_key SET target_file_id='other-target' WHERE queue_id='A'",
                params![],
            );
        }
        "spooled-key" => {
            tamper_keys(
                &db,
                &["d_key_update"],
                "UPDATE d_batch_key SET period_id='forged-period' WHERE queue_id='S'",
                params![],
            );
        }
        "missing-segment" => fs::remove_file(fx.seg_path(1)).unwrap(),
        "substituted-segment" => fs::copy(other, fx.seg_path(1)).map(|_| ()).unwrap(),
        "substituted-segment+recatalogued" => {
            recatalogue(&fx.dir, &db, 1, other);
            rechain(&db);
        }
        "segment-swap" => {
            let (p1, p2) = (fx.seg_path(1), fx.seg_path(2));
            let a = fs::read(&p1).unwrap();
            fs::write(&p1, fs::read(&p2).unwrap()).unwrap();
            fs::write(&p2, a).unwrap();
        }
        "catalog-truncate" => {
            // Drop the spooled batch S and its manifest row: S is silently lost, the
            // spool file becomes "the next sequence number" and looks like a crash leftover.
            // Round 8 (D30): an archive store also counts deleted keys (d_key_moved).
            let lift: &[&str] = if karch::on(&db).unwrap() {
                &["d_key_keep", "d_key_moved", "d_segment_keep"]
            } else {
                &["d_key_keep", "d_segment_keep"]
            };
            unlocked(&db, lift, |db| {
                db.execute("DELETE FROM d_batch_key WHERE queue_id='S'", [])
                    .unwrap();
                db.execute("DELETE FROM d_segment WHERE seq=3", []).unwrap();
            });
        }
        "active-rollback" => {
            drop(db);
            fs::copy(fx.root.join("snap-active.sqlite"), active_path(&fx.dir)).unwrap();
            fx.reopen();
            return;
        }
        "dir-rollback" => {
            drop(db);
            replace_dir(&fx.root.join("snap-dir"), &fx.dir);
            fx.reopen();
            return;
        }
        _ => unreachable!("{case}"),
    }
    drop(db);
    fx.reopen();
}

#[derive(Clone, Copy)]
struct Detector {
    name: &'static str,
    attested: bool,
    mode: AnchorMode,
    kind: Kind,
}
#[derive(Clone, Copy)]
enum Kind {
    Claim,
    AdmitNew,
    Redeliver,
    History,
    Promote,
    Epoch {
        check: EpochCheck,
        anchor: bool,
        key: bool,
    },
}

const fn rt(name: &'static str, kind: Kind) -> Detector {
    Detector {
        name,
        attested: true,
        mode: AnchorMode::EveryAppend,
        kind,
    }
}
const fn ep(
    name: &'static str,
    attested: bool,
    mode: AnchorMode,
    check: EpochCheck,
    anchor: bool,
    key: bool,
) -> Detector {
    Detector {
        name,
        attested,
        mode,
        kind: Kind::Epoch { check, anchor, key },
    }
}

const DETECTORS: [Detector; 12] = [
    rt("claim-active", Kind::Claim),
    rt("admit-new-same-target", Kind::AdmitNew),
    rt("redeliver-sealed-A", Kind::Redeliver),
    rt("history-read-A", Kind::History),
    rt("promote-spool-S", Kind::Promote),
    ep(
        "epoch-v1-hash",
        false,
        AnchorMode::EveryAppend,
        EpochCheck::HashOnly,
        false,
        false,
    ),
    ep(
        "epoch-v1-hash+v1-anchor",
        false,
        AnchorMode::EpochOnly,
        EpochCheck::HashOnly,
        true,
        false,
    ),
    ep(
        "epoch-r2-bound",
        false,
        AnchorMode::EveryAppend,
        EpochCheck::Bound,
        false,
        false,
    ),
    ep(
        "epoch-r2-bound+anchor-every-append",
        false,
        AnchorMode::EveryAppend,
        EpochCheck::Bound,
        true,
        false,
    ),
    ep(
        "epoch-r2-bound+key",
        true,
        AnchorMode::EveryAppend,
        EpochCheck::Bound,
        false,
        true,
    ),
    ep(
        "epoch-full-relational",
        false,
        AnchorMode::EveryAppend,
        EpochCheck::FullRelational,
        false,
        false,
    ),
    ep(
        "epoch-full+key+anchor",
        true,
        AnchorMode::EveryAppend,
        EpochCheck::FullRelational,
        true,
        true,
    ),
];

fn verdict(r: Result<String, String>) -> (&'static str, String) {
    match r {
        Ok(d) if d.starts_with("held") => ("HOLD", d),
        Ok(d) => ("ACCEPT", d),
        Err(e) => ("DETECT", e),
    }
}

fn probe(fx: &mut Fx, d: &Detector) -> Result<String, String> {
    match d.kind {
        Kind::Claim => match fx.c.claim_next(&mut fx.db, "C", "w", 600_000) {
            Ok(Some(_)) => Ok("claimed".into()),
            Ok(None) => Ok("held: nothing claimable".into()),
            Err(e) => Err(format!("claim: {e}")),
        },
        Kind::AdmitNew => match fx.admit("N", 1) {
            Ok((BatchOutcome::Admitted(_), s)) => Ok(format!("admitted (spooled={s})")),
            Ok((o, _)) => Ok(format!("held: {o:?}")),
            Err(e) => Err(format!("admit: {e:?}")),
        },
        Kind::Redeliver => match fx.admit("A", 2) {
            Ok((BatchOutcome::Redelivery(_), _)) => Ok("redelivered".into()),
            Ok((o, _)) => Ok(format!("held: {o:?}")),
            Err(e) => Err(format!("redeliver: {e:?}")),
        },
        Kind::History => match history(&fx.dir, &fx.db, "A") {
            Ok(rows) if rows.len() == 2 => Ok("2 rows".into()),
            Ok(rows) => Ok(format!("{} rows (expected 2)", rows.len())),
            Err(e) => Err(format!("history: {e}")),
        },
        Kind::Promote => {
            fx.try_finish("C", 3)?;
            fx.c.rotate(&mut fx.db, 1000, Fault::None)
                .map_err(|e| format!("rotate: {e}"))?;
            match fx.c.promote(&mut fx.db) {
                Ok(Some(q)) => Ok(format!("promoted {q}")),
                Ok(None) => Ok("nothing to promote (S absent from the catalog)".into()),
                Err(e) => Err(format!("promote: {e}")),
            }
        }
        Kind::Epoch { check, anchor, key } => {
            fx.close();
            fx.reopen();
            let integrity = Integrity {
                anchor: if anchor {
                    fx.integrity.anchor.clone()
                } else {
                    None
                },
                anchor_every_append: fx.integrity.anchor_every_append,
                attestor: key.then(attestor),
                ..Integrity::default()
            };
            DCoordinator::start_epoch_with(&fx.dir, &mut fx.db, check, integrity)
                .map(|(_, r)| format!("started (orphans removed {})", r.orphans_removed))
                .map_err(|e| e.to_string())
        }
    }
}

/// Expected verdict per (case, detector), in DETECTORS order:
/// A = accepted, H = held (fail closed, not attributed), D = detected.
const EXPECTED: [(&str, &str); 16] = [
    // Negative control: no tamper, every detector accepts (no false positives).
    ("none", "AAAAAAAAAAAA"),
    // D-P2-1: one carried ledger digest edited, catalog restored. v1 hash epoch and the
    // v1 anchor accept; R2 binding catches it at admission, redelivery, history, epoch.
    ("ledger-digest", "ADDDAAADDDDD"),
    // + manifest commitment recomputed and chain re-hashed (unkeyed forger).
    ("ledger-digest+commitment", "ADDDAAADDDDD"),
    // + segment header rewritten and file re-catalogued: unkeyed binding is defeated;
    // key, anchor and full relational still catch it.
    ("ledger-digest+commitment+header", "ADAAAAAADDDD"),
    // Self-consistent rewrite of sealed rows and carried digest: only the key and the
    // anchor catch it (the full relational audit accepts a consistent forgery).
    ("full-forgery", "ADAAAAAADDAD"),
    ("carried-target", "ADHDAAADDDDD"),
    ("spooled-key", "AAAADAADDDDD"),
    ("missing-segment", "AAHDADDDDDDD"),
    ("substituted-segment", "AAHDADDDDDDD"),
    ("substituted-segment+recatalogued", "AADDAAADDDDD"),
    ("segment-swap", "AAHDADDDDDDD"),
    // Spooled batch and its manifest row deleted: S is lost silently unless the key or
    // the every-append anchor is present.
    ("catalog-truncate", "AAAAAAAADDAD"),
    // Rollbacks replay an older, validly attested state: only the anchor catches them,
    // and the v1 epoch-only anchor misses a rollback inside one epoch (D-P2-2).
    ("active-rollback", "AAAAAAAADAAD"),
    ("dir-rollback", "AAAAAAAADAAD"),
    // Round 2 lane C: the same forgeries without rebuilding the per-target sealed
    // ledger summary. The summary is an independent derived copy of the carried
    // digests, so the bound epoch (and everything above it) now catches both.
    (
        "ledger-digest+commitment+header/stale-summary",
        "ADAAAAADDDDD",
    ),
    ("full-forgery/stale-summary", "ADAAAAADDDDD"),
];

/// Round 4: rows that change when the write-ahead anchor intent is on
/// (`F4D_ANCHOR_INTENT=1`). Under the intent every append compares the anchor with the
/// store's confirmed state before it commits, so a tamper or rollback that changes the
/// anchored state is caught at promote time (the rotate appends a segment) and, when the
/// admission spools behind the waiting batch S, at admission too. Only D replaces A here;
/// no detector loses a detection.
const EXPECTED_INTENT: [(&str, &str); 7] = [
    ("ledger-digest+commitment", "ADDDDAADDDDD"),
    ("ledger-digest+commitment+header", "ADAADAAADDDD"),
    ("full-forgery", "ADAADAAADDAD"),
    // The admission spools behind S, so it is an anchored append as well.
    ("substituted-segment+recatalogued", "ADDDDAADDDDD"),
    ("catalog-truncate", "AAAADAAADDAD"),
    ("active-rollback", "AAAADAAADAAD"),
    ("dir-rollback", "AAAADAAADAAD"),
];

fn expected_row(case: &str) -> &'static str {
    if Integrity::default().anchor_intent {
        if let Some((_, row)) = EXPECTED_INTENT.iter().find(|(c, _)| *c == case) {
            return row;
        }
    }
    EXPECTED
        .iter()
        .find(|(c, _)| *c == case)
        .expect("expected row")
        .1
}

#[test]
fn intent_rows_only_add_detections() {
    for (case, row) in EXPECTED_INTENT {
        let base = EXPECTED.iter().find(|(c, _)| *c == case).unwrap().1;
        for (b, i) in base.chars().zip(row.chars()) {
            assert!(b == i || (b == 'A' && i == 'D'), "{case}: {base} -> {row}");
        }
    }
}

#[test]
fn detection_matrix() {
    let other = {
        let fx = fixture("other", false, AnchorMode::EveryAppend);
        let p = std::env::temp_dir().join(format!("f4d-other-seg1-{}.sqlite", std::process::id()));
        fs::copy(fx.seg_path(1), &p).unwrap();
        p
    };
    let mut csv = String::from("case,detector,verdict,detail\n");
    let mut got_rows = Vec::new();
    for case in CASES {
        let mut row = String::new();
        for d in DETECTORS.iter() {
            let mut fx = fixture("lab", d.attested, d.mode);
            tamper(&mut fx, case, &other);
            let (v, detail) = verdict(probe(&mut fx, d));
            row.push(v.chars().next().unwrap());
            csv.push_str(&format!(
                "{case},{},{v},\"{}\"\n",
                d.name,
                detail.replace('"', "'")
            ));
        }
        eprintln!("{case:36} {row}");
        got_rows.push((case, row));
    }
    let _ = fs::remove_file(&other);
    if let Ok(out) = std::env::var("F4D_MATRIX_OUT") {
        fs::write(out, &csv).unwrap();
    } else {
        eprintln!("{csv}");
    }
    let mut mismatches = Vec::new();
    // Round 3: A9 is opt-in. Without the summary table a "/stale-summary" forgery is the
    // same forgery as its parent case, so it must give exactly the parent's row.
    let a9 = CreateOptions::from_env().ledger_summary;
    for ((case, got), (ecase, _)) in got_rows.iter().zip(EXPECTED.iter()) {
        assert_eq!(case, ecase);
        let want = match case.strip_suffix("/stale-summary") {
            Some(parent) if !a9 => expected_row(parent),
            _ => expected_row(case),
        };
        if got != want {
            mismatches.push(format!("{case}: got {got}, expected {want}"));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

/// The attestation fails closed without the key, with another key, or after a
/// consistent unkeyed rewrite; enrolment of an unattested store needs a full audit.
#[test]
fn attestation_lifecycle() {
    let mut fx = fixture("lab", true, AnchorMode::EveryAppend);
    fx.close();
    fx.reopen();
    let err = DCoordinator::start_epoch_with(
        &fx.dir,
        &mut fx.db,
        EpochCheck::Bound,
        Integrity::default(),
    )
    .unwrap_err();
    assert!(matches!(err, DError::Attestation(_)), "{err}");
    let wrong = Integrity {
        attestor: Some(Attestor::new("lab-key-1", &[0x11; 32])),
        ..Integrity::default()
    };
    let err =
        DCoordinator::start_epoch_with(&fx.dir, &mut fx.db, EpochCheck::Bound, wrong).unwrap_err();
    assert!(matches!(err, DError::Attestation(_)), "{err}");
    let right = Integrity {
        attestor: Some(attestor()),
        ..Integrity::default()
    };
    DCoordinator::start_epoch_with(&fx.dir, &mut fx.db, EpochCheck::Bound, right).unwrap();

    // Enrolment of an unattested store.
    let mut plain = fixture("lab", false, AnchorMode::EveryAppend);
    plain.close();
    plain.reopen();
    enroll_attestation(&plain.dir, &mut plain.db, &attestor()).unwrap();
    assert!(enroll_attestation(&plain.dir, &mut plain.db, &attestor()).is_err());
    let right = Integrity {
        attestor: Some(attestor()),
        ..Integrity::default()
    };
    DCoordinator::start_epoch_with(&plain.dir, &mut plain.db, EpochCheck::Bound, right).unwrap();
}

/// The anchor advances on every append and never moves backwards.
#[test]
fn anchor_advances_on_every_append() {
    let fx = fixture("lab", false, AnchorMode::EveryAppend);
    let a = fx
        .integrity
        .anchor
        .clone()
        .unwrap()
        .read()
        .unwrap()
        .unwrap();
    assert_eq!(a.segments, 3, "two rotations and one spool");
    let older = AnchorState {
        segments: 1,
        ..a.clone()
    };
    fx.integrity
        .anchor
        .clone()
        .unwrap()
        .advance(&older)
        .unwrap();
    assert_eq!(
        fx.integrity
            .anchor
            .clone()
            .unwrap()
            .read()
            .unwrap()
            .unwrap(),
        a
    );
    let fx = fixture("lab", false, AnchorMode::EpochOnly);
    let a = fx
        .integrity
        .anchor
        .clone()
        .unwrap()
        .read()
        .unwrap()
        .unwrap();
    assert_eq!(a.segments, 0, "v1: anchor only at epoch start");
}
