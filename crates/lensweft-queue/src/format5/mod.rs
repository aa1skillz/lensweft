//! Format 5: the F4 rotating store (one logical queue, bounded active store plus
//! immutable sealed segments). Production-port candidate of the strict-only line; not
//! activated by any caller. A store is created only by `create` on an empty directory.
//!
//! One logical queue is a directory:
//!   active.sqlite                  bounded active store (Format 5)
//!   segments/history-<seq>-<sha>.sqlite   immutable sealed terminal batches
//!   segments/spool-<seq>-<sha>.sqlite     immutable admitted batches waiting for capacity
//!   keys.archive.sqlite             archived carried keys (D30)
//!
//! Every decision (admit, claim, prepare, dispatch, verify, resolve) reads only the
//! active store and runs the verbatim Format 4 audit plus the Format 5 additions over
//! all of it. Segment bytes are read by a decision only when a sealed or spooled batch
//! is redelivered (that one file, hash-verified first); otherwise segments are verified
//! by SHA-256 at epoch start, at promotion and at history reads (Owner decisions A1-A3,
//! which amend R31 for Format 5). The production profile is fixed in `profile`.
#![allow(clippy::type_complexity)] // row tuples mirror SQL result columns

pub use crate::{
    Admission, AdmissionError, Batch, BatchOutcome, Binding, ClaimError, Employee, Lease,
    ResolutionNote, SaveOutcome,
};
use lensweft_journal::{file_identity, open_durable};
use rusqlite::types::Value;
use rusqlite::{
    config::DbConfig, params, Connection, OpenFlags, OptionalExtension, Row, Transaction,
    TransactionBehavior,
};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PROD_SCHEMA: &str = include_str!("../schema.sql");
const PROD_BATCH: &str = include_str!("../batch.sql");
const D_SCHEMA: &str = include_str!("d_schema.sql");
const D_LEDGER: &str = include_str!("d_ledger.sql");
const SEG_SCHEMA: &str = include_str!("segment.sql");
pub const APPLICATION_ID: i64 = 1_280_788_021;

/// The verbatim Format 4 audit (crates/lensweft-queue/src/batch.rs `incomplete`).
pub const F4_AUDIT: &str = "SELECT 1 FROM employee_work_item_v1 i
         LEFT JOIN employee_operation_v2 o ON o.item_id=i.id
         LEFT JOIN employee_batch_v1 b USING(queue_id)
         WHERE b.queue_id IS NULL OR o.operation_id IS NOT json_array(i.queue_id,i.employee_id)
         UNION ALL SELECT 1 FROM employee_batch_v1 b
         WHERE item_count<>(SELECT count(*) FROM employee_work_item_v1 i WHERE i.queue_id=b.queue_id)
         UNION ALL SELECT 1 FROM pragma_foreign_key_check
         UNION ALL SELECT 1 FROM employee_work_attempt_v1 a
         LEFT JOIN employee_save_v1 s USING(item_id,generation)
         LEFT JOIN employee_resolution_v2 r USING(item_id,generation)
         JOIN employee_work_item_v1 i ON i.id=a.item_id
         JOIN employee_batch_v1 b USING(queue_id)
         WHERE (a.state='succeeded')<>(s.verified_at IS NOT NULL)
            OR a.prepared<>(s.item_id IS NOT NULL)
            OR s.target_file_id<>b.target_file_id
            OR (r.decision IS NOT NULL AND (r.operation_id<>json_array(i.queue_id,i.employee_id)
                OR (r.decision='verified')<>(a.state='succeeded') OR a.state='processing'))
            OR (r.decision='retry_unspent' AND (
                r.actor<>'coordinator' OR s.permit_spent_at IS NOT NULL
                OR (a.prepared=1 AND r.evidence<>s.receipt)
                OR (a.prepared=0 AND r.evidence<>'no permit issued (prepared=0)')))
            OR (a.generation=2 AND NOT EXISTS (
                SELECT 1 FROM employee_resolution_v2 prior WHERE prior.item_id=i.id
                  AND prior.generation=1 AND prior.decision='retry_unspent'))";

/// Format 5 additions, evaluated over the whole active store on every decision.
/// Sealed and spooled carried keys are reached only through indexed point reads.
pub const D_AUDIT: &str = "
         UNION ALL SELECT 1 FROM employee_batch_v1 b LEFT JOIN d_batch_key k USING(queue_id)
         WHERE k.queue_id IS NULL OR k.state<>'active' OR k.target_file_id<>b.target_file_id
            OR k.process_id<>b.process_id OR k.intent_id<>b.intent_id OR k.period_id<>b.period_id
            OR k.source_sha256<>b.source_sha256 OR k.request_sha256<>b.request_sha256
            OR k.item_count<>b.item_count
         UNION ALL SELECT 1 FROM d_batch_key k INDEXED BY d_batch_key_state WHERE k.state='active'
            AND NOT EXISTS (SELECT 1 FROM employee_batch_v1 b WHERE b.queue_id=k.queue_id)
         UNION ALL SELECT 1 FROM employee_work_item_v1 i JOIN d_batch_key k USING(queue_id)
         WHERE i.id NOT BETWEEN k.item_lo AND k.item_hi
         UNION ALL SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM d_state WHERE id=1)
            OR (SELECT next_item_id FROM d_state WHERE id=1)
               <= COALESCE((SELECT item_hi FROM d_batch_key ORDER BY item_lo DESC LIMIT 1), 0)
         UNION ALL SELECT 1 FROM (SELECT count(*) c, max(seq) m FROM d_segment) WHERE c<>COALESCE(m,0)
         UNION ALL SELECT 1 FROM d_capacity_quarantine q LEFT JOIN employee_batch_v1 b USING(queue_id)
         WHERE b.queue_id IS NULL OR b.item_count<>q.item_count
         UNION ALL SELECT 1 FROM d_state p
         WHERE (SELECT COALESCE(sum(item_count),0) FROM d_capacity_quarantine) > p.quarantine_cap";

thread_local! {
    static ROTATING: Cell<bool> = const { Cell::new(false) };
}

struct RotationGuard;
impl RotationGuard {
    fn on() -> Self {
        ROTATING.with(|r| r.set(true));
        RotationGuard
    }
}
impl Drop for RotationGuard {
    fn drop(&mut self) {
        ROTATING.with(|r| r.set(false));
    }
}

#[derive(Debug)]
pub enum DError {
    Claim(ClaimError),
    /// A segment file is missing, changed, unexpected or inconsistent with the manifest.
    SegmentIntegrity(String),
    /// Evidence that the directory or the active store went back in time.
    RollbackSuspected(String),
    /// Round 2: the keyed attestation is missing, from another key or does not verify.
    Attestation(String),
    /// Round 2 (R2-D): a capacity-policy operation was refused.
    Capacity(String),
    /// Round 3 (R3-1, E2): a backup or restore step was refused.
    Backup(String),
    Io(std::io::Error),
}
impl fmt::Display for DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Claim(e) => e.fmt(f),
            Self::SegmentIntegrity(m) => write!(f, "segment integrity: {m}"),
            Self::RollbackSuspected(m) => write!(f, "rollback suspected: {m}"),
            Self::Attestation(m) => write!(f, "attestation: {m}"),
            Self::Capacity(m) => write!(f, "capacity: {m}"),
            Self::Backup(m) => write!(f, "backup: {m}"),
            Self::Io(e) => write!(f, "io: {e}"),
        }
    }
}
impl std::error::Error for DError {}
/// Round 4: carry a `DError` through an API whose error type is `ClaimError`.
pub(crate) fn claim_error(e: DError) -> ClaimError {
    match e {
        DError::Claim(c) => c,
        e => ClaimError::Storage(rusqlite::Error::ToSqlConversionFailure(Box::new(e))),
    }
}
impl From<ClaimError> for DError {
    fn from(e: ClaimError) -> Self {
        Self::Claim(e)
    }
}
impl From<rusqlite::Error> for DError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Claim(ClaimError::Storage(e))
    }
}
impl From<std::io::Error> for DError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

// ---------------------------------------------------------------- layout

pub fn active_path(dir: &Path) -> PathBuf {
    dir.join("active.sqlite")
}
pub fn segment_dir(dir: &Path) -> PathBuf {
    dir.join("segments")
}
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn segment_name(kind: &str, seq: i64, sha: &[u8]) -> String {
    format!("{kind}-{seq:08}-{}.sqlite", hex(sha))
}
fn parse_name(name: &str) -> Option<(String, i64, String)> {
    let stem = name.strip_suffix(".sqlite")?;
    let mut parts = stem.splitn(3, '-');
    let kind = parts.next()?.to_string();
    let seq = parts.next()?.parse().ok()?;
    let sha = parts.next()?.to_string();
    (kind == "history" || kind == "spool").then_some((kind, seq, sha))
}

pub fn sha256_file(path: &Path) -> std::io::Result<[u8; 32]> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().into())
}

// Flush an existing regular file written by this operation before publication.
// Windows FlushFileBuffers requires a write-capable handle. Do not create or
// truncate the staging file, or change its permissions to obtain that handle.
fn sync_staged_file(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let file = fs::OpenOptions::new().write(true).open(path)?;
    #[cfg(not(windows))]
    let file = fs::File::open(path)?;
    file.sync_all()
}

fn fsync_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

// ---------------------------------------------------------------- connection

pub fn configure(db: &Connection) -> rusqlite::Result<()> {
    db.create_scalar_function(
        "employee_writer_protocol",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_INNOCUOUS,
        |_| Ok(6_i64),
    )?;
    db.create_scalar_function(
        "d_rotation",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_INNOCUOUS,
        |_| Ok(ROTATING.with(|r| r.get()) as i64),
    )?;
    db.pragma_update(None, "recursive_triggers", true)?;
    db.pragma_update(None, "synchronous", "FULL")?;
    if checkpoint_policy() != CheckpointPolicy::Auto {
        // R4-1: no checkpoint inside a writer's COMMIT; maintenance checkpoints instead.
        // R7-C: set only once; setting it again would replace the fence refresh hook.
        let cur: i64 = db.query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))?;
        if cur != 0 {
            db.pragma_update(None, "wal_autocheckpoint", 0)?;
        }
    }
    db.pragma_update(None, "foreign_keys", true)
}

/// Round 4 (R4-1): who copies WAL frames back into the main file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointPolicy {
    /// SQLite default: the COMMIT that takes the WAL past 1,000 frames runs a PASSIVE
    /// checkpoint before returning (Round 3 candidate).
    Auto,
    /// No automatic checkpoint; `DCoordinator::maintain` runs a PASSIVE checkpoint.
    MaintenancePassive,
    /// No automatic checkpoint; `maintain` runs a TRUNCATE checkpoint (waits for readers
    /// through the busy handler, then empties the WAL file).
    MaintenanceTruncate,
}

/// Lab switch `F4D_CHECKPOINT=auto|maintenance|maintenance-truncate` (default auto).
/// `F4D_LINEAGE=1` forces `maintenance-truncate`: with lineage binding, only a lineage
/// rotation may copy frames into the main file.
pub fn checkpoint_policy() -> CheckpointPolicy {
    static P: std::sync::OnceLock<CheckpointPolicy> = std::sync::OnceLock::new();
    *P.get_or_init(|| match profile::var("F4D_CHECKPOINT").as_deref() {
        _ if lineage_on() => CheckpointPolicy::MaintenanceTruncate,
        Ok("maintenance") => CheckpointPolicy::MaintenancePassive,
        Ok("maintenance-truncate") => CheckpointPolicy::MaintenanceTruncate,
        _ => CheckpointPolicy::Auto,
    })
}

// ------------------------------------------------------------ R4-2 lineage binding
//
// SQLite does not bind a -wal file to the main file it grew on: an older main file
// opened with a newer -wal (or the reverse) mixes two lineages, and the mix opened in
// Round 3 (open risk 1). Round 4 binds them for WAL stores (lab switch F4D_LINEAGE=1):
//
// * `d_lineage.nonce` sits alone on its own page and changes only in a lineage
//   rotation, which is the only way frames reach the main file:
//     1. TRUNCATE checkpoint (WAL empty, main file current); busy => no rotation;
//     2. one transaction: new random nonce, `d_state.lineage = NULL`;
//     3. TRUNCATE checkpoint, so the new nonce lands in the main file.
//   Automatic checkpoints are off and every connection that opens the store sets
//   SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, so no other checkpoint happens.
// * Every write transaction first sets `d_state.lineage` to the nonce when it is NULL,
//   so each WAL generation starts with a frame of `d_state` that carries the nonce of
//   the main file it was written on.
// * Every open and every write transaction requires `d_state.lineage` to be NULL or
//   equal to the nonce. Old main + newer -wal: the nonce page comes from the old main,
//   `d_state` from the newer -wal: refused. Newer main + older -wal: the reverse.
//   A crash anywhere leaves a main file and its own -wal: accepted.
// * `close_store` rotates, then lets SQLite remove -wal and -shm on the last close
//   (at-rest storage as in Round 3). An open that finds no -wal while `d_state.lineage`
//   is set (frames reached the main file outside a rotation) rotates before any write.
// Round 4 residual R-L1: a crash or a busy reader between steps 2 and 3 left the nonce
// page in the -wal, and that -wal paired with an older main file was not detected.
// Round 5 also found R-L1b: a main file that a checkpoint has just brought up to date,
// paired with a stale copy (a strict prefix) of the -wal it was checkpointed from, was
// not detected either (same nonce, same mark) and silently undid an acknowledged claim.
//
// ------------------------------------------------------------ R5 lineage generation
//
// `d_gen.g` sits alone on its own page and `d_state.lineage_gen` records the generation
// every state was written under. Invariant of every legitimate state:
// `d_state.lineage_gen = d_gen.g`. The rotation is now five steps:
//     0. TRUNCATE checkpoint; busy => no rotation, nothing written;
//     A. one transaction: g := g + 1, lineage_gen := g, lineage_rotating := 1;
//     B. TRUNCATE checkpoint (copies A); busy => abort: lineage_rotating := 0;
//     C. one transaction: new nonce, lineage := NULL, lineage_rotating := 0
//        (does not touch the d_gen page);
//     D. TRUNCATE checkpoint.
// Writers wait while lineage_rotating = 1, so A is the last transaction B copies.
// * R-L1: older main (g old) + a -wal carrying C (nonce page and d_state with the new
//   generation, no d_gen page): lineage_gen <> g, refused.
// * R-L1b: the main file after B (g new) + a strict prefix of the -wal that B copied
//   (its d_state frames carry the old generation; A is the last transaction): refused.
// * Any crash leaves a main file with its own -wal: the invariant holds; an open that
//   finds lineage_rotating = 1 finishes or aborts the rotation before any write.
// Residual (not tested, documented): a main file torn by a crash during a checkpoint,
// paired with a stale -wal prefix instead of its own -wal (two faults at once).

/// Lab switch `F4D_LINEAGE=1`: bind main file and -wal (WAL stores only).
pub fn lineage_on() -> bool {
    static L: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *L.get_or_init(|| profile::var("F4D_LINEAGE").as_deref() == Ok("1"))
}

fn is_wal(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("PRAGMA main.journal_mode", [], |r| r.get::<_, String>(0))
        .map(|m| m == "wal")
}

/// R4-2 + R5: refuse a main file and -wal from different lineages or generations.
pub fn lineage_check(db: &Connection) -> Result<(), DError> {
    lineage_state(db).map(|_| ())
}

/// Checks the lineage and returns whether a rotation is between its steps A and C.
fn lineage_state(db: &Connection) -> Result<bool, DError> {
    let (nonce, lineage, mark, g, rotating): (Vec<u8>, Option<Vec<u8>>, i64, i64, bool) = db
        .prepare_cached(
            "SELECT (SELECT nonce FROM d_lineage WHERE id=1), s.lineage, s.lineage_gen,
                    (SELECT g FROM d_gen WHERE id=1), s.lineage_rotating
             FROM d_state s WHERE s.id=1",
        )?
        .query_row([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
    match lineage {
        Some(l) if l != nonce => Err(DError::RollbackSuspected(
            "main file and -wal come from different lineages".into(),
        )),
        _ if mark != g => Err(DError::RollbackSuspected(format!(
            "main file and -wal come from different lineage generations (state {mark}, main {g})"
        ))),
        _ => Ok(rotating),
    }
}

fn lineage_mark(tx: &Connection) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "UPDATE d_state SET lineage=(SELECT nonce FROM d_lineage WHERE id=1) WHERE id=1 AND lineage IS NULL",
    )?
    .execute([])
    .map(|_| ())
}

/// Result of one lineage rotation.
#[derive(Debug, Default, Clone, Copy)]
pub struct LineageReport {
    /// The nonce changed.
    pub rotated: bool,
    /// Step 0 or B could not empty the WAL (readers or writers): no new nonce. After a
    /// busy step B the generation moved on and the rotation flag was cleared again.
    pub busy: bool,
    /// Step D could not finish: the new nonce may still be in the -wal. Since Round 5 an
    /// older main file paired with that -wal is refused by the generation check.
    pub exposed: bool,
    /// The lineage generation after the rotation (0 when lineage binding is off).
    pub gen: i64,
    /// Frames copied by the checkpoints.
    pub frames: i64,
    /// R5: wall time of steps 0, A, B, C and D (microseconds).
    pub steps_us: [u128; 5],
    /// Wall time step 0 of a bound-triggered rotation spent waiting for readers in the
    /// bounded wait (`F4D_WAL_RETRY_MS`), in microseconds. 0 when no wait was configured
    /// or the checkpoint never found the -wal busy.
    pub step0_wait_us: u128,
    /// Wall-clock time from the start of the bounded step-0 wait to its last decision
    /// (sleeps, the lock attempts between them and any late wake-up), in microseconds.
    /// 0 when the checkpoint never found the -wal busy or no wait was configured.
    pub step0_wait_wall_us: u128,
    /// Busy-handler calls during the bounded step-0 wait.
    pub step0_polls: u32,
    pub us: u128,
}

/// Lab fault injection for the R5 crash tests: stop (as a crash would) after a step, or
/// hold a reader so a checkpoint finds the WAL busy.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LineageFault {
    #[default]
    None,
    /// R6: return after step 0 (the caller then drops the connection).
    AfterStep0,
    /// Return after step A committed (the caller then drops the connection).
    AfterA,
    /// Return after step B.
    AfterB,
    /// Return after step C (before D): the Round 4 R-L1 window.
    AfterC,
    /// A reader holds the WAL during step B.
    ReaderAtB,
    /// A reader holds the WAL during step D.
    ReaderAtD,
}

/// Bounded wait for writers that find a rotation between its steps A and C.
const ROTATION_WAIT: Duration = Duration::from_millis(2000);

/// R4-2 + R5: lineage rotation (steps 0, A to D above). A no-op for a non-WAL store, a
/// plain TRUNCATE checkpoint when the lineage switch is off.
pub fn rotate_lineage(db: &mut Connection) -> Result<LineageReport, DError> {
    rotate_lineage_with(db, LineageFault::None)
}

fn hold_reader(db: &Connection) -> Result<Connection, DError> {
    let path = db.path().unwrap_or_default().to_string();
    let r = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    r.execute_batch("BEGIN")?;
    r.query_row("SELECT count(*) FROM d_state", [], |x| x.get::<_, i64>(0))?;
    Ok(r)
}

fn checkpoint_with_reader(db: &Connection, reader: bool) -> Result<CheckpointReport, DError> {
    if !reader {
        return Ok(checkpoint(db, true)?);
    }
    let r = hold_reader(db)?;
    db.busy_timeout(Duration::from_millis(200))?;
    let c = checkpoint(db, true);
    db.busy_timeout(Duration::from_millis(5000))?;
    drop(r);
    Ok(c?)
}

/// R7-B lab switch `F4D_WAL_BOUND_PCT=<1..100>`: bound the live -wal relative to the
/// main file. Off by default.
pub fn wal_bound_pct() -> Option<u64> {
    match WAL_BOUND_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed) {
        -1 => {}
        0 => return None,
        v => return Some(v as u64),
    }
    static B: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *B.get_or_init(|| {
        profile::var("F4D_WAL_BOUND_PCT")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| (1..=100).contains(v))
    })
}

/// R7-B: after a durable write, if the -wal holds more than `F4D_WAL_BOUND_PCT` percent
/// of the main file's bytes, empty it through the same fenced lineage rotation that
/// maintenance runs (steps F, 0, A to D; a plain TRUNCATE checkpoint when lineage is
/// off). Nothing new is trusted: the rotation's checks, fence and generation rules are
/// unchanged, it only runs earlier. A busy rotation (readers) leaves the -wal as it is
/// for the next bound or maintenance. Returns None when nothing ran.
pub fn enforce_wal_bound(db: &mut Connection) -> Result<Option<LineageReport>, DError> {
    let Some(pct) = wal_bound_pct() else {
        return Ok(None);
    };
    let Some(path) = db.path().map(PathBuf::from) else {
        return Ok(None);
    };
    if path.as_os_str().is_empty() || !is_wal(db)? {
        return Ok(None);
    }
    let mut wal = path.clone().into_os_string();
    wal.push("-wal");
    let wal_bytes = fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
    let main_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    // R7-C: an open checkpoint fence (a busy step 0 earlier) is closed at the next bound.
    let fence_open = path.parent().is_some_and(fence::fence_open);
    if !fence_open && (wal_bytes == 0 || wal_bytes * 100 <= main_bytes.max(1) * pct) {
        return Ok(None);
    }
    // A reader pinning the -wal must not stall the admitting writer: step 0 runs without
    // the busy wait and a busy rotation leaves the -wal for the next bound or maintenance.
    STEP0_NOWAIT.with(|f| f.set(true));
    let r = rotate_lineage(db);
    STEP0_NOWAIT.with(|f| f.set(false));
    let r = r?;
    WAL_BOUND_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok(Some(r))
}

