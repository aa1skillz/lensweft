//! Round 3 (R3-3): anchor provisioning, missing-anchor policy, key rotation and the
//! two recovery paths (lost anchor, lost attestation key). Experimental, test-lab only.
//!
//! Rules (PROPOSED contract, not adopted):
//! - The anchor is provisioned once, create-new, when the store is created or enrolled.
//!   With `AnchorMissing::Refuse` an epoch start fails closed when the anchor file is
//!   missing (Round 2 created it lazily, so deleting it silently disabled the check).
//! - A store whose anchor or key is lost cannot be told apart from a rolled-back or
//!   consistently forged one. Recovery is therefore an Owner action that verifies the
//!   store in full relationally and sets the Format 4 restore barrier
//!   (`employee_queue_restore_quarantine_v1`) and a fresh coordinator epoch in the same
//!   transaction, exactly as a restore does. The barrier is permanent here, as in Format 4.
//! - Key rotation with the old key is an ordinary operation: one transaction checks the
//!   attestation under the old key and writes it under the new key, so a crash leaves
//!   either the old or the new attestation, never neither.

use std::fs;
use std::io::Write;

use rusqlite::Connection;

use super::*;

/// What an epoch start does when the configured anchor file does not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnchorMissing {
    /// Round 2 behaviour: treat the store as not yet anchored and create the anchor
    /// after the start (fail-open if the anchor is deleted).
    #[default]
    Create,
    /// Round 3 candidate: refuse; the anchor must be provisioned explicitly.
    Refuse,
}

impl Anchor {
    /// Create the anchor; fails if it already exists. The record is written to a
    /// temporary file, synced, then published with a hard link (create-new, atomic),
    /// so a crash leaves either no anchor or a complete one.
    pub fn provision(&self, s: &AnchorState) -> Result<(), DError> {
        if fs::symlink_metadata(&self.path).is_ok() {
            return Err(DError::RollbackSuspected("anchor already exists".into()));
        }
        let tmp = self
            .path
            .with_extension(format!("provision-{}", std::process::id()));
        let _ = fs::remove_file(&tmp);
        {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            let v = serde_json::json!({"logical_queue": s.logical_queue, "epoch_counter": s.epoch_counter, "segments": s.segments, "head": s.head});
            f.write_all(v.to_string().as_bytes())?;
            f.sync_all()?;
        }
        let linked = fs::hard_link(&tmp, &self.path);
        let _ = fs::remove_file(&tmp);
        linked.map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                DError::RollbackSuspected("anchor already exists".into())
            } else {
                DError::Io(e)
            }
        })?;
        if let Some(p) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fsync_dir(p)?;
        }
        Ok(())
    }

    /// True when the anchor file exists (readable or not).
    pub fn exists(&self) -> bool {
        fs::symlink_metadata(&self.path).is_ok()
    }
}

/// Provision the anchor from the store's current state (at create or enrolment).
pub fn provision_anchor(db: &Connection, anchor: &Anchor) -> Result<AnchorState, DError> {
    let s = anchor_state(db)?;
    anchor.provision(&s)?;
    Ok(s)
}

/// Report of a recovery action.
#[derive(Debug, Default, Clone)]
pub struct RecoveryReport {
    pub verify_us: u128,
    pub total_us: u128,
    pub segments: usize,
    pub state: Option<AnchorState>,
}

/// Full relational verification inside `tx`; refuses leftovers (start an epoch first).
fn verify_for_recovery(
    dir: &Path,
    tx: &Connection,
    report: &mut RecoveryReport,
) -> Result<(), DError> {
    if incomplete(tx)? {
        return Err(ClaimError::IncompleteHistory.into());
    }
    let t = Instant::now();
    let mut e = EpochReport::default();
    verify_segments(dir, tx, EpochCheck::FullRelational, &mut e)?;
    if !e.leftovers.is_empty() {
        return Err(DError::RollbackSuspected(
            "unreferenced segment files present; recover them before re-anchoring".into(),
        ));
    }
    report.verify_us = t.elapsed().as_micros();
    report.segments = e.segments;
    Ok(())
}

