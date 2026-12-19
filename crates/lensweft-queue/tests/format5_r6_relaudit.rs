//! Round 6 (R6-A): the full relational epoch gives the same verdict, with the same error
//! text, under every schedule: the Round 5 serial audit (v1), in-memory carried keys (v2),
//! v2 on four threads, and the one-read pipeline on one and four threads. Each case forges
//! a self-consistent store (segment rewritten, header and manifest commitments recomputed,
//! manifest re-chained) so that the relational checks, not only the hash, are reached.
//!
//! Fixture (logical queue "lab"): six history segments, one batch each (Q1..Q6, 2-3 items,
//! all verified), plus one active batch.

use lensweft_queue::format5::testkit::forge::*;
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

struct Fx {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
}

fn finish(c: &DCoordinator, db: &mut Connection, target: &Path, q: &str, items: usize) {
    for _ in 0..items {
        let claim = c.claim_next(db, q, "w", 600_000).unwrap().unwrap();
        let permit = c.prepare_employee_save(db, &claim.lease, target).unwrap();
        permit.dispatch(c, db, target).unwrap();
        match c.verify_employee_save(db, &claim.lease, target).unwrap() {
            SaveOutcome::Verified { .. } => {}
            other => panic!("verify: {other:?}"),
        }
    }
}

fn fixture() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    create(&dir, "lab", 5).unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) =
        DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, None).unwrap();
    for i in 1..=6 {
        let q = format!("Q{i}");
        let n = 2 + (i % 2);
        let b = OwnedBatch::new(&q, &tid, &q, rows(&format!("{q}-"), n, "1.00"));
        let _ = b
            .with(|b| c.admit_batch_detail(&mut db, &target, b))
            .unwrap();
        finish(&c, &mut db, &target, &q, n);
        c.rotate(&mut db, 1000, Fault::None).unwrap().unwrap();
    }
    let b = OwnedBatch::new("L", &tid, "L", rows("L-", 2, "1.00"));
    let _ = b
        .with(|b| c.admit_batch_detail(&mut db, &target, b))
        .unwrap();
    close_store(db).unwrap();
    Fx { _tmp: tmp, dir }
}

fn seg_path(dir: &Path, seq: i64) -> PathBuf {
    let prefix = format!("-{seq:08}-");
    fs::read_dir(segment_dir(dir))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_string_lossy().contains(&prefix))
        .unwrap()
}

/// Rewrite history segment `seq` with `sql`, keep every commitment consistent, re-chain.
fn forge_segment(dir: &Path, db: &Connection, seq: i64, sql: &str) {
    rewrite_segment(
        dir,
        db,
        seq,
        |seg| {
            seg.execute_batch(&format!("PRAGMA foreign_keys=OFF; {sql}"))
                .unwrap();
        },
        |_, active| {
            let mut keys = carried_keys(active, seq).unwrap();
            keys_commitment("lab", seq, "history", &mut keys).to_vec()
        },
    );
    rechain(db);
}

/// Change a carried key of a sealed batch, recommit its segment, re-chain.
fn forge_key(dir: &Path, db: &Connection, q: &str, seq: i64, set: &str) {
    tamper_keys(
        db,
        &["d_key_update"],
        &format!("UPDATE d_batch_key SET {set} WHERE queue_id=?1"),
        rusqlite::params![q],
    );
    let c = recommit(db, seq);
    // The file header carries the commitment too; rewrite it to match.
    rewrite_segment(dir, db, seq, |_| {}, |_, _| c.to_vec());
    rechain(db);
}