/// R8 workstream C lab switch `F4D_WAL_RETRY_MS=<0..50>` (default 0): how long step 0
/// of a bound-triggered rotation waits for readers before it gives up (busy). 0 is the
/// R7 no-wait. A bounded wait catches readers that end within it; a long reader still
/// makes the rotation busy, and the admission (already durable) is not affected.
pub fn wal_retry_ms() -> u64 {
    let o = WAL_RETRY_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
    if o >= 0 {
        return o as u64;
    }
    static B: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *B.get_or_init(|| {
        profile::var("F4D_WAL_RETRY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .map(|v| v.min(50))
            .unwrap_or(0)
    })
}

/// R8 workstream C lab switch `F4D_WAL_HARD_PCT=<n>` (default off, must exceed the bound):
/// a hard cap on the live -wal relative to the main file. When a reader pins the -wal
/// past the cap, a new admission first tries the bounded rotation once; if the -wal is
/// still over the cap, the admission is deferred before anything is written, with a
/// retryable SQLITE_BUSY storage error ("-wal pinned by a reader"). Nothing already
/// acknowledged changes, no reader is interrupted and durability is unchanged; the cost
/// is availability while the reader stays open. Off: R7 behaviour (the -wal grows).
pub fn wal_hard_pct() -> Option<u64> {
    match WAL_HARD_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed) {
        -1 => {}
        0 => return None,
        v => return Some(v as u64),
    }
    static B: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *B.get_or_init(|| {
        profile::var("F4D_WAL_HARD_PCT")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v >= 1)
    })
}

static WAL_RETRY_OVERRIDE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);

#[doc(hidden)]
pub fn set_wal_retry_for_tests(ms: Option<u64>) {
    WAL_RETRY_OVERRIDE.store(
        ms.map(|v| v.min(50) as i64).unwrap_or(-1),
        std::sync::atomic::Ordering::Relaxed,
    );
}

static WAL_HARD_OVERRIDE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);

#[doc(hidden)]
pub fn set_wal_hard_for_tests(pct: Option<u64>) {
    WAL_HARD_OVERRIDE.store(
        pct.map(|v| v.max(1) as i64).unwrap_or(0),
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Live -wal and main file sizes of an open WAL store (None otherwise).
pub fn wal_sizes(db: &Connection) -> Result<Option<(u64, u64)>, DError> {
    let Some(path) = db.path().map(PathBuf::from) else {
        return Ok(None);
    };
    if path.as_os_str().is_empty() || !is_wal(db)? {
        return Ok(None);
    }
    let mut wal = path.clone().into_os_string();
    wal.push("-wal");
    Ok(Some((
        fs::metadata(&wal).map(|m| m.len()).unwrap_or(0),
        fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
    )))
}

/// R8-C: admissions deferred by the hard cap in this process.
pub static WAL_HARD_DEFERRED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// R8-C: the hard-cap gate run before an admission writes anything.
fn wal_hard_gate(db: &mut Connection) -> Result<(), DError> {
    let Some(hard) = wal_hard_pct() else {
        return Ok(());
    };
    let over = |db: &Connection| -> Result<bool, DError> {
        Ok(wal_sizes(db)?.is_some_and(|(w, m)| w * 100 > m.max(1) * hard))
    };
    if !over(db)? {
        return Ok(());
    }
    // One bounded attempt (same rotation as the bound; busy leaves the -wal as it is).
    STEP0_NOWAIT.with(|f| f.set(true));
    let r = rotate_lineage(db);
    STEP0_NOWAIT.with(|f| f.set(false));
    r?;
    if over(db)? {
        WAL_HARD_DEFERRED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return Err(DError::Claim(ClaimError::Storage(
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some(
                    "-wal pinned by a reader past the hard cap: admission deferred, retry later"
                        .into(),
                ),
            ),
        )));
    }
    Ok(())
}

/// R7 test hook: -1 = read `F4D_WAL_BOUND_PCT`, 0 = off, n = n percent. Process-wide;
/// test binaries that build stale -wal states by hand turn the bound off for the whole
/// binary (the bound would empty the -wal they construct), and `tests/r7_walbound.rs`
/// turns it on.
static WAL_BOUND_OVERRIDE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);

#[doc(hidden)]
pub fn set_wal_bound_for_tests(pct: Option<u64>) {
    WAL_BOUND_OVERRIDE.store(
        pct.map(|v| v.clamp(1, 100) as i64).unwrap_or(0),
        std::sync::atomic::Ordering::Relaxed,
    );
}

thread_local! {
    /// R7-B: set while the bound runs a rotation, so step 0 does not wait for readers.
    static STEP0_NOWAIT: Cell<bool> = const { Cell::new(false) };
}

/// R7-B instrumentation: bounded rotations run in this process.
pub static WAL_BOUND_RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Retry intervals of the bounded step-0 wait: SQLite's own default busy schedule
/// (`sqliteDefaultBusyCallback`), so readers are polled as often as before.
const BOUNDED_WAIT_STEPS_MS: [u64; 12] = [1, 2, 5, 10, 15, 20, 25, 25, 25, 50, 50, 100];

/// What the bounded step-0 wait did, shared with the busy handler.
#[derive(Default)]
struct WaitStats {
    /// Sum of the handler's sleeps (what the handler asked the OS for, as slept).
    slept_us: std::sync::atomic::AtomicU64,
    /// Wall-clock time from the start of step 0 to the handler's last return: sleeps
    /// plus the lock attempts between them plus any late wake-up.
    wall_us: std::sync::atomic::AtomicU64,
    /// Handler calls (each one follows a busy lock attempt).
    polls: std::sync::atomic::AtomicU32,
}

/// One decision of the bounded wait: how long to sleep before the next attempt, or None
/// once no time is left. Never longer than the time left, so the handler does not sleep
/// past the deadline; a late OS wake-up can still end one sleep after it, and then the
/// handler allows exactly one more lock attempt and gives up on its next call.
fn bounded_wait_sleep(count: i32, left: Option<Duration>) -> Option<Duration> {
    let left = left.filter(|d| !d.is_zero())?;
    let step = BOUNDED_WAIT_STEPS_MS[usize::try_from(count)
        .unwrap_or(0)
        .min(BOUNDED_WAIT_STEPS_MS.len() - 1)];
    Some(Duration::from_millis(step).min(left))
}

/// R8-C bounded wait for step 0 with a wall-clock deadline. SQLite's built-in busy
/// timeout counts its nominal sleep requests, not elapsed time; where the OS rounds each
/// short sleep up to a timer tick (Win32 `Sleep` at the default 15.6 ms resolution) a
/// 40 ms budget can last about six ticks. This handler measures elapsed time from the
/// start of step 0, never sleeps past the deadline, and records what it did.
/// A zero budget keeps the R7 no-wait (no handler at all).
fn install_bounded_wait(
    db: &mut Connection,
    budget: Duration,
    stats: std::sync::Arc<WaitStats>,
) -> rusqlite::Result<()> {
    use std::sync::atomic::Ordering::Relaxed;
    if budget.is_zero() {
        return db.busy_timeout(Duration::ZERO);
    }
    let mutant = std::env::var("LW_MUTANT").unwrap_or_default();
    if mutant == "M1" {
        // Stock behaviour: SQLite's nominal busy timeout, timed from outside.
        M1_START.with(|m| m.replace(Some((Instant::now(), stats))));
        return db.busy_timeout(budget);
    }
    let start = Instant::now();
    let deadline = match mutant.as_str() {
        "M4" => start + budget / 2,
        "M6" => start + budget * 2,
        _ => start + budget,
    };
    let us = |d: Duration| u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
    db.busy_handler(Some(move |count: i32| -> bool {
        if mutant == "M5" && count >= 2 {
            stats.polls.fetch_add(1, Relaxed);
            stats.wall_us.store(us(start.elapsed()), Relaxed);
            return false;
        }
        stats.polls.fetch_add(1, Relaxed);
        let now = Instant::now();
        let more = match bounded_wait_sleep(count, deadline.checked_duration_since(now)) {
            Some(sleep) => {
                std::thread::sleep(sleep);
                stats.slept_us.fetch_add(us(now.elapsed()), Relaxed);
                true
            }
            None => false,
        };
        stats.wall_us.store(us(start.elapsed()), Relaxed);
        more
    }))
}

thread_local! {
    static M1_START: std::cell::RefCell<Option<(Instant, std::sync::Arc<WaitStats>)>> = const { std::cell::RefCell::new(None) };
}

/// `rotate_lineage` with a lab fault (R5 crash tests).
pub fn rotate_lineage_with(
    db: &mut Connection,
    fault: LineageFault,
) -> Result<LineageReport, DError> {
    test_only_fault(fault != LineageFault::None)?;
    let t = Instant::now();
    let mut r = LineageReport::default();
    if !is_wal(db)? {
        return Ok(r);
    }
    // R6 step F (F4D_CKPT_FENCE=1): fence the -wal step 0 is about to copy.
    let fence_dir = (lineage_on() && fence::fence_on())
        .then(|| {
            db.path()
                .map(|p| PathBuf::from(p).parent().map(Path::to_path_buf))
        })
        .flatten()
        .flatten();
    if let Some(dir) = &fence_dir {
        fence::write_checkpoint_fence(dir, db)?;
    }
    // Step 0 (RESTART under the fence: the copied frames stay in the -wal).
    let nowait = STEP0_NOWAIT.with(Cell::get);
    let step0_waited = std::sync::Arc::new(WaitStats::default());
    let prev_wait: i64 = if nowait {
        let v = db.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
        // R8-C: bounded wait (F4D_WAL_RETRY_MS, default 0 = R7 no-wait).
        install_bounded_wait(
            db,
            Duration::from_millis(wal_retry_ms()),
            step0_waited.clone(),
        )?;
        v
    } else {
        0
    };
    let c0 = if fence_dir.is_some() {
        checkpoint_mode(db, "RESTART")
    } else {
        checkpoint(db, true)
    };
    if nowait {
        db.busy_timeout(Duration::from_millis(prev_wait.max(0) as u64))?;
        use std::sync::atomic::Ordering::Relaxed;
        if let Some((t0, st)) = M1_START.with(|m| m.borrow_mut().take()) {
            let e = t0.elapsed().as_micros() as u64;
            st.wall_us.store(e, Relaxed);
            st.slept_us.store(e, Relaxed);
            st.polls.store(99, Relaxed);
        }
        r.step0_wait_us = u128::from(step0_waited.slept_us.load(Relaxed));
        r.step0_wait_wall_us = u128::from(step0_waited.wall_us.load(Relaxed));
        r.step0_polls = step0_waited.polls.load(Relaxed);
    }
    let c0 = c0?;
    r.frames += c0.checkpointed.max(0);
    r.steps_us[0] = c0.us;
    if !lineage_on() || c0.busy != 0 || fault == LineageFault::AfterStep0 {
        r.busy = c0.busy != 0;
        r.us = t.elapsed().as_micros();
        return Ok(r);
    }
    configure(db)?;
    // Step A.
    let ta = Instant::now();
    {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        lineage_check(&tx)?;
        lineage_mark(&tx)?;
        tx.execute("UPDATE d_gen SET g=g+1 WHERE id=1", [])?;
        r.gen = tx.query_row("SELECT g FROM d_gen WHERE id=1", [], |x| x.get(0))?;
        tx.execute(
            "UPDATE d_state SET lineage_gen=?1, lineage_rotating=1 WHERE id=1",
            [r.gen],
        )?;
        tx.commit()?;
    }
    r.steps_us[1] = ta.elapsed().as_micros();
    if fault == LineageFault::AfterA {
        r.us = t.elapsed().as_micros();
        return Ok(r);
    }
    let rest = rotation_steps_b_to_d(db, fault, &mut r);
    if rest.is_err() || r.busy {
        // Abort: the generation stays, writers may go on.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("UPDATE d_state SET lineage_rotating=0 WHERE id=1", [])?;
        tx.commit()?;
    }
    rest?;
    r.us = t.elapsed().as_micros();
    Ok(r)
}

fn rotation_steps_b_to_d(
    db: &mut Connection,
    fault: LineageFault,
    r: &mut LineageReport,
) -> Result<(), DError> {
    if std::env::var("LW_MUTANT").as_deref() == Ok("M7") {
        if let Some(p) = db.path() {
            let f = fs::OpenOptions::new().write(true).open(p).unwrap();
            for _ in 0..10 {
                f.sync_all().unwrap();
            }
        }
    }
    if std::env::var("LW_MUTANT").as_deref() == Ok("M8") {
        // Test-lab mutant: ten extra durable writes (4 KiB written and flushed each) beside the store.
        if let Some(p) = db.path() {
            use std::io::Write;
            let mut f = fs::File::create(format!("{p}.m8")).unwrap();
            for i in 0..10u8 {
                f.write_all(&[i; 4096]).unwrap();
                f.sync_all().unwrap();
            }
        }
    }
    // Step B.
    let cb = checkpoint_with_reader(db, fault == LineageFault::ReaderAtB)?;
    r.frames += cb.checkpointed.max(0);
    r.steps_us[2] = cb.us;
    if cb.busy != 0 {
        r.busy = true;
        return Ok(());
    }
    // R6: step A is in the main file; the generation now covers any stale prefix.
    if fence::fence_on() {
        if let Some(dir) = db
            .path()
            .and_then(|p| PathBuf::from(p).parent().map(Path::to_path_buf))
        {
            fence::clear_checkpoint_fence(&dir)?;
        }
    }
    if fault == LineageFault::AfterB {
        return Ok(());
    }
    // Step C.
    let tc = Instant::now();
    {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        lineage_check(&tx)?;
        tx.execute("UPDATE d_lineage SET nonce=randomblob(16) WHERE id=1", [])?;
        tx.execute(
            "UPDATE d_state SET lineage=NULL, lineage_rotating=0 WHERE id=1",
            [],
        )?;
        tx.commit()?;
    }
    r.rotated = true;
    r.steps_us[3] = tc.elapsed().as_micros();
    if fault == LineageFault::AfterC {
        return Ok(());
    }
    // Step D.
    let cd = checkpoint_with_reader(db, fault == LineageFault::ReaderAtD)?;
    r.frames += cd.checkpointed.max(0);
    r.steps_us[4] = cd.us;
    r.exposed = cd.busy != 0;
    Ok(())
}

/// R4-2: controlled close. Rotates, then lets the last close remove -wal and -shm.
pub fn close_store(mut db: Connection) -> Result<LineageReport, DError> {
    let r = rotate_lineage(&mut db)?;
    if lineage_on() && r.rotated && !r.exposed {
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
    }
    // R8 (D30): the store directory, to close the key archive the same controlled way.
    let dir = db
        .path()
        .and_then(|p| Path::new(p).parent().map(Path::to_path_buf));
    db.close().map_err(|(_, e)| DError::from(e))?;
    if let Some(d) = dir {
        karch::close_tidy(&d);
    }
    Ok(r)
}

/// Result of one explicit checkpoint.
#[derive(Debug, Default, Clone, Copy)]
pub struct CheckpointReport {
    /// 1 if the checkpoint could not finish because of readers or writers (SQLITE_BUSY).
    pub busy: i64,
    /// Frames in the WAL before the checkpoint, and frames copied back.
    pub log_frames: i64,
    pub checkpointed: i64,
    pub us: u128,
}

/// R4-1: run one explicit checkpoint (no-op report for a non-WAL store).
pub fn checkpoint(db: &Connection, truncate: bool) -> rusqlite::Result<CheckpointReport> {
    checkpoint_mode(db, if truncate { "TRUNCATE" } else { "PASSIVE" })
}

fn checkpoint_mode(db: &Connection, how: &str) -> rusqlite::Result<CheckpointReport> {
    let t = Instant::now();
    let mode: String = db.query_row("PRAGMA main.journal_mode", [], |r| r.get(0))?;
    if mode != "wal" {
        return Ok(CheckpointReport::default());
    }
    let sql = format!("PRAGMA main.wal_checkpoint({how})");
    let sql = sql.as_str();
    let (busy, log_frames, checkpointed) =
        db.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(CheckpointReport {
        busy,
        log_frames,
        checkpointed,
        us: t.elapsed().as_micros(),
    })
}

fn reference_catalog(
    ledger_summary: bool,
    key_archive: bool,
) -> rusqlite::Result<Vec<(String, String, String, Option<String>)>> {
    let db = Connection::open_in_memory()?;
    configure(&db)?;
    install(&db, "reference", 1, ledger_summary, key_archive)?;
    catalog(&db)
}

fn catalog(db: &Connection) -> rusqlite::Result<Vec<(String, String, String, Option<String>)>> {
    let mut stmt =
        db.prepare("SELECT type,name,tbl_name,sql FROM main.sqlite_schema ORDER BY type,name")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect();
    rows
}

std::thread_local! {
    // Round 3: [without, with] the opt-in A9 table; the store's fixed d_state.ledger_summary picks one.
    // Round 8: [ledger + 2 * key archive].
    // F4 production: no other catalog is accepted (a lab D34 proof store is refused).
    static REFERENCE: [Vec<(String, String, String, Option<String>)>; 4] =
        [(false, false), (true, false), (false, true), (true, true)]
            .map(|(l, k)| reference_catalog(l, k).expect("reference catalog"));
}

/// Exact-catalog guard, like production `supported_version`, run in every write transaction.
fn supported(db: &Connection) -> rusqlite::Result<bool> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let app: i64 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
    if version != 5 || app != APPLICATION_ID {
        return Ok(false);
    }
    let current = catalog(db)?;
    let Some(ledger) = ledger_table(db)? else {
        return Ok(false);
    };
    let archive = karch::on(db)?;
    Ok(REFERENCE.with(|r| r[usize::from(ledger) + 2 * usize::from(archive)] == current))
}

/// Round 3: whether this store was created with the opt-in A9 table (`None` if the
/// state row is missing, which the catalog guard and the audit both refuse).
pub fn ledger_table(db: &Connection) -> rusqlite::Result<Option<bool>> {
    db.prepare_cached("SELECT ledger_summary FROM d_state WHERE id=1")?
        .query_row([], |r| r.get::<_, i64>(0))
        .optional()
        .map(|v| v.map(|v| v == 1))
}

/// Round 3: create-time options. Read from the environment by `create`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CreateOptions {
    /// A9 cumulative per-target ledger table (lab only; off in the Round 3 candidate).
    pub ledger_summary: bool,
    /// Round 8 D30 sealed batch-key archive (`F4D_KEY_ARCHIVE=1`; on in production).
    pub key_archive: bool,
}
impl CreateOptions {
    /// `F4D_LEDGER=summary|check` at creation adds the A9 table; unset or `scan` does not.
    pub fn from_env() -> Self {
        Self {
            ledger_summary: matches!(
                profile::var("F4D_LEDGER").as_deref(),
                Ok("summary" | "check")
            ),
            key_archive: karch::archive_env(),
        }
    }
}

fn install(
    db: &Connection,
    logical_queue: &str,
    cap: i64,
    ledger_summary: bool,
    key_archive: bool,
) -> rusqlite::Result<()> {
    db.execute_batch(PROD_SCHEMA)?;
    db.execute_batch(PROD_BATCH)?;
    db.execute_batch(D_SCHEMA)?;
    if ledger_summary {
        db.execute_batch(D_LEDGER)?;
    }
    if key_archive {
        karch::install_active(db)?;
    }
    db.execute(
        "INSERT INTO d_state (id, logical_queue, active_cap, ledger_summary, next_item_id, epoch_counter)
         VALUES (1, ?1, ?2, ?3, 1, 0)",
        params![logical_queue, cap, i64::from(ledger_summary)],
    )?;
    db.execute(
        "INSERT INTO d_lineage (id, nonce) VALUES (1, randomblob(16))",
        [],
    )?;
    db.execute("INSERT INTO d_gen (id, g) VALUES (1, 0)", [])?;
    if let Some(p) = CapacityPolicy::from_env() {
        write_policy(db, p)?;
    }
    Ok(())
}

/// Create a new, empty logical queue directory (options from the environment).
pub fn create(dir: &Path, logical_queue: &str, active_cap: i64) -> Result<(), DError> {
    create_with(dir, logical_queue, active_cap, CreateOptions::from_env())
}

