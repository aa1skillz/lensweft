//! Round 2 lane C (A9): cumulative sealed ledger per target.
//!
//! v1 rebuilt the expected ledger on every admission from the active verified
//! saves plus one carried `(count, digest)` row per sealed batch on the target
//! (O(sealed batches) B-tree reads, finding D-P2-4). Here the sealed part is kept
//! per target as one packed, sorted run of exactly the bytes `ledger_root` hashes
//! for each bucket, merged atomically in the rotation transaction that seals the
//! batches. Admission merges the active buckets into that run while hashing, so
//! the root is bit-for-bit the v1 root (`LedgerMode::Check` proves it on every
//! admission). The summary is derived state: epoch Bound/FullRelational rebuild it
//! from the carried keys and fail closed on any difference.

use super::{field, DError};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const ROOT_DOMAIN: &[u8] = b"lensweft:f4d:ledger-root:v1";

/// How admission computes the expected ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerMode {
    /// v1: one carried-key row per sealed batch.
    Scan,
    /// Round 2: packed cumulative summary per target.
    Summary,
    /// Both, and fail closed unless they are identical (oracle / test mode).
    Check,
}

impl LedgerMode {
    /// Lab default: `F4D_LEDGER=scan|summary|check`, otherwise `check`.
    pub fn from_env() -> Self {
        match super::profile::var("F4D_LEDGER").as_deref() {
            Ok("scan") => Self::Scan,
            Ok("summary") => Self::Summary,
            _ => Self::Check,
        }
    }
}

/// Append one bucket in hashed form: field(bucket) || count BE || digest.
pub fn pack_entry(out: &mut Vec<u8>, bucket: &str, count: i64, digest: &[u8; 32]) {
    out.extend_from_slice(&(bucket.len() as u64).to_be_bytes());
    out.extend_from_slice(bucket.as_bytes());
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(digest);
}

/// One packed entry: the bucket name and the byte range of the whole entry.
pub struct Entry<'a> {
    pub bucket: &'a [u8],
    pub count: i64,
    pub raw: &'a [u8],
}

/// Parse a packed run; fails on truncation, non-ascending or duplicate buckets.
pub fn entries(packed: &[u8]) -> Result<Vec<Entry<'_>>, DError> {
    let bad = |m: &str| DError::SegmentIntegrity(format!("target ledger summary: {m}"));
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < packed.len() {
        let start = at;
        let len = packed
            .get(at..at + 8)
            .map(|b| u64::from_be_bytes(b.try_into().unwrap()) as usize)
            .ok_or_else(|| bad("truncated"))?;
        at += 8;
        let bucket = packed.get(at..at + len).ok_or_else(|| bad("truncated"))?;
        at += len;
        let count = packed
            .get(at..at + 8)
            .map(|b| i64::from_be_bytes(b.try_into().unwrap()))
            .ok_or_else(|| bad("truncated"))?;
        at += 8 + 32;
        if at > packed.len() {
            return Err(bad("truncated"));
        }
        if let Some(prev) = out.last() {
            let prev: &Entry<'_> = prev;
            if prev.bucket >= bucket {
                return Err(bad("buckets not strictly ascending"));
            }
        }
        out.push(Entry {
            bucket,
            count,
            raw: &packed[start..at],
        });
    }
    Ok(out)
}

pub struct Summary {
    pub batches: i64,
    pub items: i64,
    pub through_seq: i64,
    pub packed: Vec<u8>,
}

pub fn read_summary(db: &Connection, target: &str) -> rusqlite::Result<Option<Summary>> {
    db.prepare_cached(
        "SELECT batches, items, through_seq, packed FROM d_target_ledger WHERE target_file_id=?1",
    )?
    .query_row([target], |r| {
        Ok(Summary {
            batches: r.get(0)?,
            items: r.get(1)?,
            through_seq: r.get(2)?,
            packed: r.get(3)?,
        })
    })
    .optional()
}

/// Merge newly sealed buckets of one target into its summary (same transaction as
/// the seal). A bucket already present is an integrity fault (duplicate seal).
pub fn merge_sealed(
    tx: &Connection,
    target: &str,
    seq: i64,
    new: &BTreeMap<String, (i64, [u8; 32])>,
) -> Result<(), DError> {
    if new.is_empty() {
        return Ok(());
    }
    let old = read_summary(tx, target)?.unwrap_or(Summary {
        batches: 0,
        items: 0,
        through_seq: 0,
        packed: Vec::new(),
    });
    if old.through_seq >= seq {
        return Err(DError::SegmentIntegrity(format!(
            "target ledger summary: segment {seq} already merged"
        )));
    }
    let existing = entries(&old.packed)?;
    let mut out = Vec::with_capacity(old.packed.len() + new.len() * 64);
    let mut it = new.iter().peekable();
    let (mut batches, mut items) = (old.batches, old.items);
    for e in &existing {
        while let Some((b, (n, d))) = it.peek() {
            match b.as_bytes().cmp(e.bucket) {
                std::cmp::Ordering::Less => {
                    pack_entry(&mut out, b, *n, d);
                    batches += 1;
                    items += *n;
                    it.next();
                }
                std::cmp::Ordering::Equal => {
                    return Err(DError::SegmentIntegrity(format!(
                        "target ledger summary: bucket {b} sealed twice"
                    )))
                }
                std::cmp::Ordering::Greater => break,
            }
        }
        out.extend_from_slice(e.raw);
    }
    for (b, (n, d)) in it {
        pack_entry(&mut out, b, *n, d);
        batches += 1;
        items += *n;
    }
    let sha: [u8; 32] = Sha256::digest(&out).into();
    tx.execute(
        "INSERT INTO d_target_ledger (target_file_id,batches,items,through_seq,packed,packed_sha256)
         VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(target_file_id) DO UPDATE SET batches=excluded.batches, items=excluded.items,
           through_seq=excluded.through_seq, packed=excluded.packed, packed_sha256=excluded.packed_sha256",
        params![target, batches, items, seq, out, sha.to_vec()],
    )?;
    Ok(())
}

