//! Round 3, R3-1 E3: WAL growth under a long reader, and checkpoint(TRUNCATE).
//!
//! In WAL mode a reader that keeps one snapshot open (an on-store precheck, a backup
//! that reads the live file, an operator query) pins the WAL: automatic checkpoints
//! cannot copy frames past the reader's mark, so the -wal file grows with every write
//! until the reader ends. This test measures that growth on the lab workload and checks
//! that a TRUNCATE checkpoint after the reader returns the file to zero bytes. It also
//! checks that a TRUNCATE checkpoint attempted while the reader is open reports busy
//! and changes nothing a reader or writer can see.
//!
//! Measurement, not a gate. `F4D_WAL_OUT` writes the samples as CSV.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::time::Instant;

fn wal_len(dir: &std::path::Path) -> u64 {
    let mut p = active_path(dir).into_os_string();
    p.push("-wal");
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

#[test]
fn a_long_reader_pins_the_wal_and_truncate_reclaims_it_afterwards() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let cycles: usize = std::env::var("F4D_WAL_CYCLES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(120);
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let tpath = root.join("target.sqlite");
    let tid = make_target(&tpath);
    let dir = root.join("queue");
    let prev = std::env::var("F4D_JOURNAL").ok();
    std::env::set_var("F4D_JOURNAL", "wal");
    create(&dir, "lab", 4000).unwrap();
    match prev {
        Some(v) => std::env::set_var("F4D_JOURNAL", v),
        None => std::env::remove_var("F4D_JOURNAL"),
    }
    let mut db = open(&dir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).unwrap();

    let work = |db: &mut Connection, i: usize| {
        let q = format!("q{i:05}");
        let b = OwnedBatch::new(&q, &tid, &q, rows(&format!("{q}-"), 4, "1.00"));
        let _ = b.with(|b| c.admit_batch(db, &tpath, b)).unwrap();
        while let Some(claim) = c.claim_next(db, &q, "w", 600_000).unwrap() {
            c.prepare_employee_save(db, &claim.lease, &tpath)
                .unwrap()
                .dispatch(&c, db, &tpath)
                .unwrap();
            c.verify_employee_save(db, &claim.lease, &tpath).unwrap();
        }
        if i % 25 == 24 {
            c.maintain(db, 100).unwrap();
        }
    };

    let mut csv = String::from("phase,cycle,wal_bytes\n");
    // Phase 1: no reader. Automatic checkpoints keep reusing the WAL from its start.
    for i in 0..cycles {
        work(&mut db, i);
        if i % 10 == 9 {
            csv.push_str(&format!("no_reader,{},{}\n", i + 1, wal_len(&dir)));
        }
    }
    let steady = wal_len(&dir);

    // Phase 2: a reader holds one snapshot for the whole phase.
    let reader = Connection::open(active_path(&dir)).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let seen: i64 = reader
        .query_row("SELECT count(*) FROM d_batch_key", [], |r| r.get(0))
        .unwrap();
    for i in cycles..2 * cycles {
        work(&mut db, i);
        if i % 10 == 9 {
            csv.push_str(&format!(
                "long_reader,{},{}\n",
                i + 1 - cycles,
                wal_len(&dir)
            ));
        }
    }
    let pinned = wal_len(&dir);
    // A TRUNCATE checkpoint cannot finish past the reader: it reports busy.
    let (busy, _log, _done): (i64, i64, i64) = db
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(
        busy, 1,
        "TRUNCATE must not complete while the reader holds its snapshot"
    );
    // The reader still sees its snapshot.
    let again: i64 = reader
        .query_row("SELECT count(*) FROM d_batch_key", [], |r| r.get(0))
        .unwrap();
    assert_eq!(seen, again);
    reader.execute_batch("COMMIT").unwrap();
    drop(reader);

    // Phase 3: reader gone. Plain writes do not shrink the file; TRUNCATE does.
    work(&mut db, 2 * cycles);
    let after_reader = wal_len(&dir);
    let t = Instant::now();
    // Round 6: under the checkpoint fence (F4D_CKPT_FENCE=1) every checkpoint of a
    // lineage store goes through the rotation, which ends with step D (TRUNCATE) and
    // removes the fence. A raw TRUNCATE here would be a checkpoint outside the protocol
    // after the busy fenced step 0s of phase 2; the fence then refuses the next open
    // (documented residual, see src/fence.rs and FINDINGS_R6 D).
    let busy = if ckpt_fence_on() && lineage_on() {
        let r = rotate_lineage_with(&mut db, LineageFault::None).unwrap();
        assert!(r.rotated, "the rotation finishes once the reader is gone");
        i64::from(r.busy)
    } else {
        let (busy, _, _): (i64, i64, i64) = db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        busy
    };
    let truncate_us = t.elapsed().as_micros();
    assert_eq!(busy, 0);
    assert_eq!(wal_len(&dir), 0, "TRUNCATE returns the WAL to zero bytes");
    // The store is still whole after the checkpoint.
    drop(db);
    let mut db = open(&dir).unwrap();
    DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, None).unwrap();

    csv.push_str(&format!("summary_steady,{cycles},{steady}\n"));
    csv.push_str(&format!("summary_pinned,{cycles},{pinned}\n"));
    csv.push_str(&format!("summary_after_reader,1,{after_reader}\n"));
    csv.push_str(&format!("summary_truncate_us,0,{truncate_us}\n"));
    eprint!("{csv}");
    if let Ok(p) = std::env::var("F4D_WAL_OUT") {
        std::fs::write(p, &csv).unwrap();
    }
    assert!(
        pinned > steady,
        "the reader must pin the WAL: steady {steady}, pinned {pinned}"
    );
    if wal_bound_pct().is_some() {
        // R7-B: with the WAL bound on, the first write after the reader ends rotates.
        assert!(
            after_reader < pinned,
            "the bound reclaims the -wal once the reader ends: pinned {pinned}, after {after_reader}"
        );
    } else {
        assert!(
            after_reader >= pinned,
            "a plain write does not shrink the WAL file"
        );
    }
}