fn apply(fx: &Fx, case: &str) {
    let db = raw_store(&fx.dir);
    let d = &fx.dir;
    match case {
        "none" => {}
        "seg3-drop-operation" => forge_segment(d, &db, 3, "DELETE FROM employee_operation_v2 WHERE item_id=(SELECT min(item_id) FROM employee_operation_v2)"),
        "seg3-drop-batch" => forge_segment(d, &db, 3, "DELETE FROM employee_batch_v1"),
        "seg3-item-count" => forge_segment(d, &db, 3, "UPDATE employee_batch_v1 SET item_count=item_count+1"),
        "seg3-receipt" => forge_segment(d, &db, 3, "UPDATE employee_save_v1 SET receipt='forged' WHERE rowid=1"),
        "seg3-unverify" => forge_segment(d, &db, 3, "UPDATE employee_save_v1 SET verified_at=NULL WHERE rowid=1"),
        "seg3-period" => forge_segment(d, &db, 3, "UPDATE employee_batch_v1 SET period_id='forged'"),
        "seg3-source" => forge_segment(d, &db, 3, "UPDATE employee_batch_v1 SET source_sha256=zeroblob(32)"),
        "seg3-item-moved" => forge_segment(d, &db, 3, "UPDATE employee_work_item_v1 SET id=id+100000 WHERE id=(SELECT max(id) FROM employee_work_item_v1); UPDATE employee_operation_v2 SET item_id=item_id+100000 WHERE item_id=(SELECT max(item_id) FROM employee_operation_v2); UPDATE employee_work_attempt_v1 SET item_id=item_id+100000 WHERE item_id=(SELECT max(item_id) FROM employee_work_attempt_v1); UPDATE employee_save_v1 SET item_id=item_id+100000 WHERE item_id=(SELECT max(item_id) FROM employee_save_v1)"),
        "seg3-orphan-attempt" => forge_segment(d, &db, 3, "INSERT INTO employee_work_attempt_v1 SELECT 999999,1,epoch,worker_incarnation,claimed_at_ms,expires_at_ms,state,prepared FROM employee_work_attempt_v1 LIMIT 1"),
        "seg3-generation2" => forge_segment(d, &db, 3, "INSERT INTO employee_work_attempt_v1 SELECT item_id,2,epoch,worker_incarnation,claimed_at_ms,expires_at_ms,'needs_reconciliation',0 FROM employee_work_attempt_v1 LIMIT 1"),
        "seg3-extra-batch" => forge_segment(d, &db, 3, "INSERT INTO employee_batch_v1 SELECT 'X',target_file_id,'xp',intent_id,period_id,source_sha256,request_sha256,0,admitted_at FROM employee_batch_v1"),
        "seg3-header-seq" => forge_segment(d, &db, 3, "UPDATE d_segment_header SET seq=4"),
        "seg3-header-kind" => forge_segment(d, &db, 3, "UPDATE d_segment_header SET kind='spool'"),
        "seg2+seg5" => {
            forge_segment(d, &db, 5, "UPDATE employee_batch_v1 SET period_id='forged'");
            forge_segment(d, &db, 2, "DELETE FROM employee_operation_v2 WHERE item_id=(SELECT min(item_id) FROM employee_operation_v2)");
        }
        "seg5+seg2-header" => {
            forge_segment(d, &db, 5, "DELETE FROM employee_batch_v1");
            forge_segment(d, &db, 2, "UPDATE d_segment_header SET seq=9");
        }
        "key4-item-lo" => forge_key(d, &db, "Q4", 4, "item_lo=item_lo+1000, item_hi=item_hi+1000"),
        "key4-ledger-count" => forge_key(d, &db, "Q4", 4, "ledger_count=ledger_count+1"),
        "key4-ledger-sha" => forge_key(d, &db, "Q4", 4, "ledger_sha256=zeroblob(32)"),
        "key4-request" => forge_key(d, &db, "Q4", 4, "request_sha256=zeroblob(32)"),
        "key4-segment" => forge_key(d, &db, "Q4", 4, "segment_seq=3"),
        "seg-batch-count" => {
            unlocked(&db, &["d_segment_fixed"], |db| {
                db.execute("UPDATE d_segment SET batch_count=2 WHERE seq=4", []).unwrap();
            });
            rechain(&db);
        }
        "byte-flip" => {
            let p = seg_path(d, 4);
            let mut b = fs::read(&p).unwrap();
            let n = b.len();
            b[n - 7] ^= 0x40;
            fs::write(&p, b).unwrap();
        }
        "byte-flip+seg2" => {
            forge_segment(d, &db, 2, "UPDATE employee_batch_v1 SET period_id='forged'");
            let p = seg_path(d, 4);
            let mut b = fs::read(&p).unwrap();
            b[100] ^= 0x01;
            fs::write(&p, b).unwrap();
        }
        "appended-byte" => {
            let p = seg_path(d, 4);
            let mut b = fs::read(&p).unwrap();
            b.push(0);
            fs::write(&p, b).unwrap();
        }
        "recatalogued-trailing-page" => {
            let p = seg_path(d, 4);
            let mut b = fs::read(&p).unwrap();
            b.extend(std::iter::repeat_n(0u8, 4096));
            let tmp = d.join("forge.bin");
            fs::write(&tmp, b).unwrap();
            recatalogue(d, &db, 4, &tmp);
            rechain(&db);
        }
        "recatalogued-truncated" => {
            let p = seg_path(d, 4);
            let b = fs::read(&p).unwrap();
            let tmp = d.join("forge.bin");
            // R7: compressed segments can be shorter than 8 KiB; cut half of those.
            let cut = if b.len() > 8192 { 4096 } else { b.len() / 2 };
            fs::write(&tmp, &b[..b.len() - cut]).unwrap();
            recatalogue(d, &db, 4, &tmp);
            rechain(&db);
        }
        "recatalogued-garbage" => {
            let tmp = d.join("forge.bin");
            fs::write(&tmp, vec![0x5a; 8192]).unwrap();
            recatalogue(d, &db, 4, &tmp);
            rechain(&db);
        }
        "missing-segment" => fs::remove_file(seg_path(d, 2)).unwrap(),
        _ => unreachable!("{case}"),
    }
}