/// Create a new, empty logical queue directory with explicit create-time options.
pub fn create_with(
    dir: &Path,
    logical_queue: &str,
    active_cap: i64,
    opts: CreateOptions,
) -> Result<(), DError> {
    let path = active_path(dir);
    let refuse_occupied = || {
        if path.exists() {
            return Err(DError::SegmentIntegrity(
                "active store already exists".into(),
            ));
        }
        Ok(())
    };
    // Reject an existing store before provisioning its segment directory.
    refuse_occupied()?;
    fs::create_dir_all(segment_dir(dir))?;
    // Retain the existing guard immediately before opening SQLite.
    refuse_occupied()?;
    let db = Connection::open(&path)?;
    configure(&db)?;
    // Round 4 (R4-5) lab switch F4D_PAGE_SIZE=1024|2048|4096|...: page size of the
    // active store (the one-page metadata tables and indexes cost one page each).
    // Set before auto_vacuum: once auto_vacuum is set SQLite fixes the page size.
    if let Ok(ps) = profile::var("F4D_PAGE_SIZE") {
        let ps: i64 = ps
            .parse()
            .map_err(|_| DError::SegmentIntegrity("F4D_PAGE_SIZE is not a number".into()))?;
        db.pragma_update(None, "page_size", ps)?;
    }
    // Round 2 (R2-E) lab switches, read once at creation: they are file properties.
    // F4D_AUTOVACUUM=incremental must be set before the first table exists.
    if profile::var("F4D_AUTOVACUUM").as_deref() == Ok("incremental") {
        db.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    }
    let wal = profile::var("F4D_JOURNAL").as_deref() == Ok("wal");
    let want = if wal { "wal" } else { "delete" };
    let mode: String = db.query_row(&format!("PRAGMA journal_mode={want}"), [], |r| r.get(0))?;
    assert_eq!(mode, want);
    let tx = Transaction::new_unchecked(&db, TransactionBehavior::Immediate)?;
    install(
        &tx,
        logical_queue,
        active_cap,
        opts.ledger_summary,
        opts.key_archive,
    )?;
    if opts.key_archive && karch::archive_path(dir).exists() {
        // D30 (R8 lazy file): the archive file is made by the first rotation; one that
        // is already there belongs to something else.
        return Err(DError::SegmentIntegrity(
            "key archive already exists".into(),
        ));
    }
    tx.commit()?;
    drop(db);
    fsync_dir(dir)?;
    Ok(())
}

pub fn open(dir: &Path) -> Result<Connection, DError> {
    let path = active_path(dir);
    let wal_empty = fs::metadata(format!("{}-wal", path.display()))
        .map(|m| m.len() == 0)
        .unwrap_or(true);
    // R6 (F4D_CKPT_FENCE=1): read the raw -wal against an open checkpoint fence first.
    let fence_chk = if lineage_on() && fence::fence_on() {
        fence::pre_open(dir)?
    } else {
        None
    };
    let mut db = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_URI,
    )?;
    configure(&db)?;
    // Round 8 (D30): attach the sealed key archive read-only (no-op without one).
    karch::attach(&db, dir)?;
    let mut proven = false;
    if let Some(chk) = &fence_chk {
        proven = fence::post_open(chk, &db)?;
    }
    if lineage_on() && fence::fence_on() && is_wal(&db)? {
        // R7-C: keep an open fence current with every commit of this process.
        let d = dir.to_path_buf();
        db.wal_hook(Some(
            move |_w: &mut rusqlite::hooks::Wal, _pages: std::ffi::c_int| {
                let _ = fence::refresh_fence(&d);
                Ok(())
            },
        ))?;
    }
    if lineage_on() && is_wal(&db)? {
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        let rotating = lineage_state(&db)?;
        let set: bool = db.query_row(
            "SELECT lineage IS NOT NULL FROM d_state WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        if (wal_empty && set) || rotating || proven {
            // Frames reached the main file outside a rotation (a close that was not
            // `close_store`), or a rotation stopped between its steps A and C (R5):
            // start a new lineage before anything is written. A busy rotation clears
            // the rotation flag (abort) so writers do not wait.
            rotate_lineage(&mut db)?;
        }
    }
    Ok(db)
}

fn write_tx(db: &mut Connection) -> Result<Transaction<'_>, ClaimError> {
    configure(db)?;
    // R8 (D30 lazy file): read the archive once another connection has created it.
    karch::refresh(db).map_err(|_| ClaimError::IncompleteHistory)?;
    let db: &Connection = db;
    let deadline = Instant::now() + ROTATION_WAIT;
    loop {
        let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
        if !supported(&tx)? {
            return Err(ClaimError::DurableStoreRequired);
        }
        let mode: String = tx.query_row("PRAGMA main.journal_mode", [], |row| row.get(0))?;
        if !matches!(mode.as_str(), "delete" | "truncate" | "persist" | "wal") {
            return Err(ClaimError::DurableStoreRequired);
        }
        if mode == "wal" && lineage_on() {
            // R5: a rotation between its steps A and C must stay the last transaction
            // its step B copies, so writers wait (bounded) for it.
            if lineage_state(&tx).map_err(claim_error)? {
                tx.rollback()?;
                if Instant::now() >= deadline {
                    return Err(ClaimError::Storage(rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                        Some("lineage rotation in progress".into()),
                    )));
                }
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            lineage_mark(&tx)?;
        }
        return Ok(tx);
    }
}

/// Whole-active-store audit: verbatim Format 4 plus Format 5 additions.
pub fn incomplete(tx: &Connection) -> rusqlite::Result<bool> {
    thread_local! {
        static SQL: String = format!("{F4_AUDIT}{D_AUDIT}");
        static KSQL: String = format!("{F4_AUDIT}{D_AUDIT}{}", karch::K_DECISION_AUDIT);
    }
    if karch::on(tx)? {
        return KSQL.with(|sql| tx.prepare_cached(sql)?.exists([]));
    }
    SQL.with(|sql| tx.prepare_cached(sql)?.exists([]))
}

fn bounded(text: &str, limit: usize) -> bool {
    !text.is_empty() && text.len() <= limit && !text.contains('\0')
}
fn is_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn validate_input(binding: &Binding<'_>, rows: &[Employee<'_>]) -> Result<(), AdmissionError> {
    if !bounded(binding.queue_id, 256)
        || !bounded(binding.workflow_id, 256)
        || !is_hash(binding.revision_hash)
        || !is_hash(binding.profile_hash)
    {
        return Err(AdmissionError::InvalidBinding);
    }
    if rows.len() > 1000 {
        return Err(AdmissionError::BatchTooLarge);
    }
    for (i, r) in rows.iter().enumerate() {
        if !bounded(r.id, 256)
            || !bounded(r.name, 1024)
            || !bounded(r.start_month, 64)
            || !bounded(r.amount, 128)
        {
            return Err(AdmissionError::InvalidRow(i + 1));
        }
    }
    Ok(())
}

fn field(hash: &mut Sha256, value: &str) {
    hash.update((value.len() as u64).to_be_bytes());
    hash.update(value.as_bytes());
}

/// Same algorithm as production `Batch::digest` (private there).
pub fn batch_digest(batch: &Batch<'_>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"lensweft:employee-batch:v1:exact_utf8");
    hash.update(batch.source_sha256);
    let b = batch.binding;
    for value in [
        b.queue_id,
        batch.target_file_id,
        batch.process_id,
        batch.intent_id,
        batch.period_id,
        b.workflow_id,
        b.revision_hash,
        b.profile_hash,
    ] {
        field(&mut hash, value);
    }
    for row in batch.rows {
        for value in [row.id, row.name, row.start_month, row.amount] {
            field(&mut hash, value);
        }
    }
    hash.finalize().into()
}

// ---------------------------------------------------------------- ledger

/// Per-batch target ledger. Records are bucketed by the submission ID inside
/// their operation_id; anything unattributable lands in its own bucket and can
/// never match an expected ledger.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Ledger(BTreeMap<String, (i64, Sha256State)>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sha256State([u8; 32]);

pub const UNATTRIBUTED: &str = "\u{1}unattributed";

pub fn bucket_of(operation_id: Option<&str>) -> String {
    bucket_ref(operation_id).into_owned()
}

/// Round 5 (R5-4): `bucket_of` without an allocation in the common case. A JSON pair of strings
/// with no escapes is read borrowed; anything else takes the Round 4 owned parse, so every input
/// maps to the same bucket as before (borrowed parsing accepts a subset with equal values).
fn bucket_ref(operation_id: Option<&str>) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let Some(op) = operation_id else {
        return Cow::Borrowed(UNATTRIBUTED);
    };
    if let Ok((queue, _)) = serde_json::from_str::<(&str, &str)>(op) {
        return Cow::Borrowed(queue);
    }
    match serde_json::from_str::<(String, String)>(op) {
        Ok((queue, _)) => Cow::Owned(queue),
        Err(_) => Cow::Borrowed(UNATTRIBUTED),
    }
}

/// Round 5 (R5-4): without SHA-NI the bucket bytes are collected first and all buckets are
/// hashed together by `mbsha` (same bytes, same digests); with SHA-NI they stream as before.
enum LedgerBuilder {
    Stream(BTreeMap<String, (i64, Sha256)>),
    Buffer(BTreeMap<String, (i64, Vec<u8>)>, mbsha::Engine),
}
impl LedgerBuilder {
    fn new() -> Self {
        match mbsha::engine() {
            mbsha::Engine::Sha2 => Self::Stream(BTreeMap::new()),
            e => Self::Buffer(BTreeMap::new(), e),
        }
    }
    fn push(&mut self, bucket: &str, id: i64, key: &str, payload: &str, receipt: &str, op: &str) {
        match self {
            Self::Stream(m) => {
                if !m.contains_key(bucket) {
                    m.insert(bucket.to_string(), (0, Sha256::new()));
                }
                let entry = m.get_mut(bucket).expect("inserted");
                entry.0 += 1;
                entry.1.update(id.to_be_bytes());
                for v in [key, payload, receipt, op] {
                    field(&mut entry.1, v);
                }
            }
            Self::Buffer(m, _) => {
                if !m.contains_key(bucket) {
                    m.insert(bucket.to_string(), (0, Vec::new()));
                }
                let entry = m.get_mut(bucket).expect("inserted");
                entry.0 += 1;
                entry.1.extend_from_slice(&id.to_be_bytes());
                for v in [key, payload, receipt, op] {
                    entry.1.extend_from_slice(&(v.len() as u64).to_be_bytes());
                    entry.1.extend_from_slice(v.as_bytes());
                }
            }
        }
    }
    fn finish(self) -> BTreeMap<String, (i64, [u8; 32])> {
        match self {
            Self::Stream(m) => m
                .into_iter()
                .map(|(k, (n, h))| (k, (n, h.finalize().into())))
                .collect(),
            Self::Buffer(m, e) => {
                let refs: Vec<&[u8]> = m.values().map(|(_, b)| b.as_slice()).collect();
                let digests = mbsha::digest_all(e, &refs);
                m.into_iter()
                    .zip(digests)
                    .map(|((k, (n, _)), d)| (k, (n, d)))
                    .collect()
            }
        }
    }
}

pub fn ledger_root(map: &BTreeMap<String, (i64, [u8; 32])>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"lensweft:f4d:ledger-root:v1");
    for (bucket, (count, digest)) in map {
        field(&mut hash, bucket);
        hash.update(count.to_be_bytes());
        hash.update(digest);
    }
    hash.finalize().into()
}

/// External target snapshot, read before the queue writer (as production `observe`).
pub fn observe(target: &Path, id: &str) -> Option<[u8; 32]> {
    if file_identity(target).ok()? != id {
        return None;
    }
    let db = Connection::open_with_flags(target, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let tx = db.unchecked_transaction().ok()?;
    let mut builder = LedgerBuilder::new();
    {
        let mut stmt = tx
            .prepare("SELECT id,business_key,payload,receipt,operation_id FROM records ORDER BY id")
            .ok()?;
        let mut rows = stmt.query([]).ok()?;
        // Round 5 (R5-4): columns read borrowed (same type and UTF-8 checks as `String`).
        while let Some(row) = rows.next().ok()? {
            let op = row.get_ref(4).ok()?.as_str_or_null().ok()?;
            let bucket = bucket_ref(op);
            builder.push(
                &bucket,
                row.get(0).ok()?,
                row.get_ref(1).ok()?.as_str().ok()?,
                row.get_ref(2).ok()?.as_str().ok()?,
                row.get_ref(3).ok()?.as_str().ok()?,
                op.unwrap_or(""),
            );
        }
    }
    let root = ledger_root(&builder.finish());
    (file_identity(target).ok()? == id).then_some(root)
}

const ACTIVE_LEDGER: &str = "SELECT s.target_record_id,i.employee_id,json_array(i.name,i.start_month,i.amount),s.receipt,o.operation_id
      FROM employee_save_v1 s JOIN employee_work_item_v1 i ON i.id=s.item_id
      JOIN employee_operation_v2 o USING(item_id) WHERE s.target_file_id=?1 AND s.verified_at IS NOT NULL
      ORDER BY s.target_record_id";

fn ledger_rows(
    db: &Connection,
    sql: &str,
    args: impl rusqlite::Params,
    builder: &mut LedgerBuilder,
) -> rusqlite::Result<()> {
    let mut stmt = db.prepare_cached(sql)?;
    let mut rows = stmt.query(args)?;
    while let Some(row) = rows.next()? {
        // Round 5 (R5-4): borrowed reads; a NULL operation_id still fails as `String` did.
        let op = row.get_ref(4)?.as_str()?;
        builder.push(
            &bucket_ref(Some(op)),
            row.get(0)?,
            row.get_ref(1)?.as_str()?,
            row.get_ref(2)?.as_str()?,
            row.get_ref(3)?.as_str()?,
            op,
        );
    }
    Ok(())
}

/// Expected ledger: live per-batch digests from active saves plus the carried
/// digests of sealed batches on this target (indexed read of carried keys).
pub fn expected_ledger(tx: &Connection, target_id: &str) -> rusqlite::Result<[u8; 32]> {
    let mut builder = LedgerBuilder::new();
    ledger_rows(tx, ACTIVE_LEDGER, [target_id], &mut builder)?;
    let mut map = builder.finish();
    let mut stmt = tx.prepare_cached(&karch::kq(
        tx,
        "SELECT queue_id, ledger_count, ledger_sha256 FROM d_batch_key INDEXED BY d_batch_key_sealed_target
         WHERE state='sealed' AND target_file_id=?1 AND ledger_count>0",
    )?)?;
    let mut rows = stmt.query([target_id])?;
    while let Some(row) = rows.next()? {
        let digest: Vec<u8> = row.get(2)?;
        let digest: [u8; 32] = digest
            .try_into()
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        if map.insert(row.get(0)?, (row.get(1)?, digest)).is_some() {
            return Err(rusqlite::Error::InvalidQuery);
        }
    }
    Ok(ledger_root(&map))
}

/// Round 2 (R2-C): the same root from the active saves and the target's packed
/// cumulative sealed-ledger summary (no per-sealed-batch reads).
pub fn expected_ledger_summary(tx: &Connection, target_id: &str) -> Result<[u8; 32], DError> {
    let mut builder = LedgerBuilder::new();
    ledger_rows(tx, ACTIVE_LEDGER, [target_id], &mut builder)?;
    summary_root(tx, target_id, &builder.finish())
}

// ---------------------------------------------------------------- coordinator

#[derive(Debug)]
pub struct DCoordinator {
    epoch: String,
    started: Instant,
    dir: PathBuf,
    integrity: Integrity,
    ledger_mode: LedgerMode,
    /// Round 3: the store carries the opt-in A9 table (fixed at creation).
    ledger_table: bool,
    /// Round 9 (D23): admission target observation (`F4D_OBS`, default full).
    observer: obs::Observer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpochCheck {
    /// A3: verify every live segment by size and SHA-256 against the manifest.
    HashOnly,
    /// Round 2 (R2-A): HashOnly plus the carried-key binding: every live segment's
    /// commitment recomputed from the carried keys and compared with the chain-bound
    /// manifest and with the file's own header.
    Bound,
    /// Bound plus a full relational re-audit of every history segment (reference).
    FullRelational,
}

#[derive(Debug, Default, Clone)]
pub struct EpochReport {
    /// Crash leftovers to delete once the epoch transaction has committed.
    pub leftovers: Vec<PathBuf>,
    pub segments: usize,
    pub segment_bytes: u64,
    pub orphans_removed: usize,
    pub hash_us: u128,
    pub key_audit_us: u128,
    pub relational_us: u128,
    /// Round 2: carried-key commitments and file headers.
    pub binding_us: u128,
    /// Round 2: keyed attestation check.
    pub attest_us: u128,
    /// Round 2 (R2-C): rebuild and compare the per-target sealed-ledger summaries.
    pub ledger_us: u128,
    /// Round 2 (R2-B): live segments fully re-verified at this start (hash, header and,
    /// for history, relational audit), of which sealed since the previous start, of
    /// which in the round-robin slice, and live segments checked by size only.
    pub verified: usize,
    pub verified_new: usize,
    pub verified_slice: usize,
    pub size_only: usize,
    pub total_us: u128,
    /// Round 3 (R3-1, E1): history segments whose relational audit phase 1 supplied
    /// (re-bound here by hash or stamp), segments whose stamp changed since phase 1
    /// (verified in full instead), and whether the phase-1 chain prefix was discarded.
    pub prechecked: usize,
    pub precheck_rejected: usize,
    pub precheck_discarded: bool,
    /// Round 3 (R3-4): this full relational start cleared a recorded integrity fault.
    pub fault_cleared: bool,
    /// Round 4 (R4-A3): this start found a write-ahead intent the store never reached
    /// (the append or start did not commit, or was rolled back before anyone was told it
    /// succeeded). Accepted and reported here, never silent.
    pub anchor_unconfirmed: Option<String>,
    /// Round 4 (R4-A3): this start confirmed an intent the store had reached (crash after
    /// the commit, before the confirmation).
    pub anchor_confirmed_at_start: bool,
    /// Round 5 (R5-2): strict re-hash split into prefetch, reads (wall and CPU) and hashing.
    pub rehash: RehashPhases,
}

/// Optional external attestation (finding 6). The anchor file must live outside
/// the queue directory, in a separate trust domain the Owner chooses.
#[derive(Debug, Clone)]
pub struct Anchor {
    pub path: PathBuf,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct AnchorState {
    pub logical_queue: String,
    pub epoch_counter: i64,
    pub segments: i64,
    pub head: String,
}

impl Anchor {
    pub fn read(&self) -> Result<Option<AnchorState>, DError> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Ok(None);
        };
        let v: serde_json::Value = serde_json::from_str(&text)
            .map_err(|_| DError::RollbackSuspected("anchor unreadable".into()))?;
        Ok(Some(AnchorState {
            logical_queue: v["logical_queue"].as_str().unwrap_or_default().to_string(),
            epoch_counter: v["epoch_counter"].as_i64().unwrap_or(-1),
            segments: v["segments"].as_i64().unwrap_or(-1),
            head: v["head"].as_str().unwrap_or_default().to_string(),
        }))
    }
    pub fn write(&self, s: &AnchorState) -> Result<(), DError> {
        self.write_record(s, false)
    }
    /// Round 3: `restore` marks an Owner-authorized restore (see `authorize_restore`).
    pub(crate) fn write_record(&self, s: &AnchorState, restore: bool) -> Result<(), DError> {
        self.write_full(s, None, restore)
    }
    /// Round 4 (R4-A3): the confirmed state and, optionally, a write-ahead intent for
    /// the state the next commit will produce. A missing or malformed `pending` object
    /// is no intent (records written by Round 3 have none).
    pub fn read_record(&self) -> Result<Option<(AnchorState, Option<AnchorState>)>, DError> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Ok(None);
        };
        let v: serde_json::Value = serde_json::from_str(&text)
            .map_err(|_| DError::RollbackSuspected("anchor unreadable".into()))?;
        let state = |v: &serde_json::Value| AnchorState {
            logical_queue: v["logical_queue"].as_str().unwrap_or_default().to_string(),
            epoch_counter: v["epoch_counter"].as_i64().unwrap_or(-1),
            segments: v["segments"].as_i64().unwrap_or(-1),
            head: v["head"].as_str().unwrap_or_default().to_string(),
        };
        let pending = v.get("pending").filter(|p| p.is_object()).map(state);
        Ok(Some((state(&v), pending)))
    }
    pub(crate) fn write_full(
        &self,
        s: &AnchorState,
        pending: Option<&AnchorState>,
        restore: bool,
    ) -> Result<(), DError> {
        let tmp = self.path.with_extension("tmp");
        let mut f = fs::File::create(&tmp)?;
        let mut v = serde_json::json!({"logical_queue": s.logical_queue, "epoch_counter": s.epoch_counter, "segments": s.segments, "head": s.head});
        if restore {
            v["restore"] = serde_json::Value::Bool(true);
        }
        if let Some(p) = pending {
            v["pending"] = serde_json::json!({"logical_queue": p.logical_queue, "epoch_counter": p.epoch_counter, "segments": p.segments, "head": p.head});
        }
        f.write_all(v.to_string().as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, &self.path)?;
        if let Some(p) = self.path.parent() {
            fsync_dir(p)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ManifestRow {
    seq: i64,
    kind: String,
    sha: Vec<u8>,
    bytes: i64,
    batches: i64,
    items: i64,
    retired: bool,
    prev: Vec<u8>,
    head: Vec<u8>,
    keys: Vec<u8>,
}

pub(crate) fn manifest(db: &Connection) -> rusqlite::Result<Vec<ManifestRow>> {
    let mut stmt = db.prepare_cached(
        "SELECT seq,kind,file_sha256,bytes,batch_count,item_count,retired,prev_head,head,keys_sha256 FROM d_segment ORDER BY seq",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ManifestRow {
                seq: r.get(0)?,
                kind: r.get(1)?,
                sha: r.get(2)?,
                bytes: r.get(3)?,
                batches: r.get(4)?,
                items: r.get(5)?,
                retired: r.get::<_, i64>(6)? == 1,
                prev: r.get(7)?,
                head: r.get(8)?,
                keys: r.get(9)?,
            })
        })?
        .collect();
    rows
}

