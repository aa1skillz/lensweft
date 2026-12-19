//! Round 3, R3-3: external anchor (missing-anchor policy, create-new provisioning,
//! crash windows, lost-anchor recovery) and keyed attestation (key rotation, lost-key
//! recovery). Rollback-journal stores; the WAL file-level cases are in tests/backup.rs.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

struct Lab {
    tmp: tempfile::TempDir,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
    integrity: Integrity,
}

fn key(id: &str, b: u8) -> Attestor {
    Attestor::new(id, &[b; 32])
}

/// A store with an every-append anchor provisioned at create, and `n` sealed segments.
fn lab(attested: bool, n: usize) -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let target = root.join("target.sqlite");
    let tid = make_target(&target);
    let dir = root.join("queue");
    fs::create_dir_all(root.join("anchor")).unwrap();
    create(&dir, "lab", 50).unwrap();
    let mut db = open(&dir).unwrap();
    let anchor = Anchor {
        path: root.join("anchor").join("anchor.json"),
    };
    if attested {
        enroll_attestation(&dir, &mut db, &key("k1", 0x11)).unwrap();
    }
    provision_anchor(&db, &anchor).unwrap();
    let integrity = Integrity {
        anchor: Some(anchor),
        anchor_every_append: true,
        attestor: attested.then(|| key("k1", 0x11)),
        anchor_missing: AnchorMissing::Refuse,
        anchor_intent: false,
    };
    let (c, _) =
        DCoordinator::start_epoch_with(&dir, &mut db, EpochCheck::Bound, integrity.clone())
            .unwrap();
    let mut lab = Lab {
        tmp,
        dir,
        target,
        tid,
        db,
        c,
        integrity,
    };
    for i in 0..n {
        lab.seal(&format!("Q{i:02}"));
    }
    lab
}

