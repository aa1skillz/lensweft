//! Round 2, lane R2-A (EXPERIMENTAL, test-lab only): binding carried keys, ledger
//! digests and segment identity into integrity evidence.
//!
//! Three layers, each with a different trust assumption:
//! 1. Binding (unkeyed). Every manifest row carries `keys_sha256`, a commitment to
//!    every carried key its file holds (ledger count and digest included). The
//!    commitment is part of the chain head and is also written into the file's own
//!    header before the file is hashed. A change to one carried key that leaves the
//!    catalog as it was is caught by recomputing the commitment. Anyone who can write
//!    the directory and knows the algorithm can recompute everything, so this layer
//!    detects inconsistency, not a deliberate forger.
//! 2. Attestation (keyed, optional). `d_state.attest_*` (Round 3; `d_attest` in Round 2) holds an HMAC-SHA256 over the logical
//!    queue, epoch counter, segment count and chain head. The key lives outside the
//!    queue directory. A consistent rewrite of catalog and files by anyone without the
//!    key is detected. A replay of an older, validly attested state is not.
//! 3. Anchor (external, optional). With `anchor_every_append` the external anchor
//!    advances after every manifest append, not only at epoch start (D-P2-2), so a
//!    rollback of the directory or of the active store to before the last append is
//!    detected at the next epoch.

use super::*;
use std::sync::Mutex;

const KEYS_DOMAIN: &[u8] = b"lensweft:f4d:segment-keys:v1";
const ATTEST_DOMAIN: &[u8] = b"lensweft:f4d:attest:v1";

/// One carried batch key in canonical form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedKey {
    pub queue_id: String,
    pub target_file_id: String,
    pub process_id: String,
    pub intent_id: String,
    pub period_id: String,
    pub source_sha256: Vec<u8>,
    pub request_sha256: Vec<u8>,
    pub item_count: i64,
    pub item_lo: i64,
    pub item_hi: i64,
    /// Sealed keys carry (count, digest); spooled keys carry none.
    pub ledger: Option<(i64, Vec<u8>)>,
}

fn blob(h: &mut Sha256, b: &[u8]) {
    h.update((b.len() as u64).to_be_bytes());
    h.update(b);
}

/// Commitment to the carried keys of one segment. Keys are hashed in byte order
/// of queue_id (SQLite BINARY collation gives the same order).
pub fn keys_commitment(logical: &str, seq: i64, kind: &str, keys: &mut [CarriedKey]) -> [u8; 32] {
    keys.sort_by(|a, b| a.queue_id.as_bytes().cmp(b.queue_id.as_bytes()));
    let mut h = Sha256::new();
    h.update(KEYS_DOMAIN);
    field(&mut h, logical);
    h.update(seq.to_be_bytes());
    field(&mut h, kind);
    h.update((keys.len() as u64).to_be_bytes());
    for k in keys.iter() {
        for v in [
            &k.queue_id,
            &k.target_file_id,
            &k.process_id,
            &k.intent_id,
            &k.period_id,
        ] {
            field(&mut h, v);
        }
        blob(&mut h, &k.source_sha256);
        blob(&mut h, &k.request_sha256);
        h.update(k.item_count.to_be_bytes());
        h.update(k.item_lo.to_be_bytes());
        h.update(k.item_hi.to_be_bytes());
        match &k.ledger {
            None => h.update([0u8]),
            Some((n, d)) => {
                h.update([1u8]);
                h.update(n.to_be_bytes());
                blob(&mut h, d);
            }
        }
    }
    h.finalize().into()
}

pub(crate) const KEY_COLS: &str = "queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,item_lo,item_hi,ledger_count,ledger_sha256";

fn read_key(r: &Row<'_>, at: usize) -> rusqlite::Result<CarriedKey> {
    let count: Option<i64> = r.get(at + 10)?;
    let digest: Option<Vec<u8>> = r.get(at + 11)?;
    Ok(CarriedKey {
        queue_id: r.get(at)?,
        target_file_id: r.get(at + 1)?,
        process_id: r.get(at + 2)?,
        intent_id: r.get(at + 3)?,
        period_id: r.get(at + 4)?,
        source_sha256: r.get(at + 5)?,
        request_sha256: r.get(at + 6)?,
        item_count: r.get(at + 7)?,
        item_lo: r.get(at + 8)?,
        item_hi: r.get(at + 9)?,
        ledger: match (count, digest) {
            (Some(n), Some(d)) => Some((n, d)),
            _ => None,
        },
    })
}