pub(crate) fn chain_head_row(logical: &str, prev: &[u8], r: &ManifestRow) -> [u8; 32] {
    chain_head(
        logical, prev, r.seq, &r.kind, &r.sha, r.bytes, r.batches, r.items, &r.keys,
    )
}

/// Round 2 manifest chain (v2): binds the logical queue and each segment's
/// carried-key commitment, in addition to the v1 fields.
#[allow(clippy::too_many_arguments)]
fn chain_head(
    logical: &str,
    prev: &[u8],
    seq: i64,
    kind: &str,
    sha: &[u8],
    bytes: i64,
    batches: i64,
    items: i64,
    keys: &[u8],
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"lensweft:f4d:manifest:v2");
    field(&mut h, logical);
    h.update(keys);
    h.update(prev);
    h.update(seq.to_be_bytes());
    field(&mut h, kind);
    h.update(sha);
    h.update(bytes.to_be_bytes());
    h.update(batches.to_be_bytes());
    h.update(items.to_be_bytes());
    h.finalize().into()
}

/// O(carried keys) audit of the key space, run at epoch start (not per decision).
pub(crate) const KEY_AUDIT: &str = "
  SELECT 1 FROM d_batch_key k LEFT JOIN d_segment s ON s.seq=k.segment_seq
   WHERE k.state<>'active' AND (s.seq IS NULL OR (k.state='sealed')<>(s.kind='history')
         OR (k.state='spooled' AND s.retired=1))
  UNION ALL SELECT 1 FROM d_segment s LEFT JOIN (
      SELECT segment_seq, count(*) n, sum(item_count) items FROM d_batch_key INDEXED BY d_batch_key_state
      WHERE state IN ('spooled','sealed') GROUP BY segment_seq) g ON g.segment_seq=s.seq
   WHERE (s.retired=0 OR s.kind='history') AND (g.n IS NOT s.batch_count OR g.items IS NOT s.item_count)
  UNION ALL SELECT 1 FROM d_segment s WHERE s.kind='spool' AND s.retired=1
      AND EXISTS (SELECT 1 FROM d_batch_key k INDEXED BY d_batch_key_state
                  WHERE k.state IN ('spooled','sealed') AND k.segment_seq=s.seq)
  UNION ALL SELECT 1 FROM (SELECT item_lo, lag(item_hi) OVER (ORDER BY item_lo) prev FROM d_batch_key)
   WHERE item_lo <= prev";

/// Round 8: `KEY_AUDIT` over active and archived keys, plus the archive's own
/// epoch audit (unchanged text for a store without the archive).
pub(crate) fn key_audit_sql(db: &Connection) -> rusqlite::Result<String> {
    if karch::on(db)? {
        if karch::audit_v2_env() {
            return Ok(karch::k_audit_v2(KEY_AUDIT));
        }
        Ok(format!(
            "{}{}",
            karch::ksql(true, KEY_AUDIT),
            karch::K_EPOCH_AUDIT
        ))
    } else {
        Ok(KEY_AUDIT.to_string())
    }
}

/// Verify every live file referenced by the manifest. Remove only the one
/// crash leftover the rotation and spool protocols can create (next sequence
/// number, not in the manifest) and temporary files. Anything else fails closed.
pub fn verify_segments(
    dir: &Path,
    db: &Connection,
    check: EpochCheck,
    report: &mut EpochReport,
) -> Result<(), DError> {
    verify_segments_with(dir, db, check, report, None)
}

/// `verify_segments` with an optional Round 3 phase-1 result (R3-1, E1). With `pre`,
/// `check` must be `FullRelational`: history segments that phase 1 audited relationally
/// against the same chain prefix are re-bound (re-hashed, or stamp-compared) instead of
/// re-audited; everything else, the delta since phase 1 included, is verified in full.
pub(crate) fn verify_segments_with(
    dir: &Path,
    db: &Connection,
    check: EpochCheck,
    report: &mut EpochReport,
    pre: Option<(&Precheck, PrecheckBind)>,
) -> Result<(), DError> {
    let logical = logical_queue(db)?;
    let rows = verify_chain(db, &logical)?;
    if pre.is_some() && check != EpochCheck::FullRelational {
        return Err(DError::SegmentIntegrity(
            "a phase-1 result only stands in for the full relational check".into(),
        ));
    }
    let mut trusted = precheck::trusted_prefix(pre.map(|p| p.0), &rows, report);
    let next = rows.last().map_or(1, |r| r.seq + 1);
    let mut expected: BTreeMap<String, ManifestRow> = BTreeMap::new();
    for r in &rows {
        expected.insert(segment_name(&r.kind, r.seq, &r.sha), r.clone());
    }
    let sdir = segment_dir(dir);
    let hash_start = Instant::now();
    let mut seen = 0usize;
    let mut jobs: Vec<rehash::Job> = Vec::new();
    for entry in fs::read_dir(&sdir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if name.ends_with(".tmp") || name.ends_with(".tmp-journal") {
            report.leftovers.push(path);
            continue;
        }
        match expected.get(&name) {
            Some(r) if r.retired => {
                // Promoted spool whose file deletion did not complete.
                report.leftovers.push(path);
            }
            Some(r) => {
                let len = entry.metadata()?.len();
                if len != r.bytes as u64 {
                    return Err(DError::SegmentIntegrity(format!("{name}: size changed")));
                }
                seen += 1;
                if let (true, Some((p, PrecheckBind::Stamp))) = (trusted.contains(&r.seq), pre) {
                    if precheck::stamp(&path).ok().as_ref() == p.files.get(&r.seq) {
                        report.prechecked += 1;
                        continue;
                    }
                    // Changed identity since phase 1: verify it in full here.
                    trusted.remove(&r.seq);
                    report.precheck_rejected += 1;
                }
                if trusted.contains(&r.seq) {
                    report.prechecked += 1;
                }
                // Round 5 (R5-3): every listed file is still hashed in full, below, before
                // any other check of this epoch runs; only the schedule changed.
                jobs.push(rehash::Job {
                    name,
                    path,
                    len,
                    sha: r.sha.clone(),
                });
            }
            None => match parse_name(&name) {
                Some((_, seq, _)) if seq == next => {
                    // Crash between rename and manifest commit. Its rows are still
                    // active (history) or never admitted (spool): discard the copy
                    // only after every other check, the anchor included, has passed.
                    report.leftovers.push(path);
                }
                Some((_, seq, _)) if seq > next => {
                    return Err(DError::RollbackSuspected(format!(
                        "{name}: newer than the manifest"
                    )));
                }
                _ => {
                    return Err(DError::SegmentIntegrity(format!(
                        "{name}: not in the manifest"
                    )))
                }
            },
        }
    }
    if check == EpochCheck::FullRelational && pre.is_none() && relaudit::pipe_enabled() {
        // Round 6 (R6-A/C): same checks, one read per segment (see `relaudit::run_pipe`).
        let live = expected.values().filter(|r| !r.retired).count();
        report.segments = seen;
        let missing = (seen != live).then_some((live, seen));
        return relaudit::run_pipe(db, &jobs, &expected, &logical, &rows, missing, report);
    }
    // Round 7 (R7-A, F4D_HASH_OVERLAP=1): the carried-key audit reads only the active store,
    // so it runs on this connection while the rehash threads read the segment files. Both
    // always run to completion and the error order is the serial one (rehash, missing
    // files, key audit); off by default, which keeps the Round 6 order of work.
    let overlap = profile::var("F4D_HASH_OVERLAP").as_deref() == Ok("1");
    let key_sql = key_audit_sql(db)?;
    let mut early_keys: Option<(Result<bool, DError>, u128)> = None;
    let phases = if overlap {
        let (phases, keys) = std::thread::scope(|scope| {
            let h = scope.spawn(|| rehash::verify(&jobs));
            let t = Instant::now();
            let k = db
                .prepare(&key_sql)
                .and_then(|mut st| st.exists([]))
                .map_err(DError::from);
            let us = t.elapsed().as_micros();
            (h.join().expect("rehash thread"), (k, us))
        });
        early_keys = Some(keys);
        phases?
    } else {
        rehash::verify(&jobs)?
    };
    report.verified += jobs.len();
    report.segment_bytes += jobs.iter().map(|j| j.len).sum::<u64>();
    report.rehash = phases;
    let live = expected.values().filter(|r| !r.retired).count();
    if seen != live {
        return Err(DError::SegmentIntegrity(format!(
            "{} of {} segment files missing",
            live - seen,
            live
        )));
    }
    report.segments = seen;
    report.hash_us = hash_start.elapsed().as_micros();
    let t = Instant::now();
    let (bad_keys, key_us) = match early_keys {
        Some((k, us)) => (k?, us),
        None => (db.prepare(&key_sql)?.exists([])?, t.elapsed().as_micros()),
    };
    if bad_keys {
        return Err(DError::SegmentIntegrity(
            "carried keys disagree with the manifest".into(),
        ));
    }
    report.key_audit_us = key_us;
    if check != EpochCheck::HashOnly {
        let t = Instant::now();
        verify_commitments(db, &rows, &logical)?;
        for r in rows.iter().filter(|r| !r.retired) {
            if trusted.contains(&r.seq) {
                continue;
            }
            let path = sdir.join(segment_name(&r.kind, r.seq, &r.sha));
            check_header(&open_segment(&path)?, r, &logical)?;
        }
        report.binding_us = t.elapsed().as_micros();
        let t = Instant::now();
        verify_target_ledgers(db)?;
        report.ledger_us = t.elapsed().as_micros();
    }
    if check == EpochCheck::FullRelational {
        let t = Instant::now();
        // Round 6 (R6-A): same checks per segment; schedule chosen by F4D_REL*.
        let jobs: Vec<(PathBuf, i64)> = rows
            .iter()
            .filter(|r| r.kind == "history" && !trusted.contains(&r.seq))
            .map(|r| (sdir.join(segment_name(&r.kind, r.seq, &r.sha)), r.seq))
            .collect();
        let cfg = relaudit::RelConfig::from_env();
        relaudit::record(cfg, &relaudit::audit_all(db, &jobs, cfg)?);
        report.relational_us = t.elapsed().as_micros();
    }
    Ok(())
}

/// R2-B: highest manifest sequence present at the previous epoch start (0 if none).
/// Advisory only: raising it skips no segment for longer than the round-robin bound,
/// lowering it only adds work, clearing it (NULL) makes the next start verify everything.
pub fn verify_cursor(db: &Connection) -> Result<i64, DError> {
    Ok(db
        .query_row("SELECT verify_through FROM d_state WHERE id=1", [], |r| {
            r.get::<_, Option<i64>>(0)
        })
        .optional()?
        .flatten()
        .unwrap_or(0))
}

/// Round 3 (R3-4): sticky record of a detected integrity fault (beside the active store).
pub fn fault_marker(dir: &Path) -> PathBuf {
    dir.join("INTEGRITY_FAULT")
}

fn record_fault(path: &Path, e: &DError) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(e.to_string().as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    if let Some(p) = path.parent() {
        fsync_dir(p)?;
    }
    Ok(())
}

fn advance_verify_cursor(db: &Connection, through: i64) -> Result<(), DError> {
    db.execute("UPDATE d_state SET verify_through=?1 WHERE id=1", [through])?;
    Ok(())
}

/// R2-B: full-history verification outside the epoch start (read-only, no state
/// change): chain, every file by size and SHA-256, keys, commitments, headers, target
/// ledgers and the relational audit of every history segment. Safe to interrupt.
pub fn verify_history_full(dir: &Path, db: &Connection) -> Result<EpochReport, DError> {
    let start = Instant::now();
    let mut report = EpochReport::default();
    let tx = db.unchecked_transaction()?;
    verify_segments(dir, &tx, EpochCheck::FullRelational, &mut report)?;
    drop(tx);
    report.leftovers.clear();
    report.total_us = start.elapsed().as_micros();
    Ok(report)
}

/// R2-E: `verify_history_full` against a private copy of the active store taken with
/// VACUUM INTO, so the long verification holds no lock on the live store; only the copy
/// does (a read transaction for the copy's duration). Returns the report and the copy
/// time in microseconds. Segments sealed after the copy are not in its manifest and are
/// reported like crash leftovers, not verified; the next run covers them.
pub fn verify_history_full_snapshot(
    dir: &Path,
    db: &Connection,
) -> Result<(EpochReport, u128), DError> {
    let t = Instant::now();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tmp =
        std::env::temp_dir().join(format!("f4d-verify-{}-{nanos}.sqlite", std::process::id()));
    db.execute("VACUUM INTO ?1", [tmp.to_string_lossy()])?;
    let copy_us = t.elapsed().as_micros();
    let result = (|| {
        let copy = Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        configure(&copy)?;
        karch::attach(&copy, dir)?;
        verify_history_full(dir, &copy)
    })();
    let _ = fs::remove_file(&tmp);
    result.map(|r| (r, copy_us))
}