impl Lab {
    fn anchor(&self) -> &Anchor {
        self.integrity.anchor.as_ref().unwrap()
    }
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
        close_store(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ))
        .unwrap();
    }
    fn restart_with(&mut self, integrity: Integrity) -> Result<EpochReport, DError> {
        self.close();
        self.db = open(&self.dir)?;
        let (c, r) =
            DCoordinator::start_epoch_with(&self.dir, &mut self.db, EpochCheck::Bound, integrity)?;
        self.c = c;
        Ok(r)
    }
    fn restart(&mut self) -> Result<EpochReport, DError> {
        self.restart_with(self.integrity.clone())
    }
    fn snapshot(&mut self, name: &str) -> PathBuf {
        self.close();
        let to = self.tmp.path().join(name);
        copy_dir(&self.dir, &to);
        self.db = open(&self.dir).unwrap();
        to
    }
    fn roll_back_to(&mut self, snap: &Path) {
        self.close();
        fs::remove_dir_all(&self.dir).unwrap();
        copy_dir(snap, &self.dir);
        self.db = open(&self.dir).unwrap();
    }
    fn save_anchor(&self) -> Vec<u8> {
        fs::read(&self.anchor().path).unwrap()
    }
    fn put_anchor(&self, bytes: &[u8]) {
        fs::write(&self.anchor().path, bytes).unwrap();
    }
    fn segments(&self) -> i64 {
        self.db
            .query_row("SELECT count(*) FROM d_segment", [], |r| r.get(0))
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

fn rollback(r: Result<EpochReport, DError>) -> String {
    match r {
        Err(e @ DError::RollbackSuspected(_)) => e.to_string(),
        other => panic!("expected RollbackSuspected, got {other:?}"),
    }
}

#[test]
fn missing_anchor_is_refused_only_under_the_refuse_policy() {
    let mut l = lab(false, 2);
    fs::remove_file(&l.anchor().path).unwrap();
    // Round 2 behaviour (lazy creation): the deleted anchor is silently re-created.
    let create = Integrity {
        anchor_missing: AnchorMissing::Create,
        ..l.integrity.clone()
    };
    l.restart_with(create).unwrap();
    assert!(l.anchor().exists(), "Round 2 policy re-creates the anchor");
    fs::remove_file(&l.anchor().path).unwrap();
    let e = rollback(l.restart());
    assert!(e.contains("anchor missing"), "{e}");
    eprintln!("missing anchor, Refuse: {e}");
}

#[test]
fn deleted_anchor_hides_a_rollback_only_under_the_create_policy() {
    let mut l = lab(false, 2);
    let snap = l.snapshot("snap");
    l.seal("R00");
    l.seal("R01");
    l.restart().unwrap();
    l.roll_back_to(&snap);
    // With the anchor in place the rollback is caught.
    let e = rollback(l.restart());
    eprintln!("rollback with anchor: {e}");
    // Delete the anchor as well: Refuse still refuses ...
    fs::remove_file(&l.anchor().path).unwrap();
    let e = rollback(l.restart());
    assert!(e.contains("anchor missing"), "{e}");
    // ... while the Round 2 policy accepts the rolled-back store (the gap R3-3 closes).
    let create = Integrity {
        anchor_missing: AnchorMissing::Create,
        ..l.integrity.clone()
    };
    l.restart_with(create).unwrap();
    assert_eq!(l.segments(), 2, "rolled-back store accepted under Create");
}

#[test]
fn provisioning_is_create_new_and_leaves_no_partial_anchor() {
    let mut l = lab(false, 1);
    let state = provision_anchor(&l.db, l.anchor());
    assert!(
        matches!(&state, Err(DError::RollbackSuspected(m)) if m.contains("already exists")),
        "{state:?}"
    );
    // A crash during provisioning leaves at most a temporary file, never a partial anchor:
    // the anchor is absent (start refused) until provisioning is repeated.
    fs::remove_file(&l.anchor().path).unwrap();
    let stale = l.anchor().path.with_extension("provision-999999");
    fs::write(&stale, b"{\"logical_queue\":\"lab\"").unwrap();
    rollback(l.restart());
    l.close();
    l.db = open(&l.dir).unwrap();
    provision_anchor(&l.db, l.anchor()).unwrap();
    l.restart().unwrap();
    assert!(
        stale.exists(),
        "another process's temporary file is left alone"
    );
}

#[test]
fn crash_windows_of_the_every_append_anchor() {
    // W1: epoch committed, crash before the anchor write (counter = anchor + 1): accepted.
    let mut l = lab(false, 2);
    let before = l.save_anchor();
    l.restart().unwrap();
    l.put_anchor(&before);
    l.restart().unwrap();
    eprintln!("W1 epoch commit, anchor not written: accepted");
    // W1b: two epochs not anchored (counter = anchor + 2): refused.
    l.put_anchor(&before);
    l.close();
    l.db = open(&l.dir).unwrap();
    let e = rollback(l.restart());
    eprintln!("W1b counter two ahead: {e}");

    // W2: append committed, crash before the anchor advance: the anchor lags, accepted,
    // and the next start moves it forward.
    let mut l = lab(false, 2);
    let before = l.save_anchor();
    l.seal("A00");
    l.put_anchor(&before);
    l.restart().unwrap();
    let after: serde_json::Value = serde_json::from_slice(&l.save_anchor()).unwrap();
    assert_eq!(after["segments"].as_i64(), Some(3));
    eprintln!("W2 append commit, anchor not advanced: accepted, anchor caught up");

    // W3 (residual R-A3, one-append window): the lagging anchor cannot tell a crash
    // before its write from a rollback of exactly that append.
    let mut l = lab(false, 2);
    let snap = l.snapshot("snap");
    let before = l.save_anchor();
    l.seal("A00");
    l.roll_back_to(&snap);
    l.put_anchor(&before);
    l.restart().unwrap();
    assert_eq!(l.segments(), 2);
    eprintln!("W3 rollback of the one unanchored append: accepted (residual R-A3)");

    // W4: the same rollback once the anchor has advanced: refused.
    let mut l = lab(false, 2);
    let snap = l.snapshot("snap");
    l.seal("A00");
    l.roll_back_to(&snap);
    let e = rollback(l.restart());
    eprintln!("W4 rollback of an anchored append: {e}");

    // W5: crash during the anchor write leaves only its temporary file: accepted.
    let mut l = lab(false, 2);
    fs::write(l.anchor().path.with_extension("tmp"), b"{\"logical_q").unwrap();
    l.restart().unwrap();
    eprintln!("W5 torn temporary anchor file: accepted, anchor intact");

    // W6: the anchor itself damaged (outside the protocol): refused.
    let mut l = lab(false, 2);
    l.put_anchor(b"{\"logical_queue\":\"lab\",\"epoch_co");
    let e = rollback(l.restart());
    eprintln!("W6 damaged anchor: {e}");
}

#[test]
fn lost_anchor_recovery_sets_the_restore_barrier() {
    let mut l = lab(false, 3);
    l.admit("P00", 2);
    let r = recover_lost_anchor(
        &l.dir,
        &mut l.db,
        l.integrity.anchor.as_ref().unwrap(),
        None,
    );
    assert!(
        matches!(&r, Err(DError::RollbackSuspected(m)) if m.contains("anchor exists")),
        "{r:?}"
    );
    fs::remove_file(&l.anchor().path).unwrap();
    rollback(l.restart());
    l.close();
    l.db = open(&l.dir).unwrap();
    let anchor = l.integrity.anchor.clone().unwrap();
    let r = recover_lost_anchor(&l.dir, &mut l.db, &anchor, None).unwrap();
    eprintln!("lost-anchor recovery: {r:?}");
    assert!(restore_quarantined(&l.db).unwrap());
    l.restart().unwrap();
    // The barrier holds: the pending batch cannot be claimed.
    let claim = l.c.claim_next(&mut l.db, "P00", "w", 600_000);
    assert!(
        matches!(claim, Err(ClaimError::RestoreQuarantined)),
        "{:?}",
        claim.err()
    );
    // Recovery cannot see a rollback (the anchor that would show it is gone), which is
    // why it sets the barrier and is an Owner action.
}

#[test]
fn attestation_key_rotation_and_lost_key_recovery() {
    let mut l = lab(true, 2);
    // Rotation with the wrong old key changes nothing.
    let r = rotate_attestation_key(&mut l.db, &key("kx", 0x77), &key("k2", 0x22));
    assert!(matches!(r, Err(DError::Attestation(_))), "{r:?}");
    l.restart().unwrap();
    // Rotation with the old key: one transaction, old key refused afterwards.
    rotate_attestation_key(&mut l.db, &key("k1", 0x11), &key("k2", 0x22)).unwrap();
    let e = l.restart().unwrap_err();
    assert!(matches!(e, DError::Attestation(_)), "{e}");
    l.integrity.attestor = Some(key("k2", 0x22));
    // An attestation refusal records no sticky fault: every start re-checks the MAC.
    assert!(!fault_marker(&l.dir).exists());
    l.restart().unwrap();
    l.seal("A00");
    l.restart().unwrap();
    assert!(
        !restore_quarantined(&l.db).unwrap(),
        "rotation sets no barrier"
    );

    // Lost key: recovery refuses the old key id, then re-attests under a barrier.
    let anchor = l.integrity.anchor.clone().unwrap();
    let r = recover_lost_key(&l.dir, &mut l.db, &key("k2", 0x99), Some(&anchor));
    assert!(matches!(r, Err(DError::Attestation(_))), "{r:?}");
    let r = recover_lost_key(&l.dir, &mut l.db, &key("k3", 0x33), Some(&anchor)).unwrap();
    eprintln!("lost-key recovery: {r:?}");
    assert!(restore_quarantined(&l.db).unwrap());
    l.integrity.attestor = Some(key("k3", 0x33));
    l.restart().unwrap();

    // Lost-key recovery still checks the anchor: a rolled-back store is refused.
    let mut l = lab(true, 2);
    let snap = l.snapshot("snap");
    l.seal("A00");
    l.roll_back_to(&snap);
    let anchor = l.integrity.anchor.clone().unwrap();
    let r = recover_lost_key(&l.dir, &mut l.db, &key("k3", 0x33), Some(&anchor));
    assert!(matches!(r, Err(DError::RollbackSuspected(_))), "{r:?}");
    assert!(
        !restore_quarantined(&l.db).unwrap(),
        "refused recovery changes nothing"
    );
}