/// Carried keys that point at one segment (indexed read).
pub fn carried_keys(db: &Connection, seq: i64) -> rusqlite::Result<Vec<CarriedKey>> {
    let mut stmt = db.prepare_cached(&super::karch::kq(
        db,
        &format!(
            "SELECT {KEY_COLS} FROM d_batch_key INDEXED BY d_batch_key_state
         WHERE state IN ('spooled','sealed') AND segment_seq=?1"
        ),
    )?)?;
    let rows = stmt.query_map([seq], |r| read_key(r, 0))?.collect();
    rows
}

/// Commitments recomputed from every carried key that points at a segment, in one
/// ordered scan (O(carried keys)).
pub fn all_commitments(
    db: &Connection,
    logical: &str,
) -> rusqlite::Result<BTreeMap<i64, [u8; 32]>> {
    let sql = super::karch::kq(
        db,
        &format!(
            "SELECT segment_seq,{KEY_COLS} FROM d_batch_key INDEXED BY d_batch_key_state
         WHERE state IN ('spooled','sealed') ORDER BY state, segment_seq"
        ),
    )?
    .into_owned();
    commitments_from(db, logical, &sql)
}

/// Round 9 (D34): `all_commitments` over the rows of `sql` (segment_seq, then the key
/// columns, ordered by state and segment).
pub(crate) fn commitments_from(
    db: &Connection,
    logical: &str,
    sql: &str,
) -> rusqlite::Result<BTreeMap<i64, [u8; 32]>> {
    let kinds: BTreeMap<i64, String> = manifest(db)?.into_iter().map(|r| (r.seq, r.kind)).collect();
    let mut stmt = db.prepare_cached(sql)?;
    let mut rows = stmt.query([])?;
    let mut out = BTreeMap::new();
    let mut cur: Option<(i64, Vec<CarriedKey>)> = None;
    let flush = |cur: Option<(i64, Vec<CarriedKey>)>, out: &mut BTreeMap<i64, [u8; 32]>| {
        if let Some((seq, mut keys)) = cur {
            let kind = kinds.get(&seq).map(String::as_str).unwrap_or("?");
            let c = keys_commitment(logical, seq, kind, &mut keys);
            // One segment's keys in two state ranges is never valid: poison it (fail closed).
            let c = if out.contains_key(&seq) {
                [0xff; 32]
            } else {
                c
            };
            out.insert(seq, c);
        }
    };
    while let Some(r) = rows.next()? {
        let seq: i64 = r.get(0)?;
        let key = read_key(r, 1)?;
        match &mut cur {
            Some((s, keys)) if *s == seq => keys.push(key),
            _ => {
                flush(cur.take(), &mut out);
                cur = Some((seq, vec![key]));
            }
        }
    }
    flush(cur, &mut out);
    Ok(out)
}

/// Keys as derived from a segment file's own rows. History keys carry the ledger
/// digest derived from the file's verified saves, exactly as rotation seals them.
pub fn derived_keys(seg: &Connection, kind: &str) -> rusqlite::Result<Vec<CarriedKey>> {
    let ledgers = if kind == "history" {
        segment_ledgers(seg)?
    } else {
        BTreeMap::new()
    };
    let mut stmt = seg.prepare(
        "SELECT queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,
            (SELECT min(id) FROM employee_work_item_v1 i WHERE i.queue_id=b.queue_id),
            (SELECT max(id) FROM employee_work_item_v1 i WHERE i.queue_id=b.queue_id)
         FROM employee_batch_v1 b ORDER BY queue_id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let q: String = r.get(0)?;
            let ledger = (kind == "history").then(|| {
                let (n, d) = ledgers
                    .get(&q)
                    .cloned()
                    .unwrap_or((0, Sha256::new().finalize().into()));
                (n, d.to_vec())
            });
            Ok(CarriedKey {
                queue_id: q,
                target_file_id: r.get(1)?,
                process_id: r.get(2)?,
                intent_id: r.get(3)?,
                period_id: r.get(4)?,
                source_sha256: r.get(5)?,
                request_sha256: r.get(6)?,
                item_count: r.get(7)?,
                item_lo: r.get::<_, Option<i64>>(8)?.unwrap_or(0),
                item_hi: r.get::<_, Option<i64>>(9)?.unwrap_or(-1),
                ledger,
            })
        })?
        .collect();
    rows
}