/// Expected ledger root from the active buckets and the target's packed summary.
/// Identical bytes to `ledger_root(active ∪ sealed)`.
pub fn summary_root(
    db: &Connection,
    target: &str,
    active: &BTreeMap<String, (i64, [u8; 32])>,
) -> Result<[u8; 32], DError> {
    let mut hash = Sha256::new();
    hash.update(ROOT_DOMAIN);
    let packed = read_summary(db, target)?
        .map(|s| s.packed)
        .unwrap_or_default();
    if active.is_empty() {
        entries(&packed)?; // structure check (cheap, no hashing)
        hash.update(&packed);
        return Ok(hash.finalize().into());
    }
    let mut it = active.iter().peekable();
    for e in entries(&packed)? {
        while let Some((b, (n, d))) = it.peek() {
            match b.as_bytes().cmp(e.bucket) {
                std::cmp::Ordering::Less => {
                    field(&mut hash, b);
                    hash.update(n.to_be_bytes());
                    hash.update(d);
                    it.next();
                }
                std::cmp::Ordering::Equal => {
                    return Err(DError::SegmentIntegrity(format!(
                        "ledger bucket {b} is both active and sealed"
                    )))
                }
                std::cmp::Ordering::Greater => break,
            }
        }
        hash.update(e.raw);
    }
    for (b, (n, d)) in it {
        field(&mut hash, b);
        hash.update(n.to_be_bytes());
        hash.update(d);
    }
    Ok(hash.finalize().into())
}

/// Epoch audit: rebuild every target's summary from the carried keys (one ordered
/// index scan) and compare row for row. Returns the number of targets checked.
pub fn verify_target_ledgers(db: &Connection) -> Result<usize, DError> {
    // Round 3: A9 is opt-in; a store created without it has nothing to compare.
    if super::ledger_table(db)? != Some(true) {
        return Ok(0);
    }
    let bad = |m: String| DError::SegmentIntegrity(format!("target ledger summary: {m}"));
    let mut want: BTreeMap<String, (i64, i64, i64, Vec<u8>)> = BTreeMap::new();
    {
        let mut stmt = db.prepare(&super::karch::kq(
            db,
            "SELECT target_file_id, queue_id, ledger_count, ledger_sha256, segment_seq
               FROM d_batch_key INDEXED BY d_batch_key_sealed_target
              WHERE state='sealed' ORDER BY target_file_id, queue_id",
        )?)?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let count: i64 = r.get(2)?;
            if count <= 0 {
                continue;
            }
            let digest: Vec<u8> = r.get(3)?;
            let digest: [u8; 32] = digest
                .try_into()
                .map_err(|_| bad("carried digest length".into()))?;
            let w = want
                .entry(r.get(0)?)
                .or_insert_with(|| (0, 0, 0, Vec::new()));
            w.0 += 1;
            w.1 += count;
            w.2 = w.2.max(r.get(4)?);
            pack_entry(&mut w.3, &r.get::<_, String>(1)?, count, &digest);
        }
    }
    let mut stmt = db.prepare(
        "SELECT target_file_id,batches,items,through_seq,packed,packed_sha256 FROM d_target_ledger",
    )?;
    let mut rows = stmt.query([])?;
    let mut seen = 0usize;
    while let Some(r) = rows.next()? {
        let target: String = r.get(0)?;
        let Some((batches, items, max_seq, packed)) = want.get(&target) else {
            return Err(bad(format!("{target}: summary without sealed history")));
        };
        let (b, i, through, p, sha): (i64, i64, i64, Vec<u8>, Vec<u8>) =
            (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
        if b != *batches || i != *items || p != *packed {
            return Err(bad(format!("{target}: differs from the carried keys")));
        }
        if through < *max_seq {
            return Err(bad(format!("{target}: behind the carried keys")));
        }
        if sha.as_slice() != Sha256::digest(&p).as_slice() {
            return Err(bad(format!("{target}: packed digest")));
        }
        seen += 1;
    }
    if seen != want.len() {
        return Err(bad(format!(
            "{} targets with sealed history have no summary",
            want.len() - seen
        )));
    }
    Ok(seen)
}
