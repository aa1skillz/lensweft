//! Round 3 (R3-1, E1): two-phase epoch start on a consistent snapshot.
//!
//! Phase 1 (`precheck_epoch`) runs without the write lock. It reads one consistent
//! snapshot of the active store (a read transaction on the live store, or a private
//! VACUUM INTO copy) and, for every live history segment in that snapshot's manifest,
//! does what `FullRelational` does: size, SHA-256, header and the relational audit
//! against the snapshot's carried keys. Spool segments and anything sealed after the
//! snapshot are left to phase 2.
//!
//! Phase 2 (`DCoordinator::start_epoch_prechecked`) is the ordinary epoch transaction
//! with `FullRelational`, except that a history segment phase 1 audited is not audited
//! again when (a) the live manifest chain still carries the snapshot's head at the
//! snapshot's last sequence (so rows 1..=through, their file hashes and their carried-key
//! commitments are identical), and (b) the file is re-bound: `Rehash` recomputes its
//! SHA-256 (strict: identical bytes and identical carried keys give an identical audit
//! result), `Stamp` compares the file identity recorded in phase 1 (device, inode, size,
//! modification and change times) and falls back to a full check on any difference.
//! Carried keys, commitments, KEY_AUDIT, `incomplete`, attestation and the anchor are
//! always checked in phase 2 on the live store.

use super::*;
use std::collections::BTreeSet;

/// File identity recorded by phase 1 just before and just after hashing a segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStamp {
    pub dev: u64,
    pub ino: u64,
    pub len: u64,
    pub mtime_ns: i128,
    pub ctime_ns: i128,
}

#[cfg(unix)]
pub fn stamp(path: &Path) -> std::io::Result<FileStamp> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(path)?;
    Ok(FileStamp {
        dev: m.dev(),
        ino: m.ino(),
        len: m.len(),
        mtime_ns: m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128,
        ctime_ns: m.ctime() as i128 * 1_000_000_000 + m.ctime_nsec() as i128,
    })
}

/// Windows: stable std exposes no file index, so the stamp is size plus creation and
/// last-write times only. Weaker than on Unix; `Stamp` is a PROPOSED option either way.
#[cfg(windows)]
pub fn stamp(path: &Path) -> std::io::Result<FileStamp> {
    use std::os::windows::fs::MetadataExt;
    let m = fs::metadata(path)?;
    Ok(FileStamp {
        dev: 0,
        ino: 0,
        len: m.len(),
        mtime_ns: m.last_write_time() as i128 * 100,
        ctime_ns: m.creation_time() as i128 * 100,
    })
}

/// Where phase 1 reads its snapshot of the active store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrecheckSource {
    /// A read transaction on the live store for the whole of phase 1. Under WAL it
    /// does not block writers; under DELETE it blocks every commit until it ends.
    Live,
    /// VACUUM INTO a private copy (a read transaction for the copy only), then verify
    /// the copy. Usable under both journal modes.
    Copy,
}

/// How phase 2 re-binds a history segment phase 1 audited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrecheckBind {
    /// Re-hash the file (strict; phase 2 costs what a HashOnly start costs).
    Rehash,
    /// Compare the phase-1 file identity (PROPOSED weaker binding, not the candidate).
    Stamp,
}

#[derive(Debug, Default, Clone)]
pub struct Precheck {
    /// Highest manifest sequence in the snapshot (0 when empty).
    pub through: i64,
    /// Chain head at `through`.
    pub head: Vec<u8>,
    /// History segments verified in full by phase 1, with their identity.
    pub files: BTreeMap<i64, FileStamp>,
    pub copy_us: u128,
    pub hash_us: u128,
    pub relational_us: u128,
    pub total_us: u128,
}

/// Phase 1. Fails closed on any integrity doubt in the snapshot, like `FullRelational`.
pub fn precheck_epoch(
    dir: &Path,
    db: &Connection,
    source: PrecheckSource,
) -> Result<Precheck, DError> {
    let start = Instant::now();
    let mut pre = match source {
        PrecheckSource::Live => {
            let tx = db.unchecked_transaction()?;
            let pre = precheck_snapshot(dir, &tx)?;
            drop(tx);
            pre
        }
        PrecheckSource::Copy => {
            let t = Instant::now();
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let tmp = std::env::temp_dir().join(format!(
                "f4d-precheck-{}-{nanos}.sqlite",
                std::process::id()
            ));
            db.execute("VACUUM INTO ?1", [tmp.to_string_lossy()])?;
            let copy_us = t.elapsed().as_micros();
            let result = (|| {
                let copy = Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                configure(&copy)?;
                super::karch::attach(&copy, dir)?;
                let tx = copy.unchecked_transaction()?;
                precheck_snapshot(dir, &tx)
            })();
            let _ = fs::remove_file(&tmp);
            let mut pre = result?;
            pre.copy_us = copy_us;
            pre
        }
    };
    pre.total_us = start.elapsed().as_micros();
    Ok(pre)
}

fn precheck_snapshot(dir: &Path, snap: &Connection) -> Result<Precheck, DError> {
    let logical = logical_queue(snap)?;
    let rows = verify_chain(snap, &logical)?;
    let mut pre = Precheck {
        through: rows.last().map_or(0, |r| r.seq),
        head: rows.last().map(|r| r.head.clone()).unwrap_or_default(),
        ..Precheck::default()
    };
    let sdir = segment_dir(dir);
    for r in rows.iter().filter(|r| r.kind == "history" && !r.retired) {
        let path = sdir.join(segment_name(&r.kind, r.seq, &r.sha));
        let before = stamp(&path)?;
        if before.len != r.bytes as u64 {
            return Err(DError::SegmentIntegrity(format!(
                "segment {}: size changed",
                r.seq
            )));
        }
        let t = Instant::now();
        if sha256_file(&path)?.as_slice() != r.sha.as_slice() {
            return Err(DError::SegmentIntegrity(format!(
                "segment {}: content changed",
                r.seq
            )));
        }
        pre.hash_us += t.elapsed().as_micros();
        let t = Instant::now();
        check_header(&open_segment(&path)?, r, &logical)?;
        audit_history_segment(&path, snap, r.seq)?;
        pre.relational_us += t.elapsed().as_micros();
        if stamp(&path)? == before {
            pre.files.insert(r.seq, before);
        }
    }
    Ok(pre)
}

/// The history sequences phase 2 may take from phase 1: all of them when the live chain
/// carries the snapshot head at `through`, none otherwise (the precheck is discarded and
/// phase 2 is a plain `FullRelational` start).
pub(crate) fn trusted_prefix(
    pre: Option<&Precheck>,
    rows: &[ManifestRow],
    report: &mut EpochReport,
) -> BTreeSet<i64> {
    let Some(pre) = pre else {
        return BTreeSet::new();
    };
    if pre.through == 0 {
        return BTreeSet::new();
    }
    let same = usize::try_from(pre.through - 1)
        .ok()
        .and_then(|i| rows.get(i))
        .is_some_and(|r| r.seq == pre.through && r.head == pre.head);
    if !same {
        report.precheck_discarded = true;
        return BTreeSet::new();
    }
    pre.files.keys().copied().collect()
}