pub(crate) fn open_segment(path: &Path) -> Result<Connection, DError> {
    // Round 7 (R7-A): a compressed sealed image is decoded into a read-only in-memory
    // database; a plain file opens as before.
    if sealimg::file_is_compressed(path)? {
        let stored = fs::read(path)?;
        return sealimg::open_image(&sealimg::decode(&stored)?);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.pragma_update(None, "query_only", true)?;
    Ok(db)
}

/// Full relational audit of one sealed segment against its carried keys.
pub fn audit_history_segment(path: &Path, active: &Connection, seq: i64) -> Result<(), DError> {
    let seg = open_segment(path)?;
    let tx = seg.unchecked_transaction()?;
    if tx.prepare(F4_AUDIT)?.exists([])? {
        return Err(DError::SegmentIntegrity(format!(
            "segment {seq}: relational audit failed"
        )));
    }
    let (hseq, kind): (i64, String) =
        tx.query_row("SELECT seq,kind FROM d_segment_header", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    if hseq != seq || kind != "history" {
        return Err(DError::SegmentIntegrity(format!(
            "segment {seq}: header mismatch"
        )));
    }
    let ledgers = segment_ledgers(&tx)?;
    let mut stmt = tx.prepare("SELECT queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,
        (SELECT min(id) FROM employee_work_item_v1 i WHERE i.queue_id=b.queue_id),(SELECT max(id) FROM employee_work_item_v1 i WHERE i.queue_id=b.queue_id)
        FROM employee_batch_v1 b")?;
    let mut rows = stmt.query([])?;
    let mut n = 0;
    while let Some(row) = rows.next()? {
        n += 1;
        let q: String = row.get(0)?;
        let (lc, ld) = ledgers
            .get(&q)
            .cloned()
            .unwrap_or((0, Sha256::new().finalize().into()));
        let ok: bool = active.query_row(
            &karch::kq(active, "SELECT EXISTS(SELECT 1 FROM d_batch_key WHERE queue_id=?1 AND state='sealed' AND segment_seq=?2
               AND target_file_id=?3 AND process_id=?4 AND intent_id=?5 AND period_id=?6 AND source_sha256=?7
               AND request_sha256=?8 AND item_count=?9 AND item_lo=?10 AND item_hi=?11 AND ledger_count=?12 AND ledger_sha256=?13)")?,
            params![q, seq, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?, row.get::<_, String>(4)?,
                row.get::<_, Vec<u8>>(5)?, row.get::<_, Vec<u8>>(6)?, row.get::<_, i64>(7)?, row.get::<_, i64>(8)?, row.get::<_, i64>(9)?, lc, ld.to_vec()],
            |r| r.get(0),
        )?;
        if !ok {
            return Err(DError::SegmentIntegrity(format!(
                "segment {seq}: batch {q} disagrees with its carried key"
            )));
        }
    }
    let expected: i64 = active.query_row(
        "SELECT batch_count FROM d_segment WHERE seq=?1",
        [seq],
        |r| r.get(0),
    )?;
    if n != expected {
        return Err(DError::SegmentIntegrity(format!(
            "segment {seq}: batch count"
        )));
    }
    Ok(())
}

/// Per-batch ledger digests of the verified saves held in a segment.
fn segment_ledgers(seg: &Connection) -> rusqlite::Result<BTreeMap<String, (i64, [u8; 32])>> {
    let mut builder = LedgerBuilder::new();
    ledger_rows(
        seg,
        "SELECT s.target_record_id,i.employee_id,json_array(i.name,i.start_month,i.amount),s.receipt,o.operation_id
           FROM employee_save_v1 s JOIN employee_work_item_v1 i ON i.id=s.item_id
           JOIN employee_operation_v2 o USING(item_id) JOIN employee_batch_v1 b ON b.queue_id=i.queue_id
          WHERE s.verified_at IS NOT NULL AND s.target_file_id=b.target_file_id ORDER BY s.target_record_id",
        [],
        &mut builder,
    )?;
    Ok(builder.finish())
}

impl DCoordinator {
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn epoch(&self) -> &str {
        &self.epoch
    }
    pub fn integrity(&self) -> &Integrity {
        &self.integrity
    }
    pub fn ledger_mode(&self) -> LedgerMode {
        self.ledger_mode
    }
    /// Round 3: Summary and Check need the opt-in A9 table; refused otherwise.
    pub fn set_ledger_mode(&mut self, mode: LedgerMode) -> Result<(), DError> {
        if mode != LedgerMode::Scan && !self.ledger_table {
            return Err(DError::SegmentIntegrity(
                "this store was created without the A9 ledger table".into(),
            ));
        }
        self.ledger_mode = mode;
        Ok(())
    }
    /// Round 9 (D23): the admission observer (mode and counters).
    pub fn observer(&self) -> &obs::Observer {
        &self.observer
    }
    /// Round 9 (D23): replace the observer (tests and bench).
    pub fn set_observer(&mut self, observer: obs::Observer) {
        self.observer = observer;
    }
    pub fn ledger_table(&self) -> bool {
        self.ledger_table
    }

    /// Expected ledger root for `target` under the configured mode.
    fn expected_root(&self, tx: &Connection, target: &str) -> Result<[u8; 32], DError> {
        let summary = || expected_ledger_summary(tx, target);
        let scan = || -> Result<[u8; 32], DError> { Ok(expected_ledger(tx, target)?) };
        match self.ledger_mode {
            LedgerMode::Scan => scan(),
            LedgerMode::Summary => summary(),
            LedgerMode::Check => {
                let scan = scan()?;
                if summary()? != scan {
                    return Err(DError::SegmentIntegrity(format!(
                        "target ledger summary diverges from the carried keys for {target}"
                    )));
                }
                Ok(scan)
            }
        }
    }

    /// Round 2: advance the external anchor after a committed manifest append.
    fn after_append(&self, state: Option<AnchorState>) -> Result<(), DError> {
        if let (Some(anchor), Some(state), true) = (
            &self.integrity.anchor,
            state,
            self.integrity.anchor_every_append,
        ) {
            anchor.advance(&state)?;
        }
        Ok(())
    }

    /// Round 4 (R4-A3): a write transaction that, under the write-ahead intent, first
    /// confirms an append or start that committed but is not confirmed yet, so nothing is
    /// acknowledged on top of an unconfirmed append.
    fn wtx<'a>(&self, db: &'a mut Connection) -> Result<Transaction<'a>, ClaimError> {
        let tx = write_tx(db)?;
        if let Some(a) = intent_anchor(&self.integrity) {
            settle(&tx, a).map_err(claim_error)?;
        }
        Ok(tx)
    }

    /// Round 2: when a target's observed ledger differs from the expected one,
    /// tell an integrity fault in the carried history apart from a target that
    /// really diverged. Runs only on that mismatch path: chain, attestation and
    /// the commitment of every live segment (O(segments + carried keys)).
    fn carried_history_bound(&self, tx: &Connection) -> Result<(), DError> {
        let logical = logical_queue(tx)?;
        let rows = verify_chain(tx, &logical)?;
        check_attestation(tx, self.integrity.attestor.as_ref())?;
        verify_commitments(tx, &rows, &logical)?;
        verify_target_ledgers(tx).map(|_| ())
    }

    /// Start an epoch: verify segments (A3), the carried key space and, when
    /// configured, the external anchor (finding 6). Fails closed on any doubt.
    pub fn start_epoch(
        dir: &Path,
        db: &mut Connection,
        check: EpochCheck,
        anchor: Option<&Anchor>,
    ) -> Result<(Self, EpochReport), DError> {
        Self::start_epoch_with(
            dir,
            db,
            check,
            Integrity {
                anchor: anchor.cloned(),
                ..Integrity::default()
            },
        )
    }

    /// Round 2: start an epoch with an integrity configuration (anchor on every
    /// append, keyed attestation). `start_epoch` is the v1 behaviour.
    pub fn start_epoch_with(
        dir: &Path,
        db: &mut Connection,
        check: EpochCheck,
        integrity: Integrity,
    ) -> Result<(Self, EpochReport), DError> {
        Self::start_epoch_inner(dir, db, check, integrity, None)
    }

    /// Round 3 (R3-1, E1): phase 2 of the two-phase start. Same transaction, checks and
    /// state changes as `start_epoch_with(.., FullRelational, ..)`, except that history
    /// segments `pre` audited against an identical chain prefix are re-bound by `bind`
    /// instead of re-audited. Result is identical to `FullRelational` with `Rehash`;
    /// `Stamp` adds the file-identity assumption (PROPOSED, see the R3 report).
    pub fn start_epoch_prechecked(
        dir: &Path,
        db: &mut Connection,
        pre: &Precheck,
        bind: PrecheckBind,
        integrity: Integrity,
    ) -> Result<(Self, EpochReport), DError> {
        Self::start_epoch_inner(
            dir,
            db,
            EpochCheck::FullRelational,
            integrity,
            Some((pre, bind)),
        )
    }

    /// Round 3 (R3-4): a content or attestation fault found by any start is recorded in
    /// `INTEGRITY_FAULT` beside the active store. Every later start refuses until a
    /// `FullRelational` start (the reference comparator) passes, so switching to a
    /// cheaper check or waiting for another slice cannot pass over a detected fault.
    fn start_epoch_inner(
        dir: &Path,
        db: &mut Connection,
        check: EpochCheck,
        integrity: Integrity,
        pre: Option<(&Precheck, PrecheckBind)>,
    ) -> Result<(Self, EpochReport), DError> {
        let marker = fault_marker(dir);
        let recorded = fs::read_to_string(&marker).ok();
        if let (Some(reason), false) = (&recorded, check == EpochCheck::FullRelational) {
            return Err(DError::SegmentIntegrity(format!(
                "fault recorded by an earlier start ({}); only a full relational start can clear it",
                reason.trim()
            )));
        }
        match Self::start_epoch_core(dir, db, check, integrity, pre) {
            Ok((c, mut r)) => {
                if recorded.is_some() {
                    fs::remove_file(&marker)?;
                    fsync_dir(dir)?;
                    r.fault_cleared = true;
                }
                Ok((c, r))
            }
            // Only segment faults are sticky: a later cheaper start (HashOnly or Bound)
            // does not re-run the relational audit that may have found the fault.
            // The attestation check runs in full at every start and needs no memory.
            Err(e @ DError::SegmentIntegrity(_)) => {
                if recorded.is_none() {
                    let _ = record_fault(&marker, &e);
                }
                Err(e)
            }
            Err(e) => Err(e),
        }
    }

    fn start_epoch_core(
        dir: &Path,
        db: &mut Connection,
        check: EpochCheck,
        integrity: Integrity,
        pre: Option<(&Precheck, PrecheckBind)>,
    ) -> Result<(Self, EpochReport), DError> {
        let anchor = integrity.anchor.as_ref();
        let start = Instant::now();
        let mut report = EpochReport::default();
        {
            let tx = write_tx(db)?;
            if incomplete(&tx)? {
                return Err(ClaimError::IncompleteHistory.into());
            }
            verify_segments_with(dir, &tx, check, &mut report, pre)?;
            let t = Instant::now();
            check_attestation(&tx, integrity.attestor.as_ref())?;
            report.attest_us = t.elapsed().as_micros();
            let (counter, logical): (i64, String) = tx.query_row(
                "SELECT epoch_counter, logical_queue FROM d_state WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let rows = manifest(&tx)?;
            // Checked first: the intent protocol rewrites the anchor record.
            if let Some(anchor) = anchor {
                // Round 3 (E2): a restore authorization covers only a store that carries
                // the restore barrier.
                if anchor.restore_authorized()? && !restore_quarantined(&tx)? {
                    return Err(DError::RollbackSuspected(
                        "anchor authorizes a restore but the store has no restore barrier".into(),
                    ));
                }
            }
            let intent = intent_anchor(&integrity);
            let mut before = None;
            if let Some(anchor) = intent {
                let s = anchor_state(&tx)?;
                match anchor.read_record()? {
                    Some(rec) => check_intent(rec, &s, anchor, &mut report)?,
                    None if integrity.anchor_missing == AnchorMissing::Refuse => {
                        return Err(DError::RollbackSuspected(
                            "anchor missing; provision it or recover it (Owner action)".into(),
                        ))
                    }
                    None => anchor.write(&s)?,
                }
                before = Some(s);
            }
            if let (Some(anchor), None) = (anchor, intent) {
                match anchor.read()? {
                    Some(state) => check_anchor(&state, &logical, counter, &rows)?,
                    // Round 3 (R3-3): Round 2 created a missing anchor after the start, so
                    // deleting the anchor silently disabled rollback detection.
                    None if integrity.anchor_missing == AnchorMissing::Refuse => {
                        return Err(DError::RollbackSuspected(
                            "anchor missing; provision it or recover it (Owner action)".into(),
                        ))
                    }
                    None => {}
                }
            }
            advance_verify_cursor(&tx, rows.last().map_or(0, |r| r.seq))?;
            let epoch: String = tx.query_row(
                "INSERT INTO employee_queue_coordinator_v1 (id, epoch) VALUES (1, lower(hex(randomblob(16))))
                 ON CONFLICT(id) DO UPDATE SET epoch=excluded.epoch RETURNING epoch", [], |r| r.get(0))?;
            tx.execute(
                "UPDATE d_state SET epoch_counter=epoch_counter+1 WHERE id=1",
                [],
            )?;
            if let Some(a) = &integrity.attestor {
                write_attestation(&tx, a)?;
            }
            if let (Some(a), Some(b)) = (intent, &before) {
                intend(&tx, a, b, &anchor_state(&tx)?)?;
            }
            tx.commit()?;
            for path in std::mem::take(&mut report.leftovers) {
                fs::remove_file(&path)?;
                report.orphans_removed += 1;
            }
            fsync_dir(&segment_dir(dir))?;
            if let Some(a) = intent {
                confirm(db, a)?;
            } else if let Some(anchor) = anchor {
                anchor.advance(&AnchorState {
                    logical_queue: logical,
                    epoch_counter: counter + 1,
                    segments: rows.len() as i64,
                    head: rows.last().map(|r| hex(&r.head)).unwrap_or_default(),
                })?;
            }
            report.total_us = start.elapsed().as_micros();
            let ledger = ledger_table(db)?.unwrap_or(false);
            Ok((
                Self {
                    epoch,
                    started: Instant::now(),
                    dir: dir.to_path_buf(),
                    integrity,
                    ledger_mode: if ledger {
                        LedgerMode::from_env()
                    } else {
                        LedgerMode::Scan
                    },
                    ledger_table: ledger,
                    observer: obs::Observer::default(),
                },
                report,
            ))
        }
    }

    fn now_ms(&self) -> i64 {
        i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX)
    }

    fn require_current(&self, tx: &Transaction<'_>) -> Result<(), ClaimError> {
        let current = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM employee_queue_coordinator_v1 WHERE id=1 AND epoch=?1)",
            [&self.epoch],
            |row| row.get(0),
        )?;
        if current {
            Ok(())
        } else {
            Err(ClaimError::StaleEpoch)
        }
    }

    fn require_dispatch_enabled(tx: &Transaction<'_>) -> Result<(), ClaimError> {
        let q: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM employee_queue_restore_quarantine_v1 WHERE id=1)",
            [],
            |r| r.get(0),
        )?;
        if q {
            Err(ClaimError::RestoreQuarantined)
        } else {
            Ok(())
        }
    }

    fn require_active(&self, tx: &Transaction<'_>, lease: &Lease) -> Result<i64, ClaimError> {
        self.require_current(tx)?;
        Self::require_dispatch_enabled(tx)?;
        require_attempt(tx, lease, "processing")?;
        let now = self.now_ms();
        if lease.epoch != self.epoch || now >= lease.expires_at_ms {
            return Err(ClaimError::StaleLease);
        }
        Ok(now)
    }

    // ------------------------------------------------------------ admission

    pub fn admit_batch(
        &self,
        db: &mut Connection,
        target: &Path,
        batch: &Batch<'_>,
    ) -> Result<BatchOutcome, AdmissionError> {
        Ok(self.admit_batch_detail(db, target, batch)?.0)
    }

    /// Returns the outcome and whether the batch went to a spool segment.
    pub fn admit_batch_detail(
        &self,
        db: &mut Connection,
        target: &Path,
        batch: &Batch<'_>,
    ) -> Result<(BatchOutcome, bool), AdmissionError> {
        // R8-C (lab switch F4D_WAL_HARD_PCT): defer before anything is written.
        wal_hard_gate(db).map_err(|e| match e {
            DError::Claim(ClaimError::Storage(e)) => AdmissionError::Storage(e),
            e => AdmissionError::Storage(rusqlite::Error::ToSqlConversionFailure(Box::new(e))),
        })?;
        let out = self.admit_batch_inner(db, target, batch)?;
        // R7-B (lab switch F4D_WAL_BOUND_PCT): the admission is durable here. An error of
        // the bounded checkpoint is returned as a storage error; a retry of the same
        // batch is answered by the idempotent known-batch path.
        enforce_wal_bound(db).map_err(|e| {
            AdmissionError::Storage(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        Ok(out)
    }

    fn admit_batch_inner(
        &self,
        db: &mut Connection,
        target: &Path,
        batch: &Batch<'_>,
    ) -> Result<(BatchOutcome, bool), AdmissionError> {
        use BatchOutcome::*;
        let b = batch.binding;
        validate_input(b, batch.rows)?;
        let id = batch.target_file_id;
        if batch.rows.is_empty()
            || [
                b.queue_id,
                b.workflow_id,
                id,
                batch.process_id,
                batch.intent_id,
                batch.period_id,
            ]
            .iter()
            .any(|v| !bounded(v, 256) || v.trim().is_empty())
        {
            return Err(AdmissionError::InvalidBinding);
        }
        let mut keys = std::collections::BTreeSet::new();
        for (index, row) in batch.rows.iter().enumerate() {
            if !keys.insert(row.id) {
                return Err(AdmissionError::InvalidRow(index + 1));
            }
        }
        let digest = batch_digest(batch);
        configure(db)?;
        karch::refresh(db).map_err(|e| {
            AdmissionError::Storage(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        })?;
        let known = db
            .prepare(&karch::kq(
                db,
                "SELECT 1 FROM d_batch_key WHERE queue_id=?1",
            )?)?
            .exists([b.queue_id])?;
        let same_target = file_identity(target).as_deref().ok() == Some(id);
        let observed = if known || !same_target {
            None
        } else {
            self.observer.observe(target, id)
        };
        let tx = write_tx(db).map_err(AdmissionError::Coordinator)?;
        let intent = intent_anchor(&self.integrity);
        let as_storage = |e: DError| {
            AdmissionError::Storage(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
        };
        let before = match intent {
            Some(a) => {
                settle(&tx, a).map_err(as_storage)?;
                Some(anchor_state(&tx).map_err(AdmissionError::Storage)?)
            }
            None => None,
        };
        self.require_current(&tx)
            .map_err(AdmissionError::Coordinator)?;
        Self::require_dispatch_enabled(&tx).map_err(AdmissionError::Coordinator)?;
        let previous = tx
            .query_row(
                &karch::kq(
                    &tx,
                    "SELECT request_sha256, state, segment_seq FROM d_batch_key WHERE queue_id=?1",
                )?,
                [b.queue_id],
                |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                    ))
                },
            )
            .optional()?;
        if previous.as_ref().is_some_and(|p| p.0 != digest) {
            return Ok((ConflictingSubmission, false));
        }
        if incomplete(&tx)? {
            return Ok((HoldIncomplete, false));
        }
        if let Some((_, state, seq)) = previous {
            let matches = tx.prepare(&karch::kq(&tx,
                "SELECT 1 FROM d_batch_key WHERE queue_id=?1 AND target_file_id=?2
                 AND process_id=?3 AND intent_id=?4 AND period_id=?5 AND source_sha256=?6 AND item_count=?7",
            )?)?.exists(params![b.queue_id, id, batch.process_id, batch.intent_id, batch.period_id, batch.source_sha256, batch.rows.len() as i64])?;
            if !same_target || !matches {
                return Ok((HoldIncomplete, false));
            }
            if state == "active" {
                return Ok((redelivery_rows(&tx, batch)?, false));
            }
            // Sealed or spooled: read the rows from the hash-verified immutable file.
            let seq = seq.expect("non-active key has a segment");
            let row = manifest(&tx)?
                .into_iter()
                .find(|r| r.seq == seq)
                .expect("key audit");
            let path = segment_dir(&self.dir).join(segment_name(&row.kind, row.seq, &row.sha));
            match sha256_file(&path) {
                Ok(sha) if sha.as_slice() == row.sha.as_slice() => {}
                _ => return Ok((HoldIncomplete, false)),
            }
            // Round 2: the carried keys of that file must still hash to its commitment.
            let logical = logical_queue(&tx)?;
            if verify_binding(&tx, &path, &row, &logical).is_err() {
                return Err(AdmissionError::Coordinator(ClaimError::IncompleteHistory));
            }
            let seg = open_segment(&path).map_err(|_| AdmissionError::InvalidBinding)?;
            let stx = seg.unchecked_transaction()?;
            return Ok((redelivery_rows(&stx, batch)?, false));
        }
        if blocked(&tx, id, None)? {
            return Ok((HoldUnresolved, false));
        }
        let expected = match self.expected_root(&tx, id) {
            Ok(root) => root,
            Err(DError::Claim(ClaimError::Storage(e))) => return Err(AdmissionError::Storage(e)),
            Err(_) => return Err(AdmissionError::Coordinator(ClaimError::IncompleteHistory)),
        };
        if observed != Some(expected) {
            // Round 2: attribute the mismatch. A carried-history fault fails closed as
            // an integrity error; a target that really diverged is held as before.
            if observed.is_some() && self.carried_history_bound(&tx).is_err() {
                return Err(AdmissionError::Coordinator(ClaimError::IncompleteHistory));
            }
            return Ok((HoldIncomplete, false));
        }
        if tx.prepare(&karch::kq(&tx, "SELECT 1 FROM d_batch_key WHERE target_file_id=?1 AND process_id=?2 AND intent_id=?3 AND period_id=?4")?)?
            .exists([id, batch.process_id, batch.intent_id, batch.period_id])?
        {
            return Ok((ReviewDuplicate, false));
        }
        let (next, spooled): (i64, bool) = tx.query_row(
            "SELECT a.next_item_id,
                    EXISTS(SELECT 1 FROM d_batch_key INDEXED BY d_batch_key_state WHERE state='spooled')
             FROM d_state a", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        // R2-D: v1 counted every active item; the capacity policy may exempt pinned or quarantined work.
        let occ = occupancy(&tx)?;
        let (cap, active_items) = (occ.cap, occ.counted);
        let n = batch.rows.len() as i64;
        let items: Vec<Admission> = (0..n)
            .map(|k| Admission {
                item_id: next + k,
                inserted: true,
            })
            .collect();
        // FIFO: once anything waits in the spool, later batches wait behind it.
        if spooled || active_items + n > cap {
            let seq: i64 =
                tx.query_row("SELECT 1+COALESCE(max(seq),0) FROM d_segment", [], |r| {
                    r.get(0)
                })?;
            let logical = logical_queue(&tx)?;
            let (sha, bytes, keys) = write_spool(&self.dir, &logical, seq, batch, next, &digest)
                .map_err(|e| {
                    AdmissionError::Storage(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
                })?;
            if injected(Fault::SpoolAfterRename) {
                return Err(AdmissionError::Storage(
                    rusqlite::Error::ToSqlConversionFailure("fault: spool after rename".into()),
                ));
            }
            insert_manifest(
                &tx,
                seq,
                "spool",
                &sha,
                bytes,
                1,
                n,
                &keys,
                self.integrity.attestor.as_ref(),
            )?;
            tx.execute(
                "INSERT INTO d_batch_key (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,item_lo,item_hi,state,segment_seq)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'spooled',?11)",
                params![b.queue_id, id, batch.process_id, batch.intent_id, batch.period_id, batch.source_sha256, digest, n, next, next + n - 1, seq],
            )?;
            require_commitment(&tx, seq, "spool", &keys)
                .map_err(|_| AdmissionError::Coordinator(ClaimError::IncompleteHistory))?;
            let anchor = anchor_state(&tx)?;
            if let (Some(a), Some(b)) = (intent, &before) {
                intend(&tx, a, b, &anchor).map_err(as_storage)?;
            }
            tx.commit()?;
            match intent {
                Some(a) => confirm(db, a).map_err(as_storage)?,
                None => self.after_append(Some(anchor)).map_err(as_storage)?,
            }
            return Ok((Admitted(items), true));
        }
        tx.execute(
            "INSERT INTO d_batch_key (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,item_lo,item_hi,state)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'active')",
            params![b.queue_id, id, batch.process_id, batch.intent_id, batch.period_id, batch.source_sha256, digest, n, next, next + n - 1],
        )?;
        tx.execute(
            "INSERT INTO employee_batch_v1 (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![b.queue_id, id, batch.process_id, batch.intent_id, batch.period_id, batch.source_sha256, digest, n],
        )?;
        insert_items(&tx, b, batch.rows, next)?;
        tx.commit()?;
        Ok((Admitted(items), false))
    }

    // ------------------------------------------------------------ claims (ported verbatim)

    pub fn claim_next(
        &self,
        db: &mut Connection,
        queue_id: &str,
        worker: &str,
        lease_ms: i64,
    ) -> Result<Option<crate::Claim>, ClaimError> {
        if !bounded(queue_id, 256) || !bounded(worker, 256) {
            return Err(ClaimError::InvalidIdentity);
        }
        let tx = self.wtx(db)?;
        self.require_current(&tx)?;
        Self::require_dispatch_enabled(&tx)?;
        let now = self.now_ms();
        let expires_at = deadline(now, lease_ms)?;
        if outstanding(&tx, queue_id)?.is_some() {
            return Ok(None);
        }
        let next = tx
            .query_row(
                "SELECT queue_id, employee_id, name, start_month, amount, workflow_id,
                        revision_hash, profile_hash, id, 1 + (retry.item_id IS NOT NULL) AS next_generation
                 FROM employee_work_item_v1 AS item
                 LEFT JOIN employee_resolution_v2 AS retry
                   ON retry.item_id=item.id AND retry.generation=1 AND retry.decision='retry_unspent'
                 WHERE queue_id=?1 AND NOT EXISTS (
                     SELECT 1 FROM employee_work_attempt_v1 AS a
                     WHERE a.item_id=item.id AND a.generation=1 + (retry.item_id IS NOT NULL))
                 ORDER BY id LIMIT 1",
                [queue_id],
                |row| Ok((row.get::<_, i64>(8)?, read_item(row)?, row.get::<_, i64>(9)?)),
            )
            .optional()?;
        let Some((item_id, item, generation)) = next else {
            return Ok(None);
        };
        if !target_available(&tx, queue_id, item_id, None)? {
            return Ok(None);
        }
        let lease = tx.query_row(
            "INSERT INTO employee_work_attempt_v1 (item_id, generation, epoch, worker_incarnation, claimed_at_ms, expires_at_ms, state)
             VALUES (?1,?6,?2,?3,?4,?5,'processing') RETURNING item_id, epoch, worker_incarnation, generation, expires_at_ms",
            params![item_id, self.epoch, worker, now, expires_at, generation],
            read_lease,
        )?;
        tx.commit()?;
        Ok(Some(crate::Claim { lease, item }))
    }

    pub fn quarantine_lost(&self, db: &mut Connection, lease: &Lease) -> Result<(), ClaimError> {
        let tx = self.wtx(db)?;
        self.require_current(&tx)?;
        require_attempt(&tx, lease, "processing")?;
        if lease.epoch == self.epoch && self.now_ms() < lease.expires_at_ms {
            return Err(ClaimError::LeaseStillActive);
        }
        quarantine(tx, lease)
    }

    pub fn report_uncertain(&self, db: &mut Connection, lease: &Lease) -> Result<(), ClaimError> {
        let tx = self.wtx(db)?;
        self.require_active(&tx, lease)?;
        quarantine(tx, lease)
    }

    pub fn prepare_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
    ) -> Result<DPermit, ClaimError> {
        let target_id = file_identity(target).map_err(|_| ClaimError::TargetUnavailable)?;
        let queue_file_id =
            file_identity(&active_path(&self.dir)).map_err(|_| ClaimError::DurableStoreRequired)?;
        if queue_file_id == target_id {
            return Err(ClaimError::DurableStoreRequired);
        }
        let tx = self.wtx(db)?;
        self.require_active(&tx, lease)?;
        let item = tx.query_row(
            "SELECT queue_id, employee_id, name, start_month, amount, workflow_id, revision_hash, profile_hash FROM employee_work_item_v1 WHERE id=?1",
            [lease.item_id], read_item)?;
        if !target_available(&tx, &item.queue_id, lease.item_id, Some(&target_id))? {
            return Err(ClaimError::IncompleteHistory);
        }
        let operation: Option<String> = tx
            .query_row(
                "SELECT operation_id FROM employee_operation_v2 WHERE item_id=?1",
                [lease.item_id],
                |r| r.get(0),
            )
            .optional()?;
        if lease.generation == 2 {
            let bound: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM employee_save_v1 s JOIN employee_resolution_v2 r USING(item_id,generation)
                 WHERE s.item_id=?1 AND s.generation=1 AND r.decision='retry_unspent'
                   AND r.operation_id=?2 AND s.target_file_id=?3 AND s.request_digest=?4 AND s.permit_spent_at IS NULL)",
                params![lease.item_id, operation, target_id, request_digest(&item)], |r| r.get(0))?;
            let never_issued = !bound
                && tx.prepare(
                    "SELECT 1 FROM employee_work_attempt_v1 a
                     JOIN employee_resolution_v2 r USING(item_id,generation)
                     JOIN employee_work_item_v1 i ON i.id=a.item_id
                     JOIN employee_batch_v1 b USING(queue_id)
                     WHERE a.item_id=?1 AND a.generation=1 AND a.prepared=0
                       AND a.state='needs_reconciliation' AND r.decision='retry_unspent'
                       AND r.operation_id=?2 AND b.target_file_id=?3
                       AND NOT EXISTS (SELECT 1 FROM employee_save_v1 s WHERE s.item_id=a.item_id AND s.generation=1)")?
                    .exists(params![lease.item_id, operation, target_id])?;
            if !bound && !never_issued {
                return Err(ClaimError::RetryUnavailable);
            }
        }
        let receipt = tx
            .query_row(
                "INSERT INTO employee_save_v1 (item_id, generation, target_file_id, request_digest, receipt)
                 VALUES (?1,?2,?3,?4,?5 || lower(hex(randomblob(16)))) ON CONFLICT(item_id,generation) DO NOTHING RETURNING receipt",
                params![lease.item_id, lease.generation, target_id, request_digest(&item), if operation.is_some() { "op2:" } else { "" }],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(ClaimError::SaveAlreadyPrepared)?;
        tx.commit()?;
        Ok(DPermit {
            lease: lease.clone(),
            target_id,
            receipt,
            operation: operation.expect("batch items always carry an operation"),
            payload: target_payload(&item),
            key: item.employee_id,
        })
    }

    pub fn verify_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
    ) -> Result<SaveOutcome, ClaimError> {
        self.verify_save(db, lease, target, Mode::Live)
    }
    pub fn reconcile_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
    ) -> Result<SaveOutcome, ClaimError> {
        self.verify_save(db, lease, target, Mode::Quarantined)
    }
    pub fn operator_verify_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
        note: ResolutionNote<'_>,
    ) -> Result<SaveOutcome, ClaimError> {
        validate_note(&note)?;
        self.verify_save(db, lease, target, Mode::Operator(note))
    }

    pub fn retry_unspent_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
    ) -> Result<(), ClaimError> {
        let tx = self.wtx(db)?;
        Mode::Quarantined.check(self, &tx, lease)?;
        Self::require_dispatch_enabled(&tx)?;
        if incomplete(&tx)? {
            return Err(ClaimError::IncompleteHistory);
        }
        let mut inserted = tx.execute(
            "INSERT INTO employee_resolution_v2 (item_id,generation,operation_id,actor,prior_state,decision,evidence,reason)
             SELECT s.item_id,s.generation,o.operation_id,'coordinator','needs_reconciliation','retry_unspent',s.receipt,'portable grant fenced before redemption'
             FROM employee_save_v1 s JOIN employee_operation_v2 o USING(item_id)
             WHERE s.item_id=?1 AND s.generation=?2 AND s.generation=1 AND s.receipt GLOB 'op2:*'
               AND s.permit_spent_at IS NULL AND s.verified_at IS NULL",
            params![lease.item_id, lease.generation],
        )?;
        if inserted == 0 {
            inserted = tx.execute(
                "INSERT INTO employee_resolution_v2 (item_id,generation,operation_id,actor,prior_state,decision,evidence,reason)
                 SELECT a.item_id,a.generation,o.operation_id,'coordinator',a.state,'retry_unspent','no permit issued (prepared=0)','first attempt stopped before prepare'
                 FROM employee_work_attempt_v1 a JOIN employee_operation_v2 o USING(item_id)
                 WHERE a.item_id=?1 AND a.generation=?2 AND a.generation=1 AND a.state='needs_reconciliation' AND a.prepared=0
                   AND NOT EXISTS (SELECT 1 FROM employee_save_v1 s WHERE s.item_id=a.item_id AND s.generation=1)",
                params![lease.item_id, lease.generation],
            )?;
        }
        if inserted != 1 {
            return Err(ClaimError::RetryUnavailable);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn abandon_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        note: ResolutionNote<'_>,
    ) -> Result<(), ClaimError> {
        validate_note(&note)?;
        let tx = self.wtx(db)?;
        Mode::Quarantined.check(self, &tx, lease)?;
        record_note(&tx, &note, lease, "abandoned_unresolved")?;
        tx.commit()?;
        Ok(())
    }

    fn verify_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
        mode: Mode<'_>,
    ) -> Result<SaveOutcome, ClaimError> {
        let tx = self.wtx(db)?;
        mode.check(self, &tx, lease)?;
        let intent = tx
            .query_row(
                "SELECT queue_id, employee_id, name, start_month, amount, workflow_id, revision_hash, profile_hash,
                        receipt, target_file_id, request_digest, o.operation_id
                 FROM employee_work_item_v1 i JOIN employee_save_v1 s ON i.id=s.item_id
                 LEFT JOIN employee_operation_v2 o ON o.item_id=i.id
                 WHERE i.id=?1 AND s.generation=?2 AND s.permit_spent_at IS NOT NULL AND s.target_record_id IS NULL",
                params![lease.item_id, lease.generation],
                |row| Ok((read_item(row)?, row.get::<_, String>(8)?, row.get::<_, String>(9)?, row.get::<_, Vec<u8>>(10)?, row.get::<_, Option<String>>(11)?)),
            )
            .optional()?;
        tx.commit()?;
        let record_id = intent.and_then(|(item, receipt, target_id, digest, operation)| {
            if file_identity(target).ok()? != target_id || digest != request_digest(&item) {
                return None;
            }
            let operation = operation?;
            let reader = Connection::open_with_flags(target, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
            if file_identity(target).ok()? != target_id {
                return None;
            }
            reader.query_row(
                "SELECT MIN(id) FROM records WHERE operation_id=?1 OR receipt=?2 OR (operation_id IS NULL AND business_key=?3)
                 HAVING count(*)=1 AND MIN(operation_id)=?1 AND MIN(receipt)=?2 AND MIN(business_key)=?3 AND MIN(payload)=?4",
                params![operation, receipt, item.employee_id, target_payload(&item)], |r| r.get(0),
            ).optional().ok().flatten()
        });
        let tx = self.wtx(db)?;
        mode.check(self, &tx, lease)?;
        let (state, outcome) = if let Some(record_id) = record_id {
            tx.query_row(
                "UPDATE employee_save_v1 SET target_record_id=?3, verified_at=CURRENT_TIMESTAMP
                 WHERE item_id=?1 AND generation=?2 AND verified_at IS NULL RETURNING item_id",
                params![lease.item_id, lease.generation, record_id],
                |_| Ok(()),
            )?;
            if let Mode::Operator(note) = &mode {
                record_note(&tx, note, lease, "verified")?;
            }
            (
                "succeeded",
                SaveOutcome::Verified {
                    target_record_id: record_id,
                },
            )
        } else {
            ("needs_reconciliation", SaveOutcome::Attention)
        };
        tx.query_row(
            "UPDATE employee_work_attempt_v1 SET state=?3 WHERE item_id=?1 AND generation=?2 RETURNING item_id",
            params![lease.item_id, lease.generation, state], |_| Ok(()))?;
        tx.commit()?;
        Ok(outcome)
    }

    // ------------------------------------------------------------ rotation

    /// Seal terminal batches (in identity order) into one new immutable history segment.
    pub fn rotate(
        &self,
        db: &mut Connection,
        max_items: i64,
        fault: Fault,
    ) -> Result<Option<RotateReport>, DError> {
        self.rotate_yielding(db, max_items, fault, &mut |_| Ok(()))
    }

    /// R5 (D18): `rotate` with two safe yield points, after the copy (phase A) and after
    /// the seal (phase B), where no transaction is open. Work run at a yield point
    /// cannot change the sealed rows (they are terminal) and phase C rechecks them under
    /// the writer lock as before.
    pub fn rotate_yielding(
        &self,
        db: &mut Connection,
        max_items: i64,
        fault: Fault,
        yield_point: &mut dyn FnMut(&mut Connection) -> Result<(), DError>,
    ) -> Result<Option<RotateReport>, DError> {
        test_only_fault(fault != Fault::None)?;
        let t0 = Instant::now();
        let sdir = segment_dir(&self.dir);
        // Phase A: choose and copy under the writer lock (read only), so the copy is a consistent snapshot.
        // R2-E lab switch F4D_ROTATE_COPY=snapshot: copy from a read transaction instead
        // (no writer lock); phase C rechecks the rows under the writer lock as before.
        let tx = if rotate_snapshot() {
            configure(db)?;
            db.transaction_with_behavior(TransactionBehavior::Deferred)?
        } else {
            write_tx(db)?
        };
        self.require_current(&tx)?;
        Self::require_dispatch_enabled(&tx)?;
        if incomplete(&tx)? {
            return Err(ClaimError::IncompleteHistory.into());
        }
        let chosen = sealable(&tx, max_items)?;
        if chosen.is_empty() {
            return Ok(None);
        }
        let seq: i64 = tx.query_row("SELECT 1+COALESCE(max(seq),0) FROM d_segment", [], |r| {
            r.get(0)
        })?;
        let logical: String =
            tx.query_row("SELECT logical_queue FROM d_state", [], |r| r.get(0))?;
        let tmp = sdir.join(format!("history-{seq:08}.tmp"));
        let _ = fs::remove_file(&tmp);
        let content = {
            let seg = Connection::open(&tmp)?;
            seg.pragma_update(None, "journal_mode", "DELETE")?;
            seg.pragma_update(None, "synchronous", "FULL")?;
            let stx = Transaction::new_unchecked(&seg, TransactionBehavior::Immediate)?;
            stx.execute_batch(SEG_SCHEMA)?;
            stx.execute(
                "INSERT INTO d_segment_header VALUES (1, ?1, 'history', ?2, NULL)",
                params![seq, logical],
            )?;
            let content = copy_batches(&tx, &stx, &chosen)?;
            stx.commit()?;
            content
        };
        drop(tx); // rollback: nothing was written to the active store
        let copy_us = t0.elapsed().as_micros();
        if fault == Fault::AfterTempWrite {
            return Err(DError::Io(std::io::Error::other("fault: after temp write")));
        }
        yield_point(db)?;
        // Phase B: audit the copy, derive carried ledgers, seal the file.
        let t1 = Instant::now();
        let (ledgers, seg_content) = {
            let seg = open_segment(&tmp)?;
            let stx = seg.unchecked_transaction()?;
            if stx.prepare(F4_AUDIT)?.exists([])? {
                return Err(DError::SegmentIntegrity(
                    "new segment failed the Format 4 audit".into(),
                ));
            }
            let c = content_digest(&stx, &chosen)?;
            (segment_ledgers(&stx)?, c)
        };
        if seg_content != content {
            return Err(DError::SegmentIntegrity(
                "segment copy differs from the active rows".into(),
            ));
        }
        // Round 2: commit to the keys derived from the file's own rows, in the file itself.
        let keys = {
            let seg = Connection::open(&tmp)?;
            seg.pragma_update(None, "synchronous", "FULL")?;
            let mut derived = derived_keys(&seg, "history")?;
            let keys = keys_commitment(&logical, seq, "history", &mut derived);
            seg.execute(
                "UPDATE d_segment_header SET keys_sha256=?1 WHERE id=1",
                [keys.to_vec()],
            )?;
            keys
        };
        sync_staged_file(&tmp)?;
        // Round 7 (R7-A, F4D_SEG_ZSTD): store the audited image as one zstd frame; the
        // frame is decoded again and compared with the image before it is hashed.
        if let Some(level) = sealimg::level() {
            sealimg::compress_in_place(&tmp, level)?;
        }
        let sha = sha256_file(&tmp)?;
        let bytes = fs::metadata(&tmp)?.len() as i64;
        let fin = sdir.join(segment_name("history", seq, &sha));
        fs::rename(&tmp, &fin)?;
        fsync_dir(&sdir)?;
        let seal_us = t1.elapsed().as_micros();
        if fault == Fault::AfterRename {
            return Err(DError::Io(std::io::Error::other("fault: after rename")));
        }
        yield_point(db)?;
        // Phase C: one IMMEDIATE transaction publishes the manifest row and removes the rows.
        let t2 = Instant::now();
        let tx = write_tx(db)?;
        let intent = intent_anchor(&self.integrity);
        let before = match intent {
            Some(a) => {
                settle(&tx, a)?;
                Some(anchor_state(&tx)?)
            }
            None => None,
        };
        self.require_current(&tx)?;
        Self::require_dispatch_enabled(&tx)?;
        if incomplete(&tx)? {
            return Err(ClaimError::IncompleteHistory.into());
        }
        let again = sealable(&tx, i64::MAX)?;
        if !chosen.iter().all(|c| again.iter().any(|a| a.0 == c.0))
            || content_digest(&tx, &chosen)? != content
        {
            return Err(DError::SegmentIntegrity(
                "active rows changed during rotation".into(),
            ));
        }
        let items: i64 = chosen.iter().map(|c| c.2).sum();
        insert_manifest(
            &tx,
            seq,
            "history",
            &sha,
            bytes,
            chosen.len() as i64,
            items,
            &keys,
            self.integrity.attestor.as_ref(),
        )?;
        // Round 2 (R2-C): newly sealed non-empty ledgers per target, merged into the
        // cumulative summaries in this same transaction.
        let mut sealed_by_target: BTreeMap<String, BTreeMap<String, (i64, [u8; 32])>> =
            BTreeMap::new();
        {
            let _guard = RotationGuard::on();
            for (queue, lo, n) in &chosen {
                let (lc, ld) = ledgers
                    .get(queue)
                    .cloned()
                    .unwrap_or((0, Sha256::new().finalize().into()));
                if lc > 0 {
                    let target: String = tx.query_row(
                        "SELECT target_file_id FROM d_batch_key WHERE queue_id=?1",
                        [queue],
                        |r| r.get(0),
                    )?;
                    sealed_by_target
                        .entry(target)
                        .or_default()
                        .insert(queue.clone(), (lc, ld));
                }
                tx.execute(
                    "UPDATE d_batch_key SET state='sealed', segment_seq=?2, ledger_count=?3, ledger_sha256=?4 WHERE queue_id=?1 AND state='active'",
                    params![queue, seq, lc, ld.to_vec()],
                )?;
                let hi = lo + n - 1;
                tx.execute(
                    "DELETE FROM employee_resolution_v2 WHERE item_id BETWEEN ?1 AND ?2",
                    [lo, &hi],
                )?;
                tx.execute(
                    "DELETE FROM employee_save_v1 WHERE item_id BETWEEN ?1 AND ?2",
                    [lo, &hi],
                )?;
                tx.execute(
                    "DELETE FROM employee_work_attempt_v1 WHERE item_id BETWEEN ?1 AND ?2",
                    [lo, &hi],
                )?;
                tx.execute(
                    "DELETE FROM employee_operation_v2 WHERE item_id BETWEEN ?1 AND ?2",
                    [lo, &hi],
                )?;
                tx.execute(
                    "DELETE FROM employee_work_item_v1 WHERE id BETWEEN ?1 AND ?2",
                    [lo, &hi],
                )?;
                tx.execute(
                    "DELETE FROM d_capacity_quarantine WHERE queue_id=?1",
                    [queue],
                )?;
                tx.execute("DELETE FROM employee_batch_v1 WHERE queue_id=?1", [queue])?;
            }
        }
        if incomplete(&tx)? {
            return Err(DError::SegmentIntegrity(
                "active store incomplete after rotation".into(),
            ));
        }
        let t_ledger = Instant::now();
        if self.ledger_table {
            for (target, new) in &sealed_by_target {
                merge_sealed(&tx, target, seq, new)?;
            }
        }
        let ledger_us = t_ledger.elapsed().as_micros();
        require_commitment(&tx, seq, "history", &keys)?;
        // Round 8 (D30): move the new segment's keys to the archive (archive commit
        // first, durable; the deletion and mark commit with this transaction).
        if karch::on(&tx)? {
            let _guard = RotationGuard::on();
            // `transfer` checks both halves' counts itself; this transaction's archive
            // snapshot predates step 1, so `incomplete` runs again at the next decision.
            karch::transfer(&self.dir, &tx, seq, fault)?;
        }
        let anchor = anchor_state(&tx)?;
        if let (Some(a), Some(b)) = (intent, &before) {
            intend(&tx, a, b, &anchor)?;
        }
        if fault == Fault::BeforeCommit {
            // Simulates power loss inside the transaction: the hot journal rolls back.
            std::process::abort();
        }
        let journal_bytes = fs::metadata(self.dir.join("active.sqlite-journal"))
            .map(|m| m.len())
            .unwrap_or(0);
        let archived = karch::on(&tx)?;
        tx.commit()?;
        let commit_us = t2.elapsed().as_micros();
        if archived {
            karch::checkpoint(&self.dir);
            // The first transfer may have created the archive file: swap this
            // connection's stand-in now (a failure leaves the fail-closed guard).
            let _ = karch::refresh(db);
        }
        if fault == Fault::AfterCommit {
            return Err(DError::Io(std::io::Error::other("fault: after commit")));
        }
        let t3 = Instant::now();
        match intent {
            Some(a) => confirm(db, a)?,
            None => self.after_append(Some(anchor))?,
        }
        let anchor_us = t3.elapsed().as_micros();
        Ok(Some(RotateReport {
            seq,
            batches: chosen.len(),
            items,
            bytes,
            journal_bytes,
            copy_us,
            seal_us,
            commit_us,
            anchor_us,
            ledger_us,
            total_us: t0.elapsed().as_micros(),
        }))
    }

    /// Move a spooled batch into the active store when it fits: the oldest (v1, FIFO),
    /// or under R2-D fairness a younger one that fits (see `choose_promotion`).
    pub fn promote(&self, db: &mut Connection) -> Result<Option<String>, DError> {
        let tx = self.wtx(db)?;
        self.require_current(&tx)?;
        Self::require_dispatch_enabled(&tx)?;
        if incomplete(&tx)? {
            return Err(ClaimError::IncompleteHistory.into());
        }
        let choice = choose_promotion(&tx)?;
        let chosen = match &choice {
            Choice::Head(e) | Choice::Bypass { chosen: e, .. } => e.queue_id.clone(),
            Choice::Wait { .. } => return Ok(None),
        };
        let head = tx
            .query_row(
                "SELECT queue_id, segment_seq, item_count, item_lo, request_sha256, target_file_id, process_id, intent_id, period_id, source_sha256
                 FROM d_batch_key WHERE queue_id=?1 AND state='spooled'",
                [&chosen],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, Vec<u8>>(4)?,
                        r.get::<_, String>(5)?, r.get::<_, String>(6)?, r.get::<_, String>(7)?, r.get::<_, String>(8)?, r.get::<_, Vec<u8>>(9)?)),
            )
            .optional()?;
        let Some((queue, seq, n, lo, request, target, process, intent, period, source)) = head
        else {
            return Ok(None);
        };
        let occ = occupancy(&tx)?;
        if occ.counted + n > occ.cap {
            return Ok(None);
        }
        record_choice(&tx, &choice)?;
        let row = manifest(&tx)?
            .into_iter()
            .find(|r| r.seq == seq)
            .ok_or_else(|| DError::SegmentIntegrity("spool not in manifest".into()))?;
        let path = segment_dir(&self.dir).join(segment_name("spool", seq, &row.sha));
        if sha256_file(&path).ok().as_ref().map(|s| s.as_slice()) != Some(row.sha.as_slice()) {
            return Err(DError::SegmentIntegrity(format!(
                "spool {seq} changed or missing"
            )));
        }
        verify_binding(&tx, &path, &row, &logical_queue(&tx)?)?;
        let seg = open_segment(&path)?;
        let rows: Vec<(i64, String, String, String, String, String, String, String)> = {
            let mut stmt = seg.prepare("SELECT id, employee_id, name, start_month, amount, workflow_id, revision_hash, profile_hash FROM employee_work_item_v1 ORDER BY id")?;
            let v = stmt
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            v
        };
        // Close the spool reader before promotion so Windows can unlink it after commit.
        seg.close().map_err(|(_, e)| DError::from(e))?;
        // Recompute the request digest from the spooled rows and the carried key.
        let employees: Vec<Employee<'_>> = rows
            .iter()
            .map(|r| Employee {
                id: &r.1,
                name: &r.2,
                start_month: &r.3,
                amount: &r.4,
            })
            .collect();
        let binding = Binding {
            queue_id: &queue,
            workflow_id: &rows[0].5,
            revision_hash: &rows[0].6,
            profile_hash: &rows[0].7,
        };
        let src: [u8; 32] = source
            .clone()
            .try_into()
            .map_err(|_| DError::SegmentIntegrity("source digest".into()))?;
        let batch = Batch {
            binding: &binding,
            target_file_id: &target,
            process_id: &process,
            intent_id: &intent,
            period_id: &period,
            source_sha256: src,
            rows: &employees,
        };
        let ids_ok = rows.iter().enumerate().all(|(k, r)| r.0 == lo + k as i64)
            && rows.len() as i64 == n
            && rows
                .iter()
                .all(|r| r.5 == rows[0].5 && r.6 == rows[0].6 && r.7 == rows[0].7);
        if !ids_ok || batch_digest(&batch).as_slice() != request.as_slice() {
            return Err(DError::SegmentIntegrity(format!(
                "spool {seq} rows disagree with the carried key"
            )));
        }
        tx.execute("UPDATE d_batch_key SET state='active', segment_seq=NULL WHERE queue_id=?1 AND state='spooled'", [&queue])?;
        tx.execute(
            "INSERT INTO employee_batch_v1 (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![queue, target, process, intent, period, source, request, n],
        )?;
        insert_items(&tx, &binding, &employees, lo)?;
        tx.execute(
            "UPDATE d_segment SET retired=1 WHERE seq=?1 AND kind='spool'",
            [seq],
        )?;
        if incomplete(&tx)? {
            return Err(DError::SegmentIntegrity(
                "active store incomplete after promotion".into(),
            ));
        }
        if injected(Fault::PromoteBeforeCommit) {
            std::process::abort();
        }
        tx.commit()?;
        if injected(Fault::PromoteAfterCommit) {
            return Err(DError::Io(std::io::Error::other(
                "fault: promotion after commit",
            )));
        }
        let _ = fs::remove_file(&path);
        fsync_dir(&segment_dir(&self.dir))?;
        Ok(Some(queue))
    }

    /// R2-D lab configuration: change the store's capacity policy (operator action).
    pub fn set_capacity_policy(
        &self,
        db: &mut Connection,
        p: CapacityPolicy,
    ) -> Result<(), DError> {
        let tx = self.wtx(db)?;
        self.require_current(&tx)?;
        write_policy(&tx, p)?;
        if incomplete(&tx)? {
            return Err(DError::Capacity(
                "policy would leave the store inconsistent".into(),
            ));
        }
        tx.commit()?;
        Ok(())
    }

    /// R2-D explicit capacity quarantine: an operator sets one pinned active batch aside
    /// so its items stop counting against the active cap. Nothing about the work changes.
    pub fn quarantine_batch(
        &self,
        db: &mut Connection,
        queue_id: &str,
        operator: &str,
        reason: &str,
    ) -> Result<i64, DError> {
        let tx = self.wtx(db)?;
        self.require_current(&tx)?;
        if incomplete(&tx)? {
            return Err(ClaimError::IncompleteHistory.into());
        }
        let now = self.now_ms();
        let epoch = self.epoch.clone();
        let n = quarantine_rows(&tx, queue_id, operator, reason, now, |e, exp| {
            e == epoch && now < exp
        })?;
        tx.commit()?;
        Ok(n)
    }

    /// R2-D: the operator ends a capacity quarantine; the batch counts again.
    pub fn release_capacity_quarantine(
        &self,
        db: &mut Connection,
        queue_id: &str,
    ) -> Result<bool, DError> {
        let tx = self.wtx(db)?;
        self.require_current(&tx)?;
        let n = tx.execute(
            "DELETE FROM d_capacity_quarantine WHERE queue_id=?1",
            [queue_id],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// Coordinator maintenance loop step: rotate everything terminal, then promote while it fits.
    pub fn maintain(
        &self,
        db: &mut Connection,
        segment_items: i64,
    ) -> Result<(usize, usize), DError> {
        self.maintain_yielding(db, segment_items, &mut |_| Ok(()))
    }

    /// R5 (D18): maintenance in bounded units with safe yield points. A single-threaded
    /// coordinator passes a callback that serves waiting claims; it runs only where no
    /// transaction is open and where a claim served there is equivalent to a claim
    /// served before or after the whole maintenance:
    /// * inside and after each rotation (rotations seal terminal batches only, so the
    ///   set of claimable items is unchanged: equivalent to a claim before maintenance);
    /// * after the promotions, which run back to back with no yield between them (the
    ///   only logical change; equivalent to a claim after maintenance);
    /// * after each bounded space-reclaim step and before the lineage rotation
    ///   (physical only). No yield inside the lineage rotation (steps A to C make
    ///   writers wait).
    pub fn maintain_yielding(
        &self,
        db: &mut Connection,
        segment_items: i64,
        yield_point: &mut dyn FnMut(&mut Connection) -> Result<(), DError>,
    ) -> Result<(usize, usize), DError> {
        // R5 instrumentation (F4D_MAINT_PHASES=<csv>): one row per maintain call with
        // the wall time of each phase; rotation sub-phases summed over rotations.
        let t0 = Instant::now();
        let mut ph = [0u128; 10];
        let mut rotations = 0;
        while let Some(r) = self.rotate_yielding(db, segment_items, Fault::None, yield_point)? {
            yield_point(db)?;
            rotations += 1;
            ph[0] += r.copy_us;
            ph[1] += r.seal_us;
            ph[2] += r.commit_us;
            ph[3] += r.anchor_us + r.ledger_us;
        }
        let t_rot = t0.elapsed().as_micros();
        // R5: promotions before the physical reclaim (it moves no rows), so the logical
        // part of maintenance ends first and the rest can yield.
        let mut promoted = 0;
        while self.promote(db)?.is_some() {
            promoted += 1;
        }
        let t_pro = t0.elapsed().as_micros();
        yield_point(db)?;
        let t_rec0 = t0.elapsed().as_micros();
        let mut reclaim = ReclaimReport::default();
        if rotations > 0 {
            reclaim = self.reclaim_yielding(db, vacuum_step(), yield_point)?;
        }
        let t_rec = t0.elapsed().as_micros();
        yield_point(db)?;
        let t_lin0 = t0.elapsed().as_micros();
        let mut lin = LineageReport::default();
        match checkpoint_policy() {
            CheckpointPolicy::Auto => {}
            CheckpointPolicy::MaintenancePassive => {
                checkpoint(db, false)?;
            }
            CheckpointPolicy::MaintenanceTruncate => {
                lin = rotate_lineage(db)?;
            }
        }
        let total = t0.elapsed().as_micros();
        if let Ok(p) = profile::var("F4D_MAINT_PHASES") {
            ph[4] = t_rot;
            ph[5] = t_rec - t_rec0;
            ph[6] = t_pro - t_rot;
            ph[7] = total - t_lin0;
            let line = format!(
                "{rotations},{promoted},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                ph[4],
                ph[0],
                ph[1],
                ph[2],
                ph[3],
                ph[5],
                reclaim.steps,
                reclaim.pages,
                reclaim.max_step_us,
                ph[6],
                ph[7],
                lin.frames,
                i64::from(lin.busy),
                i64::from(lin.exposed),
                lin.gen,
                total
            );
            let line = format!(
                "{},{},{},{},{},{}",
                line.trim_end(),
                lin.steps_us[0],
                lin.steps_us[1],
                lin.steps_us[2],
                lin.steps_us[3],
                lin.steps_us[4]
            ) + "\n";
            if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(p) {
                let _ = f.write_all(line.as_bytes());
            }
        }
        Ok((rotations, promoted))
    }

    /// R2-E (D-P3-1): return free pages of the active store to the file system in
    /// bounded steps, each its own short writer transaction, so a claim waits at most one
    /// step. Does nothing unless the store was created with auto_vacuum=INCREMENTAL.
    pub fn reclaim(&self, db: &mut Connection, step_pages: i64) -> Result<ReclaimReport, DError> {
        self.reclaim_yielding(db, step_pages, &mut |_| Ok(()))
    }

    /// R5 (D18): `reclaim` with a safe yield point after each committed step.
    pub fn reclaim_yielding(
        &self,
        db: &mut Connection,
        step_pages: i64,
        yield_point: &mut dyn FnMut(&mut Connection) -> Result<(), DError>,
    ) -> Result<ReclaimReport, DError> {
        let mut r = ReclaimReport::default();
        loop {
            if r.steps > 0 {
                yield_point(db)?;
            }
            let t = Instant::now();
            let tx = self.wtx(db)?;
            self.require_current(&tx)?;
            let av: i64 = tx.query_row("PRAGMA auto_vacuum", [], |x| x.get(0))?;
            let free: i64 = tx.query_row("PRAGMA freelist_count", [], |x| x.get(0))?;
            if av != 2 || free == 0 {
                return Ok(r);
            }
            // R5 (D18): SQLite frees one page per step of this pragma (each page is
            // a result row with no columns). `execute_batch` steps once, so Rounds 2-4
            // freed one page per writer transaction (one fsync each) instead of
            // `step_pages`. Step it to the end.
            // Lab switch F4D_RECLAIM_R4=1 keeps the Round 4 behaviour for A/B runs.
            let sql = format!("PRAGMA incremental_vacuum({})", step_pages.max(1));
            if profile::var("F4D_RECLAIM_R4").as_deref() == Ok("1") {
                tx.execute_batch(&sql)?;
            } else {
                let mut st = tx.prepare(&sql)?;
                let mut rows = st.query([])?;
                while rows.next()?.is_some() {}
            }
            let left: i64 = tx.query_row("PRAGMA freelist_count", [], |x| x.get(0))?;
            tx.commit()?;
            let us = t.elapsed().as_micros();
            r.steps += 1;
            r.pages += free - left;
            r.max_step_us = r.max_step_us.max(us);
            r.total_us += us;
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ReclaimReport {
    pub steps: usize,
    pub pages: i64,
    pub max_step_us: u128,
    pub total_us: u128,
}

fn rotate_snapshot() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| profile::var("F4D_ROTATE_COPY").as_deref() == Ok("snapshot"))
}

/// R2-E lab switch F4D_VACUUM_STEP: pages per incremental-vacuum step (default 128).
pub fn vacuum_step() -> i64 {
    profile::var("F4D_VACUUM_STEP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(128)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    None,
    AfterTempWrite,
    AfterRename,
    BeforeCommit,
    AfterCommit,
    /// Spool file renamed into place, manifest row not committed.
    SpoolAfterRename,
    /// Promotion transaction written, process dies before COMMIT.
    PromoteBeforeCommit,
    /// Promotion committed, spool file not yet deleted.
    PromoteAfterCommit,
    /// Round 8 (D30): key archive committed, active half not (process aborts).
    AfterArchiveCommit,
}

thread_local! {
    /// Test-only fault injection for the spool and promotion paths.
    pub static INJECT: Cell<Fault> = const { Cell::new(Fault::None) };
}
fn injected(f: Fault) -> bool {
    profile::LAB_ENV && INJECT.with(|i| i.get()) == f
}

/// Crash and fault injection exists for the test suites only: a build without the
/// `format5-lab-env` feature refuses any injected fault before it does anything.
fn test_only_fault(injected: bool) -> Result<(), DError> {
    if injected && !profile::LAB_ENV {
        return Err(DError::Io(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "fault injection is test only",
        )));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct RotateReport {
    pub seq: i64,
    pub batches: usize,
    pub items: i64,
    pub bytes: i64,
    /// Rollback journal of the active store just before the rotation commit (transient).
    pub journal_bytes: u64,
    pub copy_us: u128,
    pub seal_us: u128,
    pub commit_us: u128,
    /// Round 2: external anchor advance after the commit (0 when not configured).
    pub anchor_us: u128,
    /// Round 2 (R2-C): merge of the sealed ledgers into the target summaries (in-tx).
    pub ledger_us: u128,
    pub total_us: u128,
}

fn check_anchor(
    state: &AnchorState,
    logical: &str,
    counter: i64,
    rows: &[ManifestRow],
) -> Result<(), DError> {
    if state.logical_queue != logical {
        return Err(DError::RollbackSuspected(
            "anchor belongs to another queue".into(),
        ));
    }
    // counter == anchor: normal. counter == anchor+1: crash after the epoch commit, before the anchor write.
    if counter < state.epoch_counter || counter > state.epoch_counter + 1 {
        return Err(DError::RollbackSuspected(format!(
            "active epoch counter {counter}, anchor {}",
            state.epoch_counter
        )));
    }
    if (rows.len() as i64) < state.segments {
        return Err(DError::RollbackSuspected(
            "manifest shorter than the anchor".into(),
        ));
    }
    if state.segments > 0 && hex(&rows[state.segments as usize - 1].head) != state.head {
        return Err(DError::RollbackSuspected(
            "manifest does not extend the anchored head".into(),
        ));
    }
    Ok(())
}

/// Round 4 (R4-A3): the start-time rule under the write-ahead intent. `s` is the store's
/// state under the start's write lock. On success the anchor holds `s` with no intent.
fn check_intent(
    (confirmed, pending): (AnchorState, Option<AnchorState>),
    s: &AnchorState,
    anchor: &Anchor,
    report: &mut EpochReport,
) -> Result<(), DError> {
    if confirmed.logical_queue != s.logical_queue {
        return Err(DError::RollbackSuspected(
            "anchor belongs to another queue".into(),
        ));
    }
    if &confirmed == s {
        if let Some(p) = &pending {
            report.anchor_unconfirmed = Some(format!(
                "intent for epoch counter {} / {} segments not reached",
                p.epoch_counter, p.segments
            ));
        }
    } else if pending.as_ref() == Some(s) {
        report.anchor_confirmed_at_start = true;
    } else {
        return Err(DError::RollbackSuspected(format!(
            "store at epoch counter {} / {} segments; anchor confirms {} / {}{}",
            s.epoch_counter,
            s.segments,
            confirmed.epoch_counter,
            confirmed.segments,
            match &pending {
                Some(p) => format!(", intends {} / {}", p.epoch_counter, p.segments),
                None => String::new(),
            }
        )));
    }
    if pending.is_some() {
        anchor.write_full(s, None, false)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_manifest(
    tx: &Transaction<'_>,
    seq: i64,
    kind: &str,
    sha: &[u8],
    bytes: i64,
    batches: i64,
    items: i64,
    keys: &[u8; 32],
    attestor: Option<&Attestor>,
) -> rusqlite::Result<()> {
    let (prev, logical): (Vec<u8>, String) = tx.query_row(
        "SELECT COALESCE((SELECT head FROM d_segment ORDER BY seq DESC LIMIT 1), zeroblob(32)), logical_queue FROM d_state",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let head = chain_head(&logical, &prev, seq, kind, sha, bytes, batches, items, keys);
    tx.execute(
        "INSERT INTO d_segment (seq,kind,file_sha256,bytes,batch_count,item_count,prev_head,head,keys_sha256) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![seq, kind, sha.to_vec(), bytes, batches, items, prev, head.to_vec(), keys.to_vec()],
    )?;
    if let Some(a) = attestor {
        write_attestation(tx, a)?;
    }
    Ok(())
}

/// After a manifest append and its key updates: the carried keys must hash to
/// the commitment the manifest and the file header were given.
fn require_commitment(
    tx: &Connection,
    seq: i64,
    kind: &str,
    keys: &[u8; 32],
) -> Result<(), DError> {
    let logical = logical_queue(tx)?;
    let mut carried = carried_keys(tx, seq)?;
    if &keys_commitment(&logical, seq, kind, &mut carried) != keys {
        return Err(DError::SegmentIntegrity(format!(
            "segment {seq}: carried keys differ from the sealed commitment"
        )));
    }
    Ok(())
}

fn insert_items(
    tx: &Transaction<'_>,
    b: &Binding<'_>,
    rows: &[Employee<'_>],
    first_id: i64,
) -> rusqlite::Result<()> {
    let mut insert = tx.prepare_cached(
        "INSERT INTO employee_work_item_v1 (id, queue_id, employee_id, name, start_month, amount, workflow_id, revision_hash, profile_hash)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
    )?;
    for (k, r) in rows.iter().enumerate() {
        insert.execute(params![
            first_id + k as i64,
            b.queue_id,
            r.id,
            r.name,
            r.start_month,
            r.amount,
            b.workflow_id,
            b.revision_hash,
            b.profile_hash
        ])?;
    }
    Ok(())
}

fn write_spool(
    dir: &Path,
    logical: &str,
    seq: i64,
    batch: &Batch<'_>,
    first_id: i64,
    digest: &[u8; 32],
) -> std::io::Result<([u8; 32], i64, [u8; 32])> {
    let n = batch.rows.len() as i64;
    let keys = keys_commitment(
        logical,
        seq,
        "spool",
        &mut [CarriedKey {
            queue_id: batch.binding.queue_id.into(),
            target_file_id: batch.target_file_id.into(),
            process_id: batch.process_id.into(),
            intent_id: batch.intent_id.into(),
            period_id: batch.period_id.into(),
            source_sha256: batch.source_sha256.to_vec(),
            request_sha256: digest.to_vec(),
            item_count: n,
            item_lo: first_id,
            item_hi: first_id + n - 1,
            ledger: None,
        }],
    );
    let sdir = segment_dir(dir);
    let tmp = sdir.join(format!("spool-{seq:08}.tmp"));
    let _ = fs::remove_file(&tmp);
    let res: rusqlite::Result<()> = (|| {
        let seg = Connection::open(&tmp)?;
        seg.pragma_update(None, "journal_mode", "DELETE")?;
        seg.pragma_update(None, "synchronous", "FULL")?;
        let tx = Transaction::new_unchecked(&seg, TransactionBehavior::Immediate)?;
        tx.execute_batch(SEG_SCHEMA)?;
        tx.execute(
            "INSERT INTO d_segment_header VALUES (1, ?1, 'spool', ?2, ?3)",
            params![seq, logical, keys.to_vec()],
        )?;
        let b = batch.binding;
        tx.execute(
            "INSERT INTO employee_batch_v1 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,CURRENT_TIMESTAMP)",
            params![
                b.queue_id,
                batch.target_file_id,
                batch.process_id,
                batch.intent_id,
                batch.period_id,
                batch.source_sha256,
                digest.to_vec(),
                batch.rows.len() as i64
            ],
        )?;
        let mut ins = tx.prepare("INSERT INTO employee_work_item_v1 (id, queue_id, employee_id, name, start_month, amount, workflow_id, revision_hash, profile_hash) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)")?;
        for (k, r) in batch.rows.iter().enumerate() {
            ins.execute(params![
                first_id + k as i64,
                b.queue_id,
                r.id,
                r.name,
                r.start_month,
                r.amount,
                b.workflow_id,
                b.revision_hash,
                b.profile_hash
            ])?;
        }
        drop(ins);
        tx.commit()
    })();
    res.map_err(std::io::Error::other)?;
    sync_staged_file(&tmp)?;
    let sha = sha256_file(&tmp)?;
    let bytes = fs::metadata(&tmp)?.len() as i64;
    fs::rename(&tmp, sdir.join(segment_name("spool", seq, &sha)))?;
    fsync_dir(&sdir)?;
    Ok((sha, bytes, keys))
}

/// Batches that can never again be claimed, block a target or need attention.
fn sealable(tx: &Connection, max_items: i64) -> rusqlite::Result<Vec<(String, i64, i64)>> {
    let mut stmt = tx.prepare_cached(
        "SELECT b.queue_id, k.item_lo, b.item_count FROM employee_batch_v1 b JOIN d_batch_key k USING(queue_id)
         WHERE NOT EXISTS (
           SELECT 1 FROM employee_work_item_v1 i
           LEFT JOIN employee_resolution_v2 retry ON retry.item_id=i.id AND retry.generation=1 AND retry.decision='retry_unspent'
           WHERE i.queue_id=b.queue_id AND (
             NOT EXISTS (SELECT 1 FROM employee_work_attempt_v1 a WHERE a.item_id=i.id AND a.generation=1+(retry.item_id IS NOT NULL))
             OR EXISTS (SELECT 1 FROM employee_work_attempt_v1 a WHERE a.item_id=i.id AND a.state IN ('processing','needs_reconciliation')
                        AND NOT EXISTS (SELECT 1 FROM employee_resolution_v2 r WHERE r.item_id=a.item_id AND r.generation=a.generation))
             OR EXISTS (SELECT 1 FROM employee_work_attempt_v1 a JOIN employee_save_v1 s USING(item_id,generation)
                        LEFT JOIN employee_resolution_v2 r USING(item_id,generation)
                        WHERE a.item_id=i.id AND s.verified_at IS NULL AND NOT EXISTS (
                          SELECT 1 FROM employee_work_attempt_v1 successor
                          LEFT JOIN employee_resolution_v2 decision USING(item_id,generation)
                          WHERE successor.item_id=i.id AND successor.generation=2 AND r.decision='retry_unspent'
                            AND (successor.state='succeeded' OR (successor.prepared=0 AND decision.decision='abandoned_unresolved'))))))
         ORDER BY k.item_lo",
    )?;
    let mut out = Vec::new();
    let mut total = 0;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let n: i64 = r.get(2)?;
        if !out.is_empty() && total + n > max_items {
            break;
        }
        total += n;
        out.push((r.get(0)?, r.get(1)?, n));
    }
    Ok(out)
}

const COPY_TABLES: [(&str, &str); 6] = [
    ("employee_batch_v1", "SELECT * FROM employee_batch_v1 WHERE queue_id=?1"),
    ("employee_work_item_v1", "SELECT * FROM employee_work_item_v1 WHERE id BETWEEN ?2 AND ?3 ORDER BY id"),
    ("employee_operation_v2", "SELECT * FROM employee_operation_v2 WHERE item_id BETWEEN ?2 AND ?3 ORDER BY item_id"),
    ("employee_work_attempt_v1", "SELECT * FROM employee_work_attempt_v1 WHERE item_id BETWEEN ?2 AND ?3 ORDER BY item_id, generation"),
    ("employee_save_v1", "SELECT * FROM employee_save_v1 WHERE item_id BETWEEN ?2 AND ?3 ORDER BY item_id, generation"),
    ("employee_resolution_v2", "SELECT * FROM employee_resolution_v2 WHERE item_id BETWEEN ?2 AND ?3 ORDER BY item_id, generation"),
];

fn hash_value(h: &mut Sha256, v: &Value) {
    match v {
        Value::Null => h.update([0u8]),
        Value::Integer(i) => {
            h.update([1u8]);
            h.update(i.to_be_bytes());
        }
        Value::Real(f) => {
            h.update([2u8]);
            h.update(f.to_be_bytes());
        }
        Value::Text(t) => {
            h.update([3u8]);
            field(h, t);
        }
        Value::Blob(b) => {
            h.update([4u8]);
            h.update((b.len() as u64).to_be_bytes());
            h.update(b);
        }
    }
}

fn for_rows(
    src: &Connection,
    chosen: &[(String, i64, i64)],
    mut f: impl FnMut(&str, &[Value]) -> rusqlite::Result<()>,
) -> rusqlite::Result<()> {
    for (queue, lo, n) in chosen {
        for (table, sql) in COPY_TABLES {
            let mut stmt = src.prepare_cached(sql)?;
            let cols = stmt.column_count();
            let hi = lo + n - 1;
            let all: [&dyn rusqlite::ToSql; 3] = [queue, lo, &hi];
            let pc = stmt.parameter_count();
            let mut rows = stmt.query(&all[..pc])?;
            while let Some(r) = rows.next()? {
                let vals: Vec<Value> = (0..cols)
                    .map(|c| r.get::<_, Value>(c))
                    .collect::<Result<_, _>>()?;
                f(table, &vals)?;
            }
        }
    }
    Ok(())
}

fn content_digest(src: &Connection, chosen: &[(String, i64, i64)]) -> rusqlite::Result<[u8; 32]> {
    let mut h = Sha256::new();
    for_rows(src, chosen, |table, vals| {
        field(&mut h, table);
        for v in vals {
            hash_value(&mut h, v);
        }
        Ok(())
    })?;
    Ok(h.finalize().into())
}

fn copy_batches(
    src: &Connection,
    dst: &Connection,
    chosen: &[(String, i64, i64)],
) -> rusqlite::Result<[u8; 32]> {
    let mut h = Sha256::new();
    for_rows(src, chosen, |table, vals| {
        field(&mut h, table);
        for v in vals {
            hash_value(&mut h, v);
        }
        let marks = vec!["?"; vals.len()].join(",");
        dst.prepare_cached(&format!("INSERT INTO {table} VALUES ({marks})"))?
            .execute(rusqlite::params_from_iter(vals.iter()))?;
        Ok(())
    })?;
    Ok(h.finalize().into())
}

fn redelivery_rows(tx: &Connection, batch: &Batch<'_>) -> rusqlite::Result<BatchOutcome> {
    let b = batch.binding;
    let mut stmt = tx.prepare(
        "SELECT id,employee_id,name,start_month,amount FROM employee_work_item_v1
         WHERE queue_id=?1 AND workflow_id=?2 AND revision_hash=?3 AND profile_hash=?4 ORDER BY id",
    )?;
    let mut rows = stmt.query(params![
        b.queue_id,
        b.workflow_id,
        b.revision_hash,
        b.profile_hash
    ])?;
    let mut items = Vec::with_capacity(batch.rows.len());
    for employee in batch.rows {
        let Some(row) = rows.next()? else {
            return Ok(BatchOutcome::HoldIncomplete);
        };
        for (index, value) in [
            employee.id,
            employee.name,
            employee.start_month,
            employee.amount,
        ]
        .iter()
        .enumerate()
        {
            if row.get::<_, String>(index + 1)? != *value {
                return Ok(BatchOutcome::HoldIncomplete);
            }
        }
        items.push(Admission {
            item_id: row.get(0)?,
            inserted: false,
        });
    }
    if rows.next()?.is_some() {
        return Ok(BatchOutcome::HoldIncomplete);
    }
    Ok(BatchOutcome::Redelivery(items))
}

/// Verbatim production `blocked`.
fn blocked(tx: &Connection, target: &str, claimant: Option<i64>) -> rusqlite::Result<bool> {
    tx.prepare_cached(
        "SELECT 1 FROM employee_batch_v1 b
         JOIN employee_work_item_v1 i USING(queue_id)
         JOIN employee_work_attempt_v1 a ON a.item_id=i.id
         LEFT JOIN employee_save_v1 s USING(item_id,generation)
         LEFT JOIN employee_resolution_v2 r USING(item_id,generation)
         WHERE b.target_file_id=?1 AND i.id IS NOT ?2 AND (
           (?2 IS NOT NULL AND a.state<>'succeeded' AND r.decision IS NULL)
           OR (s.verified_at IS NULL AND s.item_id IS NOT NULL AND NOT EXISTS (
             SELECT 1 FROM employee_work_attempt_v1 successor
             LEFT JOIN employee_resolution_v2 decision USING(item_id,generation)
             WHERE successor.item_id=i.id AND successor.generation=2 AND r.decision='retry_unspent'
               AND (successor.state='succeeded' OR
                   (successor.prepared=0 AND decision.decision='abandoned_unresolved')))))",
    )?
    .exists(params![target, claimant])
}

fn target_available(
    tx: &Transaction<'_>,
    queue: &str,
    item_id: i64,
    expected: Option<&str>,
) -> Result<bool, ClaimError> {
    if incomplete(tx)? {
        return Err(ClaimError::IncompleteHistory);
    }
    let target: String = tx.query_row(
        "SELECT target_file_id FROM employee_batch_v1 WHERE queue_id=?1",
        [queue],
        |r| r.get(0),
    )?;
    if expected.is_some_and(|id| id != target) {
        return Err(ClaimError::IncompleteHistory);
    }
    Ok(!blocked(tx, &target, Some(item_id))?)
}

pub const OUTSTANDING: &str = "SELECT a.item_id, a.epoch, a.worker_incarnation, a.generation, a.expires_at_ms,
        a.state='needs_reconciliation'
 FROM employee_work_item_v1 AS item
 JOIN employee_work_attempt_v1 AS a ON a.item_id=item.id
 WHERE item.queue_id=?1 AND a.state IN ('processing', 'needs_reconciliation')
   AND NOT EXISTS(SELECT 1 FROM employee_resolution_v2 r WHERE r.item_id=a.item_id AND r.generation=a.generation)";

pub fn outstanding(db: &Connection, queue_id: &str) -> rusqlite::Result<Option<(Lease, bool)>> {
    db.query_row(OUTSTANDING, [queue_id], |row| {
        Ok((read_lease(row)?, row.get(5)?))
    })
    .optional()
}

fn deadline(now: i64, lease_ms: i64) -> Result<i64, ClaimError> {
    now.checked_add(lease_ms)
        .filter(|e| *e > now)
        .ok_or(ClaimError::InvalidLeaseDuration)
}

fn read_lease(row: &Row<'_>) -> rusqlite::Result<Lease> {
    Ok(Lease {
        item_id: row.get(0)?,
        epoch: row.get(1)?,
        worker_incarnation: row.get(2)?,
        generation: row.get(3)?,
        expires_at_ms: row.get(4)?,
    })
}

fn read_item(row: &Row<'_>) -> rusqlite::Result<crate::EmployeeWorkItem> {
    Ok(crate::EmployeeWorkItem {
        queue_id: row.get(0)?,
        employee_id: row.get(1)?,
        name: row.get(2)?,
        start_month: row.get(3)?,
        amount: row.get(4)?,
        workflow_id: row.get(5)?,
        revision_hash: row.get(6)?,
        profile_hash: row.get(7)?,
    })
}

fn require_attempt(tx: &Transaction<'_>, lease: &Lease, state: &str) -> Result<(), ClaimError> {
    let matches = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM employee_work_attempt_v1
         WHERE item_id=?1 AND epoch=?2 AND worker_incarnation=?3 AND generation=?4 AND expires_at_ms=?5 AND state=?6
               AND NOT EXISTS(SELECT 1 FROM employee_resolution_v2 WHERE item_id=?1 AND generation=?4))",
        params![lease.item_id, lease.epoch, lease.worker_incarnation, lease.generation, lease.expires_at_ms, state],
        |row| row.get(0),
    )?;
    if matches {
        Ok(())
    } else {
        Err(ClaimError::StaleLease)
    }
}

fn quarantine(tx: Transaction<'_>, lease: &Lease) -> Result<(), ClaimError> {
    tx.query_row("UPDATE employee_work_attempt_v1 SET state='needs_reconciliation' WHERE item_id=?1 AND generation=?2 RETURNING item_id",
        params![lease.item_id, lease.generation], |_| Ok(()))?;
    tx.commit()?;
    Ok(())
}

fn request_digest(item: &crate::EmployeeWorkItem) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"lensweft:employee-save:v1");
    for f in [
        &item.queue_id,
        &item.employee_id,
        &item.name,
        &item.start_month,
        &item.amount,
        &item.workflow_id,
        &item.revision_hash,
        &item.profile_hash,
    ] {
        hash.update((f.len() as u64).to_be_bytes());
        hash.update(f.as_bytes());
    }
    hash.finalize().into()
}

fn target_payload(item: &crate::EmployeeWorkItem) -> String {
    serde_json::to_string(&[&item.name, &item.start_month, &item.amount])
        .expect("strings serialize")
}

fn validate_note(note: &ResolutionNote<'_>) -> Result<(), ClaimError> {
    if [
        (note.actor, 256),
        (note.evidence, 1024),
        (note.reason, 1024),
    ]
    .into_iter()
    .all(|(v, l)| bounded(v, l) && !v.trim().is_empty())
    {
        Ok(())
    } else {
        Err(ClaimError::InvalidIdentity)
    }
}

fn record_note(
    tx: &Transaction<'_>,
    note: &ResolutionNote<'_>,
    lease: &Lease,
    decision: &str,
) -> rusqlite::Result<()> {
    tx.query_row(
        "INSERT INTO employee_resolution_v2 (item_id,generation,operation_id,actor,prior_state,decision,evidence,reason)
         SELECT i.id,?2,coalesce(o.operation_id,'legacy-item:' || i.id),?3,'needs_reconciliation',?4,?5,?6
         FROM employee_work_item_v1 i LEFT JOIN employee_operation_v2 o ON o.item_id=i.id WHERE i.id=?1 RETURNING item_id",
        params![lease.item_id, lease.generation, note.actor, decision, note.evidence, note.reason], |_| Ok(()))
}

enum Mode<'a> {
    Live,
    Quarantined,
    Operator(ResolutionNote<'a>),
}
impl Mode<'_> {
    fn check(
        &self,
        c: &DCoordinator,
        tx: &Transaction<'_>,
        lease: &Lease,
    ) -> Result<(), ClaimError> {
        match self {
            Self::Live => c.require_active(tx, lease).map(|_| ()),
            Self::Quarantined | Self::Operator(_) => {
                c.require_current(tx)?;
                require_attempt(tx, lease, "needs_reconciliation")
            }
        }
    }
}

/// One in-memory dispatch grant (port of production `SavePermit`).
#[must_use]
pub struct DPermit {
    lease: Lease,
    target_id: String,
    receipt: String,
    operation: String,
    key: String,
    payload: String,
}

impl DPermit {
    pub fn dispatch(
        self,
        c: &DCoordinator,
        db: &mut Connection,
        target: &Path,
    ) -> Result<(), ClaimError> {
        if file_identity(target).map_err(|_| ClaimError::TargetUnavailable)? != self.target_id {
            return Err(ClaimError::TargetUnavailable);
        }
        let tx = write_tx(db)?;
        c.require_active(&tx, &self.lease)?;
        let spent = tx.execute(
            "UPDATE employee_save_v1 SET permit_spent_at=CURRENT_TIMESTAMP
             WHERE item_id=?1 AND generation=?2 AND receipt=?3 AND target_file_id=?4 AND permit_spent_at IS NULL AND verified_at IS NULL",
            params![self.lease.item_id, self.lease.generation, self.receipt, self.target_id],
        )?;
        if spent != 1 {
            return Err(ClaimError::InvalidSavePermit);
        }
        tx.commit()?;
        let mut writer = open_durable(target, false).map_err(|_| ClaimError::TargetUnavailable)?;
        let save = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| ClaimError::TargetUnavailable)?;
        let tx = write_tx(db)?;
        c.require_active(&tx, &self.lease)?;
        tx.commit()?;
        if file_identity(target).map_err(|_| ClaimError::TargetUnavailable)? != self.target_id {
            return Err(ClaimError::TargetUnavailable);
        }
        let tagged = save.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('records') WHERE name='operation_id')",
            [],
            |r| r.get::<_, bool>(0),
        )?;
        if !tagged {
            save.execute_batch("ALTER TABLE records ADD COLUMN operation_id TEXT")
                .map_err(|_| ClaimError::TargetUnavailable)?;
        }
        save.execute(
            "INSERT INTO records(business_key,payload,receipt,operation_id) VALUES(?1,?2,?3,?4)",
            params![self.key, self.payload, self.receipt, self.operation],
        )
        .map_err(|_| ClaimError::TargetUnavailable)?;
        save.commit().map_err(|_| ClaimError::TargetUnavailable)
    }
}