const CASES: &[&str] = &[
    "none",
    "seg3-drop-operation",
    "seg3-drop-batch",
    "seg3-item-count",
    "seg3-receipt",
    "seg3-unverify",
    "seg3-period",
    "seg3-source",
    "seg3-item-moved",
    "seg3-orphan-attempt",
    "seg3-generation2",
    "seg3-extra-batch",
    "seg3-header-seq",
    "seg3-header-kind",
    "seg2+seg5",
    "seg5+seg2-header",
    "key4-item-lo",
    "key4-ledger-count",
    "key4-ledger-sha",
    "key4-request",
    "key4-segment",
    "seg-batch-count",
    "byte-flip",
    "byte-flip+seg2",
    "appended-byte",
    "recatalogued-trailing-page",
    "recatalogued-truncated",
    "recatalogued-garbage",
    "missing-segment",
];

const SCHEDULES: &[(&str, &[(&str, &str)])] = &[
    ("v1", &[("F4D_REL", "v1")]),
    ("v2", &[("F4D_REL", "v2")]),
    (
        "v2-t4",
        &[
            ("F4D_REL", "v2"),
            ("F4D_REL_THREADS", "4"),
            ("F4D_HASH_THREADS", "4"),
        ],
    ),
    ("pipe-t1", &[("F4D_EPOCH_PIPE", "1"), ("F4D_REL", "v2")]),
    (
        "pipe-t4",
        &[
            ("F4D_EPOCH_PIPE", "1"),
            ("F4D_REL", "v2"),
            ("F4D_REL_THREADS", "4"),
        ],
    ),
];

const VARS: &[&str] = &[
    "F4D_REL",
    "F4D_REL_THREADS",
    "F4D_HASH_THREADS",
    "F4D_EPOCH_PIPE",
];

fn verdict(dir: &Path, schedule: &[(&str, &str)]) -> String {
    for v in VARS {
        // SAFETY: this test binary has one test; no other thread reads the environment
        // while it is changed (the epoch's worker threads exist only inside the call).
        unsafe { std::env::remove_var(v) };
    }
    for (k, v) in schedule {
        unsafe { std::env::set_var(k, v) };
    }
    let db = open(dir).unwrap();
    let r = verify_history_full(dir, &db);
    drop(db);
    for v in VARS {
        unsafe { std::env::remove_var(v) };
    }
    match r {
        Ok(rep) => format!("ACCEPT segments={}", rep.segments),
        Err(e) => format!("DETECT {e}"),
    }
}

#[test]
fn every_schedule_gives_the_serial_verdict() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let mut out = String::from("case,schedule,verdict\n");
    let mut bad = Vec::new();
    for case in CASES {
        let fx = fixture();
        apply(&fx, case);
        let base = verdict(&fx.dir, SCHEDULES[0].1);
        out.push_str(&format!("{case},v1,\"{base}\"\n"));
        // A zero page appended under a recomputed manifest changes no row: accepted.
        // R7: a compressed image refuses any byte after its frame, so that case is
        // detected when new segments are compressed (F4D_SEG_ZSTD).
        let compressed = sealimg::level().is_some();
        if *case == "none" || (*case == "recatalogued-trailing-page" && !compressed) {
            assert!(base.starts_with("ACCEPT"), "{base}");
        } else {
            assert!(
                base.starts_with("DETECT"),
                "{case}: serial audit accepted: {base}"
            );
        }
        for (name, s) in &SCHEDULES[1..] {
            let got = verdict(&fx.dir, s);
            out.push_str(&format!("{case},{name},\"{got}\"\n"));
            if got != base {
                bad.push(format!("{case} / {name}: {got} (serial: {base})"));
            }
        }
        eprintln!("{case:28} {base}");
    }
    if let Ok(p) = std::env::var("F4D_R6_EQUIV_OUT") {
        fs::write(p, &out).unwrap();
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