pub(crate) fn logical_queue(db: &Connection) -> rusqlite::Result<String> {
    db.query_row("SELECT logical_queue FROM d_state", [], |r| r.get(0))
}

/// Header check of one file that the caller has already verified by SHA-256.
pub(crate) fn check_header(
    seg: &Connection,
    row: &ManifestRow,
    logical: &str,
) -> Result<(), DError> {
    let (seq, kind, lq, keys): (i64, String, String, Option<Vec<u8>>) = seg.query_row(
        "SELECT seq,kind,logical_queue,keys_sha256 FROM d_segment_header",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    if seq != row.seq
        || kind != row.kind
        || lq != logical
        || keys.as_deref() != Some(row.keys.as_slice())
    {
        return Err(DError::SegmentIntegrity(format!(
            "segment {}: header disagrees with the manifest",
            row.seq
        )));
    }
    Ok(())
}

/// Binding of one live, hash-verified segment: carried keys -> manifest
/// commitment -> the file's own header. O(keys in that segment).
pub(crate) fn verify_binding(
    db: &Connection,
    path: &Path,
    row: &ManifestRow,
    logical: &str,
) -> Result<(), DError> {
    let mut keys = carried_keys(db, row.seq)?;
    if keys_commitment(logical, row.seq, &row.kind, &mut keys).as_slice() != row.keys.as_slice() {
        return Err(DError::SegmentIntegrity(format!(
            "segment {}: carried keys disagree with the manifest commitment",
            row.seq
        )));
    }
    check_header(&open_segment(path)?, row, logical)
}

/// Recompute every live segment's commitment from the carried keys and compare it
/// with the (chain-verified) manifest. O(carried keys); no file reads.
pub(crate) fn verify_commitments(
    db: &Connection,
    rows: &[ManifestRow],
    logical: &str,
) -> Result<(), DError> {
    let got = all_commitments(db, logical)?;
    for r in rows.iter().filter(|r| !r.retired) {
        if got.get(&r.seq).map(|c| c.as_slice()) != Some(r.keys.as_slice()) {
            return Err(DError::SegmentIntegrity(format!(
                "segment {}: carried keys disagree with the manifest commitment",
                r.seq
            )));
        }
    }
    // Keys may only point at live segments (promoted spool keys point at none).
    if got
        .keys()
        .any(|s| !rows.iter().any(|r| r.seq == *s && !r.retired))
    {
        return Err(DError::SegmentIntegrity(
            "carried key points at no live segment".into(),
        ));
    }
    Ok(())
}

/// Recheck the manifest chain (O(segments), no file reads).
pub(crate) fn verify_chain(db: &Connection, logical: &str) -> Result<Vec<ManifestRow>, DError> {
    let rows = manifest(db)?;
    let mut prev = vec![0u8; 32];
    for (i, r) in rows.iter().enumerate() {
        if r.seq != i as i64 + 1 {
            return Err(DError::SegmentIntegrity("manifest sequence gap".into()));
        }
        let head = chain_head_row(logical, &prev, r);
        if head.as_slice() != r.head.as_slice() || r.prev.as_slice() != prev.as_slice() {
            return Err(DError::SegmentIntegrity(format!(
                "manifest chain broken at {}",
                r.seq
            )));
        }
        prev = r.head.clone();
    }
    Ok(rows)
}

// ------------------------------------------------------------------ attestation

/// HMAC-SHA256 (RFC 2104) over the offline `sha2` crate; checked against RFC 4231.
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k0 = [0u8; 64];
    if key.len() > 64 {
        k0[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k0[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k0[i];
        opad[i] ^= k0[i];
    }
    let inner = Sha256::new()
        .chain_update(ipad)
        .chain_update(msg)
        .finalize();
    Sha256::new()
        .chain_update(opad)
        .chain_update(inner)
        .finalize()
        .into()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Attestation key held outside the queue directory (test: a separate file; a
/// production design would use an OS key store, NOT TESTED on Windows 11).
#[derive(Clone)]
pub struct Attestor {
    pub key_id: String,
    key: Vec<u8>,
}
impl fmt::Debug for Attestor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Attestor({})", self.key_id)
    }
}
impl Attestor {
    pub fn new(key_id: &str, key: &[u8]) -> Self {
        assert!(key.len() >= 32, "attestation key must be at least 32 bytes");
        Self {
            key_id: key_id.into(),
            key: key.to_vec(),
        }
    }
    pub fn from_file(key_id: &str, path: &Path) -> Result<Self, DError> {
        let key = fs::read(path)?;
        if key.len() < 32 {
            return Err(DError::Attestation(
                "attestation key shorter than 32 bytes".into(),
            ));
        }
        Ok(Self::new(key_id, &key))
    }
    fn mac(&self, s: &AttestState) -> [u8; 32] {
        let mut m = Vec::with_capacity(128);
        m.extend_from_slice(ATTEST_DOMAIN);
        for v in [self.key_id.as_bytes(), s.logical.as_bytes()] {
            m.extend_from_slice(&(v.len() as u64).to_be_bytes());
            m.extend_from_slice(v);
        }
        m.extend_from_slice(&s.epoch_counter.to_be_bytes());
        m.extend_from_slice(&s.segments.to_be_bytes());
        m.extend_from_slice(&s.head);
        hmac_sha256(&self.key, &m)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AttestState {
    logical: String,
    epoch_counter: i64,
    segments: i64,
    head: Vec<u8>,
}

pub(crate) fn attest_state(db: &Connection) -> rusqlite::Result<AttestState> {
    db.query_row(
        "SELECT logical_queue, epoch_counter, (SELECT count(*) FROM d_segment),
                COALESCE((SELECT head FROM d_segment ORDER BY seq DESC LIMIT 1), zeroblob(32))
         FROM d_state WHERE id=1",
        [],
        |r| {
            Ok(AttestState {
                logical: r.get(0)?,
                epoch_counter: r.get(1)?,
                segments: r.get(2)?,
                head: r.get(3)?,
            })
        },
    )
}

pub(crate) fn write_attestation(db: &Connection, a: &Attestor) -> rusqlite::Result<()> {
    let s = attest_state(db)?;
    db.execute(
        "UPDATE d_state SET attest_key_id=?1, attest_epoch=?2, attest_segments=?3, attest_head=?4,
            attest_mac=?5 WHERE id=1",
        params![
            a.key_id,
            s.epoch_counter,
            s.segments,
            s.head,
            a.mac(&s).to_vec()
        ],
    )?;
    Ok(())
}

/// Fails closed when the store is attested and no key is given, when an attested
/// store's row is missing, or when the stored MAC does not cover the current state.
pub(crate) fn check_attestation(db: &Connection, a: Option<&Attestor>) -> Result<(), DError> {
    let row: Option<(String, i64, i64, Vec<u8>, Vec<u8>)> = db
        .query_row(
            "SELECT attest_key_id,attest_epoch,attest_segments,attest_head,attest_mac
             FROM d_state WHERE id=1 AND attest_mac IS NOT NULL",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let s = attest_state(db)?;
    match (row, a) {
        (None, None) => Ok(()),
        (Some(_), None) => Err(DError::Attestation(
            "store is attested; the attestation key is required".into(),
        )),
        (None, Some(_)) if s.segments == 0 && s.epoch_counter == 0 => Ok(()),
        (None, Some(_)) => Err(DError::Attestation("attestation row missing".into())),
        (Some((kid, counter, segments, head, mac)), Some(a)) => {
            if kid != a.key_id {
                return Err(DError::Attestation("attested with another key".into()));
            }
            if counter != s.epoch_counter || segments != s.segments || head != s.head {
                return Err(DError::Attestation(
                    "attested state differs from the catalog".into(),
                ));
            }
            if !ct_eq(&mac, &a.mac(&s)) {
                return Err(DError::Attestation(
                    "attestation MAC does not verify".into(),
                ));
            }
            Ok(())
        }
    }
}

/// Attest an existing store after a full relational verification.
pub fn enroll_attestation(dir: &Path, db: &mut Connection, a: &Attestor) -> Result<(), DError> {
    let tx = write_tx(db)?;
    if tx
        .prepare("SELECT 1 FROM d_state WHERE attest_mac IS NOT NULL")?
        .exists([])?
    {
        return Err(DError::Attestation("store is already attested".into()));
    }
    let mut report = EpochReport::default();
    verify_segments(dir, &tx, EpochCheck::FullRelational, &mut report)?;
    if !report.leftovers.is_empty() {
        return Err(DError::Attestation(
            "start an epoch before enrolling".into(),
        ));
    }
    write_attestation(&tx, a)?;
    tx.commit()?;
    Ok(())
}

// ------------------------------------------------------------------ configuration

/// Integrity configuration for an epoch and everything it runs.
#[derive(Debug, Clone)]
pub struct Integrity {
    pub anchor: Option<Anchor>,
    /// Advance the anchor after every manifest append, not only at epoch start.
    pub anchor_every_append: bool,
    pub attestor: Option<Attestor>,
    /// Round 3 (R3-3): what an epoch start does when the anchor file is missing.
    pub anchor_missing: AnchorMissing,
    /// Round 4 (R4-A3, EXPERIMENTAL): write-ahead anchor intent. Needs `anchor` and
    /// `anchor_every_append`; see `intent_anchor`.
    pub anchor_intent: bool,
}

impl Default for Integrity {
    /// `anchor_intent` follows the lab switch `F4D_ANCHOR_INTENT=1` (Round 4 candidate
    /// profile); everything else is off.
    fn default() -> Self {
        Integrity {
            anchor: None,
            anchor_every_append: false,
            attestor: None,
            anchor_missing: AnchorMissing::default(),
            anchor_intent: super::profile::var("F4D_ANCHOR_INTENT").as_deref() == Ok("1"),
        }
    }
}

// ------------------------------------------------------- R4-A3 write-ahead intent
//
// Round 3 committed an append, then advanced the anchor. A crash in between left the
// store one append ahead of the anchor; the next start accepted that, and so it also
// accepted a rollback of exactly that append (residual R-A3).
//
// With the intent, every append (rotation, spooled admission) and every epoch start:
//   1. inside its write transaction, records {confirmed: state before, pending: state
//      after} in the anchor (durable) and sets `d_state.anchor_pending`;
//   2. commits;
//   3. in a new write transaction, confirms: anchor := state after, flag cleared;
//   4. only then returns success.
// Any other write transaction that finds the flag set confirms first (step 3) before it
// writes, so nothing is acknowledged on top of an unconfirmed append.
// At a start, a store equal to `pending` finishes the confirmation; a store equal to
// `confirmed` with a pending intent means the append never committed or was rolled back
// before anyone was told it succeeded: accepted and reported (`anchor_unconfirmed`),
// never silent. Every other state, including a store ahead of the anchor without a
// matching intent, is refused. All anchor writes happen under the store's write lock.

/// The anchor to keep with the write-ahead protocol, when it is on.
pub(crate) fn intent_anchor(i: &Integrity) -> Option<&Anchor> {
    match &i.anchor {
        Some(a) if i.anchor_intent && i.anchor_every_append => Some(a),
        _ => None,
    }
}

fn pending_flag(tx: &Connection) -> rusqlite::Result<bool> {
    tx.prepare_cached("SELECT anchor_pending FROM d_state WHERE id=1")?
        .query_row([], |r| r.get::<_, i64>(0))
        .map(|v| v != 0)
}

fn set_pending_flag(tx: &Connection, on: bool) -> rusqlite::Result<()> {
    tx.prepare_cached("UPDATE d_state SET anchor_pending=?1 WHERE id=1")?
        .execute([on as i64])
        .map(|_| ())
}

/// Inside a write transaction: if the last committed append or start is not confirmed
/// in the anchor yet, confirm it now (under this lock the store is exactly that state)
/// and clear the flag in this transaction. Returns whether it confirmed anything.
pub(crate) fn settle(tx: &Connection, anchor: &Anchor) -> Result<bool, DError> {
    if !pending_flag(tx)? {
        return Ok(false);
    }
    let s = anchor_state(tx)?;
    let _g = ANCHOR_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let Some((confirmed, pending)) = anchor.read_record()? else {
        return Err(DError::RollbackSuspected(
            "anchor missing while an append waits for confirmation".into(),
        ));
    };
    if pending.as_ref() != Some(&s) && confirmed != s {
        return Err(DError::RollbackSuspected(
            "store matches neither the confirmed nor the pending anchor state".into(),
        ));
    }
    anchor.write_full(&s, None, false)?;
    set_pending_flag(tx, false)?;
    Ok(true)
}

/// Before committing an append or start: the anchor must hold exactly `before`, with no
/// intent; write {confirmed: before, pending: after} durably and set the flag.
pub(crate) fn intend(
    tx: &Connection,
    anchor: &Anchor,
    before: &AnchorState,
    after: &AnchorState,
) -> Result<(), DError> {
    let _g = ANCHOR_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    match anchor.read_record()? {
        Some((confirmed, None)) if &confirmed == before => {}
        Some(_) => {
            return Err(DError::RollbackSuspected(
                "anchor does not hold the store's confirmed state".into(),
            ))
        }
        None => {
            return Err(DError::RollbackSuspected(
                "anchor missing; provision it or recover it (Owner action)".into(),
            ))
        }
    }
    anchor.write_full(before, Some(after), false)?;
    set_pending_flag(tx, true)?;
    Ok(())
}

/// After the commit: confirm in a new write transaction (serialised with every other
/// writer by the store's write lock). A writer that got there first already confirmed.
pub(crate) fn confirm(db: &mut Connection, anchor: &Anchor) -> Result<(), DError> {
    let tx = write_tx(db)?;
    settle(&tx, anchor)?;
    tx.commit()?;
    Ok(())
}

static ANCHOR_LOCK: Mutex<()> = Mutex::new(());

impl Anchor {
    /// Write the anchor only if it moves forward (concurrent writers never regress it).
    pub fn advance(&self, s: &AnchorState) -> Result<(), DError> {
        let _g = ANCHOR_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(cur) = self.read()? {
            if cur.logical_queue == s.logical_queue
                && (cur.epoch_counter, cur.segments) >= (s.epoch_counter, s.segments)
            {
                return Ok(());
            }
        }
        self.write(s)
    }
}

pub(crate) fn anchor_state(db: &Connection) -> rusqlite::Result<AnchorState> {
    let s = attest_state(db)?;
    Ok(AnchorState {
        logical_queue: s.logical,
        epoch_counter: s.epoch_counter,
        segments: s.segments,
        head: if s.segments == 0 {
            String::new()
        } else {
            hex(&s.head)
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
    #[test]
    fn hmac_rfc4231_vectors() {
        let cases: [(Vec<u8>, Vec<u8>, &str); 6] = [
            (vec![0x0b; 20], b"Hi There".to_vec(), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"),
            (b"Jefe".to_vec(), b"what do ya want for nothing?".to_vec(), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"),
            (vec![0xaa; 20], vec![0xdd; 50], "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"),
            (unhex("0102030405060708090a0b0c0d0e0f10111213141516171819"), vec![0xcd; 50], "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b"),
            (vec![0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First".to_vec(), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"),
            (vec![0xaa; 131], b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm.".to_vec(), "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2"),
        ];
        for (k, m, want) in cases {
            assert_eq!(hex(&hmac_sha256(&k, &m)), want);
        }
    }
    #[test]
    fn commitment_is_order_independent_and_field_sensitive() {
        let k = |q: &str, lo: i64| CarriedKey {
            queue_id: q.into(),
            target_file_id: "t".into(),
            process_id: "p".into(),
            intent_id: "i".into(),
            period_id: q.into(),
            source_sha256: vec![1; 32],
            request_sha256: vec![2; 32],
            item_count: 1,
            item_lo: lo,
            item_hi: lo,
            ledger: Some((1, vec![3; 32])),
        };
        let mut a = vec![k("A", 1), k("B", 2)];
        let mut b = vec![k("B", 2), k("A", 1)];
        let ca = keys_commitment("q", 1, "history", &mut a);
        assert_eq!(ca, keys_commitment("q", 1, "history", &mut b));
        let mut c = vec![k("A", 1), k("B", 2)];
        c[1].ledger = Some((1, vec![4; 32]));
        assert_ne!(ca, keys_commitment("q", 1, "history", &mut c));
        let mut d = vec![k("A", 1), k("B", 2)];
        assert_ne!(ca, keys_commitment("q", 2, "history", &mut d));
        assert_ne!(ca, keys_commitment("other", 1, "history", &mut d));
    }
}