// ---------------------------------------------------------------- read models

/// Attention projection: every unresolved attempt. Sealed batches have none by construction.
pub fn attention(db: &Connection) -> rusqlite::Result<Vec<(i64, i64, bool)>> {
    let mut stmt = db.prepare(
        "SELECT a.item_id, a.generation, a.state='needs_reconciliation' FROM employee_work_attempt_v1 a
         WHERE a.state IN ('processing','needs_reconciliation')
           AND NOT EXISTS(SELECT 1 FROM employee_resolution_v2 r WHERE r.item_id=a.item_id AND r.generation=a.generation)
         ORDER BY a.item_id, a.generation",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect();
    rows
}

/// One history row per item: id, employee, latest attempt generation and state, resolution.
pub type HistoryRow = (i64, String, Option<i64>, Option<String>, Option<String>);

const HISTORY: &str = "SELECT i.id, i.employee_id, a.generation, a.state, r.decision FROM employee_work_item_v1 i
     LEFT JOIN employee_work_attempt_v1 a ON a.item_id=i.id AND a.generation=(SELECT max(generation) FROM employee_work_attempt_v1 x WHERE x.item_id=i.id)
     LEFT JOIN employee_resolution_v2 r ON r.item_id=a.item_id AND r.generation=a.generation
     WHERE i.queue_id=?1 ORDER BY i.id";

/// Cross-segment history for one submission. Sealed rows are read only from a
/// file whose SHA-256 matches the manifest; otherwise the read fails closed.
pub fn history(dir: &Path, db: &Connection, queue_id: &str) -> Result<Vec<HistoryRow>, DError> {
    let key = db
        .query_row(
            &karch::kq(
                db,
                "SELECT state, segment_seq FROM d_batch_key WHERE queue_id=?1",
            )?,
            [queue_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
        )
        .optional()?;
    let read = |c: &Connection| -> rusqlite::Result<Vec<HistoryRow>> {
        let mut stmt = c.prepare(HISTORY)?;
        let rows = stmt
            .query_map([queue_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect();
        rows
    };
    match key {
        None => Ok(Vec::new()),
        Some((state, _)) if state == "active" => Ok(read(db)?),
        Some((_, seq)) => {
            let seq = seq.expect("segment");
            let row = manifest(db)?
                .into_iter()
                .find(|r| r.seq == seq)
                .ok_or_else(|| DError::SegmentIntegrity("missing manifest row".into()))?;
            let path = segment_dir(dir).join(segment_name(&row.kind, seq, &row.sha));
            if sha256_file(&path).ok().as_ref().map(|s| s.as_slice()) != Some(row.sha.as_slice()) {
                return Err(DError::SegmentIntegrity(format!(
                    "segment {seq} changed or missing"
                )));
            }
            verify_binding(db, &path, &row, &logical_queue(db)?)?;
            Ok(read(&open_segment(&path)?)?)
        }
    }
}

/// Directory size, including every file (manifest metadata lives in active.sqlite).
pub fn dir_bytes(dir: &Path) -> std::io::Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let md = entry.metadata()?;
        total += if md.is_dir() {
            dir_bytes(&entry.path())?
        } else {
            md.len()
        };
    }
    Ok(total)
}

pub fn active_items(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("SELECT count(*) FROM employee_work_item_v1", [], |r| {
        r.get(0)
    })
}

mod capacity;
mod integrity;
pub mod karch;
pub mod mbsha;
pub mod profile;
mod rehash;
pub mod sealimg;
pub use rehash::RehashPhases;
mod fence;
mod ledger;
pub mod obs;
mod precheck;
pub mod relaudit;
pub use fence::{
    checkpoint_fence_path, clear_checkpoint_fence, fence_auth_on, fence_on as ckpt_fence_on,
    fence_open, refresh_fence, wal_info, wal_scan, witness_path, write_checkpoint_fence, WalInfo,
    WalScan,
};
pub use precheck::*;
mod backup;
pub use backup::*;
mod recovery;
pub use capacity::*;
pub use ledger::*;
pub use recovery::*;
#[cfg(feature = "format5-lab-env")]
pub mod testkit;

/// Create (or open) an employee target for a Format 5 queue: the Format 4 `records`
/// table plus the D23 target journal (`lw_obs_meta` and its triggers), which the
/// production `inc` admission observation reads. A target without the journal is still
/// served, by a full observation at every admission.
pub fn initialize_target(path: &Path) -> Result<Connection, DError> {
    let target = crate::initialize_employee_target(path)
        .map_err(|e| DError::Io(std::io::Error::other(e.to_string())))?;
    obs::install_target_journal(&target)?;
    Ok(target)
}
pub use integrity::*;

#[cfg(test)]
mod bounded_wait_tests {
    use super::{bounded_wait_sleep, BOUNDED_WAIT_STEPS_MS};
    use std::time::Duration;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn follows_sqlite_schedule_while_time_is_left() {
        for (count, step) in BOUNDED_WAIT_STEPS_MS.iter().enumerate() {
            let got = bounded_wait_sleep(count as i32, Some(Duration::from_secs(1)));
            assert_eq!(got, Some(MS * *step as u32), "poll {count}");
        }
        // Past the table the last interval repeats; a negative count is the first poll.
        assert_eq!(
            bounded_wait_sleep(500, Some(Duration::from_secs(1))),
            Some(MS * 100)
        );
        assert_eq!(
            bounded_wait_sleep(-1, Some(Duration::from_secs(1))),
            Some(MS)
        );
    }

    #[test]
    fn never_sleeps_past_the_deadline() {
        assert_eq!(bounded_wait_sleep(9, Some(MS * 7)), Some(MS * 7));
        let tiny = Duration::from_micros(300);
        assert_eq!(bounded_wait_sleep(3, Some(tiny)), Some(tiny));
    }

    #[test]
    fn gives_up_at_or_after_the_deadline() {
        assert_eq!(bounded_wait_sleep(0, Some(Duration::ZERO)), None);
        // `checked_duration_since` is None once the deadline is behind us (late wake-up).
        assert_eq!(bounded_wait_sleep(4, None), None);
    }
}