fn set_barrier(tx: &Connection) -> Result<(), DError> {
    tx.execute(
        "INSERT INTO employee_queue_restore_quarantine_v1(id) VALUES(1) ON CONFLICT(id) DO NOTHING",
        [],
    )?;
    tx.execute(
        "INSERT INTO employee_queue_coordinator_v1 (id, epoch) VALUES (1, lower(hex(randomblob(16))))
         ON CONFLICT(id) DO UPDATE SET epoch=excluded.epoch",
        [],
    )?;
    Ok(())
}

/// Owner action after the anchor file was lost: refuses if the anchor exists, verifies
/// the store in full (and the attestation when a key is given), sets the restore barrier
/// and a fresh coordinator epoch, then provisions a new anchor for that state.
/// Crash before the commit: nothing changed, the anchor is still missing (retry).
/// Crash after the commit, before the anchor: barrier set, anchor missing (retry; the
/// barrier is idempotent).
pub fn recover_lost_anchor(
    dir: &Path,
    db: &mut Connection,
    anchor: &Anchor,
    attestor: Option<&Attestor>,
) -> Result<RecoveryReport, DError> {
    let start = Instant::now();
    if anchor.exists() {
        return Err(DError::RollbackSuspected(
            "anchor exists; recovery is only for a lost anchor".into(),
        ));
    }
    let mut report = RecoveryReport::default();
    let state = {
        let tx = write_tx(db)?;
        verify_for_recovery(dir, &tx, &mut report)?;
        check_attestation(&tx, attestor)?;
        set_barrier(&tx)?;
        let s = anchor_state(&tx)?;
        tx.commit()?;
        s
    };
    anchor.provision(&state)?;
    report.state = Some(state);
    report.total_us = start.elapsed().as_micros();
    Ok(report)
}

/// Rotate the attestation key: one transaction checks the attestation under `old` and
/// writes it under `new`.
pub fn rotate_attestation_key(
    db: &mut Connection,
    old: &Attestor,
    new: &Attestor,
) -> Result<(), DError> {
    if old.key_id == new.key_id {
        return Err(DError::Attestation("new key must have a new key id".into()));
    }
    let tx = write_tx(db)?;
    check_attestation(&tx, Some(old))?;
    write_attestation(&tx, new)?;
    tx.commit()?;
    Ok(())
}

/// Owner action after the attestation key was lost: verifies the store in full
/// relationally (consistency only: without the key a consistent forgery cannot be ruled
/// out), sets the restore barrier and a fresh coordinator epoch, and attests the store
/// under `new`, all in one transaction. With an anchor configured, the anchor must
/// already accept the store's state (rollback is checked; authenticity is not).
pub fn recover_lost_key(
    dir: &Path,
    db: &mut Connection,
    new: &Attestor,
    anchor: Option<&Anchor>,
) -> Result<RecoveryReport, DError> {
    let start = Instant::now();
    let mut report = RecoveryReport::default();
    let tx = write_tx(db)?;
    let attested: bool = tx.query_row(
        "SELECT attest_mac IS NOT NULL FROM d_state WHERE id=1",
        [],
        |r| r.get(0),
    )?;
    if !attested {
        return Err(DError::Attestation(
            "store is not attested; use enroll_attestation".into(),
        ));
    }
    let key_id: String = tx.query_row("SELECT attest_key_id FROM d_state WHERE id=1", [], |r| {
        r.get(0)
    })?;
    if key_id == new.key_id {
        return Err(DError::Attestation("new key must have a new key id".into()));
    }
    verify_for_recovery(dir, &tx, &mut report)?;
    if let Some(anchor) = anchor {
        let (counter, logical): (i64, String) = tx.query_row(
            "SELECT epoch_counter, logical_queue FROM d_state WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let rows = manifest(&tx)?;
        match anchor.read()? {
            Some(s) => check_anchor(&s, &logical, counter, &rows)?,
            None => return Err(DError::RollbackSuspected("anchor missing".into())),
        }
    }
    set_barrier(&tx)?;
    write_attestation(&tx, new)?;
    report.state = Some(anchor_state(&tx)?);
    tx.commit()?;
    report.total_us = start.elapsed().as_micros();
    Ok(report)
}
