//! Round 9 read-floor study: `F4D_KEY_AUDIT=v2` (archive-store epoch key audit, same
//! predicates, different plan) must decide exactly as the Round 8 audit. Every case runs
//! on two byte-identical copies of a closed store, one opened with the switch and one
//! without, and the two epoch-start results must be identical (both Ok, or the same error).
//! One test function on purpose: the switch is a process environment variable.
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &p);
        } else {
            fs::copy(e.path(), p).unwrap();
        }
    }
}

/// A closed archive store with archived keys in several segments, spooled and active keys.
fn store(root: &Path) -> (PathBuf, PathBuf) {
    fs::create_dir_all(root).unwrap();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    let mut opts = CreateOptions::from_env();
    opts.key_archive = true;
    create_with(&dir, "lab", 6, opts).unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) =
        DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, None).unwrap();
    let batch = |q: &str, n: usize| OwnedBatch::new(q, &tid, q, rows(&format!("{q}-"), n, "1.00"));
    for (i, q) in ["A", "B", "C", "D", "E", "F", "G"].iter().enumerate() {
        let n = 1 + i % 3;
        let o = batch(q, n)
            .with(|b| c.admit_batch(&mut db, &target, b))
            .unwrap();
        assert!(matches!(o, BatchOutcome::Admitted(_)), "{o:?}");
        for _ in 0..n {
            let cl = c
                .claim_next(&mut db, q, "w", 600_000)
                .unwrap()
                .expect("claimable");
            let p = c
                .prepare_employee_save(&mut db, &cl.lease, &target)
                .unwrap();
            p.dispatch(&c, &mut db, &target).unwrap();
            c.verify_employee_save(&mut db, &cl.lease, &target).unwrap();
        }
        c.rotate(&mut db, i64::MAX, Fault::None).unwrap().unwrap();
    }
    // Active (and, with the small capacity, spooled) keys beside the archive.
    for q in ["X", "Y", "Z"] {
        let _ = batch(q, 3)
            .with(|b| c.admit_batch(&mut db, &target, b))
            .unwrap();
    }
    drop(c);
    close_store(db).unwrap();
    (dir, target)
}

fn start(dir: &Path, v2: bool) -> String {
    if v2 {
        std::env::set_var("F4D_KEY_AUDIT", "v2");
    } else {
        std::env::remove_var("F4D_KEY_AUDIT");
    }
    let r = open(dir).and_then(|mut db| {
        DCoordinator::start_epoch(dir, &mut db, EpochCheck::HashOnly, None).map(|_| ())
    });
    std::env::remove_var("F4D_KEY_AUDIT");
    format!("{r:?}")
}

#[test]
fn v2_key_audit_decides_as_the_r8_audit() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let cases: &[(&str, &str, &str)] = &[
        ("none", "", ""),
        ("hi overlap", "ka", "UPDATE k_batch_key SET item_hi=item_hi+1 WHERE queue_id='B'"),
        ("lo overlap", "ka", "UPDATE k_batch_key SET item_lo=item_lo-1 WHERE queue_id='C'"),
        ("orphan segment", "ka", "UPDATE k_batch_key SET segment_seq=9999 WHERE queue_id='A'"),
        ("wrong segment", "ka", "UPDATE k_batch_key SET segment_seq=segment_seq+1 WHERE queue_id='B'"),
        ("count", "ka", "UPDATE k_batch_key SET item_count=item_count+1 WHERE queue_id='D'"),
        ("deleted", "ka", "DELETE FROM k_batch_key WHERE queue_id='E'"),
        ("dup active id", "ka",
         "INSERT INTO k_batch_key SELECT 'X',target_file_id,'px',intent_id,'mx',source_sha256,
          request_sha256,item_count,item_lo+100000,item_hi+100000,segment_seq,ledger_count,ledger_sha256
          FROM k_batch_key WHERE queue_id='A'"),
        ("dup active scope", "ka",
         "INSERT INTO k_batch_key SELECT 'Q9',target_file_id,'Y',intent_id,'Y',source_sha256,
          request_sha256,item_count,item_lo+200000,item_hi+200000,segment_seq,ledger_count,ledger_sha256
          FROM k_batch_key WHERE queue_id='A'"),
        ("meta n", "main", "UPDATE d_key_archive SET n=n+1"),
        ("meta max", "main", "UPDATE d_key_archive SET max_hi=max_hi-1"),
        ("mark back", "main", "UPDATE d_key_archive SET hw=hw-1"),
        ("segment batches", "main", "UPDATE d_segment SET batch_count=batch_count+1 WHERE seq=2"),
        ("segment items", "main", "UPDATE d_segment SET item_count=item_count+1 WHERE seq=3"),
        ("segment kind", "main", "UPDATE d_segment SET kind='spool' WHERE seq=1"),
    ];
    let tmp = tempfile::tempdir().unwrap();
    let (base, _target) = store(&tmp.path().join("base"));
    let mut caught = 0;
    for (i, (name, file, sql)) in cases.iter().enumerate() {
        let a = tmp.path().join(format!("c{i}a"));
        copy_dir(&base, &a);
        if !sql.is_empty() {
            let p = if *file == "ka" {
                karch::archive_path(&a)
            } else {
                a.join("active.sqlite")
            };
            let c = Connection::open(&p).unwrap();
            // Drop the guarding triggers for the edit and put them back unchanged, so the
            // schema the store checks at open is intact and only the rows differ.
            let trig: Vec<(String, String)> = c
                .prepare("SELECT name, sql FROM sqlite_schema WHERE type='trigger'")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            for (t, _) in &trig {
                c.execute_batch(&format!("DROP TRIGGER \"{t}\"")).unwrap();
            }
            // A file-level edit: constraints are not checked (as a byte editor would not).
            c.execute_batch("PRAGMA ignore_check_constraints=ON")
                .unwrap();
            c.execute_batch(sql).unwrap();
            for (_, q) in &trig {
                c.execute_batch(q).unwrap();
            }
            c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        }
        let b = tmp.path().join(format!("c{i}b"));
        copy_dir(&a, &b);
        let v1 = start(&a, false);
        let v2 = start(&b, true);
        eprintln!("{name}: v1={v1} v2={v2}");
        assert_eq!(v1, v2, "{name}");
        if v1 != "Ok(())" {
            caught += 1;
        }
    }
    assert_eq!(
        caught,
        cases.len() - 1,
        "every corruption case must be refused"
    );
}
