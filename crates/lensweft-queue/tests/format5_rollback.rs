//! Format 5 rollback safety (PROPOSED): a binary older than Format 5 must not write to a
//! Format 5 store. `ci/queue-rollback/run.sh` builds each pinned historical client and runs
//! this test with `ROLLBACK_CLIENT` set; the client opens the Format 5 active store as its
//! queue database and must refuse it. Every file of the store must be byte-identical
//! afterwards (a `-shm` index is ignored; an absent and an empty `-wal` are the same), and
//! the store must still open and pass a full relational start.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, [u8; 32]> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let name = p.to_string_lossy().into_owned();
            if name.ends_with("-shm") {
                continue;
            }
            let bytes = fs::read(&p).unwrap();
            if name.ends_with("-wal") && bytes.is_empty() {
                continue;
            }
            out.insert(
                p.strip_prefix(dir).unwrap().to_path_buf(),
                Sha256::digest(&bytes).into(),
            );
        }
    }
    out
}

fn fixture(root: &Path) -> (PathBuf, PathBuf, Anchor) {
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    create(&dir, "rollback", 50).unwrap();
    let anchor = Anchor {
        path: root.join("anchor.json"),
    };
    let mut db = open(&dir).unwrap();
    provision_anchor(&db, &anchor).unwrap();
    let (c, _) =
        DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, Some(&anchor)).unwrap();
    for i in 0..3 {
        let q = format!("S{i}");
        let b = OwnedBatch::new(&q, &tid, &q, rows(&format!("{q}-"), 2, "1.00"));
        assert!(matches!(
            b.with(|b| c.admit_batch(&mut db, &target, b)).unwrap(),
            BatchOutcome::Admitted(_)
        ));
        while let Some(claim) = c.claim_next(&mut db, &q, "w", 600_000).unwrap() {
            c.prepare_employee_save(&mut db, &claim.lease, &target)
                .unwrap()
                .dispatch(&c, &mut db, &target)
                .unwrap();
            assert!(matches!(
                c.verify_employee_save(&mut db, &claim.lease, &target)
                    .unwrap(),
                SaveOutcome::Verified { .. }
            ));
        }
        c.rotate(&mut db, 1000, Fault::None).unwrap().unwrap();
    }
    let b = OwnedBatch::new("P", &tid, "P", rows("P-", 3, "1.00"));
    assert!(matches!(
        b.with(|b| c.admit_batch(&mut db, &target, b)).unwrap(),
        BatchOutcome::Admitted(_)
    ));
    drop(c);
    close_store(db).unwrap();
    (dir, target, anchor)
}

#[test]
#[ignore = "ci/queue-rollback/run.sh builds the pinned historical client"]
fn historical_binaries_refuse_a_format5_store() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, _target, anchor) = fixture(tmp.path());
    let before = snapshot(&dir);
    assert!(before.keys().any(|p| p.starts_with("segments")));
    let out = Command::new(env::var_os("ROLLBACK_CLIENT").unwrap())
        .arg("refuse")
        .arg(dir.join("active.sqlite"))
        .output()
        .unwrap();
    eprintln!(
        "historical client: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "historical client accepted the store");
    assert_eq!(
        snapshot(&dir),
        before,
        "historical client changed the store"
    );
    let mut db = open(&dir).unwrap();
    DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, Some(&anchor))
        .expect("the store still passes a full relational start");
}

#[test]
fn quarantine_restore_blocks_admission_and_claims_across_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, target, anchor) = fixture(tmp.path());
    let tid = lensweft_journal::file_identity(&target).unwrap();
    let history_before: Vec<_> = snapshot(&dir)
        .into_keys()
        .filter(|p| p.starts_with("segments"))
        .collect();
    quarantine_restore(&dir).unwrap();
    for _ in 0..2 {
        let mut db = open(&dir).unwrap();
        assert!(restore_quarantined(&db).unwrap());
        let (c, _) =
            DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, Some(&anchor))
                .expect("the quarantined store still passes a full relational start");
        assert!(matches!(
            c.claim_next(&mut db, "P", "w", 600_000),
            Err(ClaimError::RestoreQuarantined)
        ));
        let b = OwnedBatch::new("Q", &tid, "Q", rows("Q-", 1, "1.00"));
        assert!(b.with(|b| c.admit_batch(&mut db, &target, b)).is_err());
        drop(c);
        close_store(db).unwrap();
    }
    let history_after: Vec<_> = snapshot(&dir)
        .into_keys()
        .filter(|p| p.starts_with("segments"))
        .collect();
    assert_eq!(history_before, history_after, "sealed history is kept");
}
