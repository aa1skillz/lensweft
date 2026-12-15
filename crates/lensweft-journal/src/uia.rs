//! Journal and authoritative verifier for the synthetic WinForms target.
use super::{open_durable, Result};
use rusqlite::functions::FunctionFlags;
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

// OS store identities always start with the hex GUID. Older verifiers compare
// the entire binding, so they cannot verify a store with recorded partial evidence.
const PARTIAL_BINDING: &str = "partial:";

// The native harness drains this diagnostic stream separately from the receipt/report.
fn timed<T>(stage: &str, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    if std::env::var_os("LENSWEFT_UIA_TIMING").is_none() {
        return operation();
    }
    eprintln!("timing {stage} started");
    let start = Instant::now();
    let value = operation()?;
    eprintln!("timing {stage} {}", start.elapsed().as_micros());
    Ok(value)
}

#[cfg(windows)]
fn object_id(file: &File) -> io::Result<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandleEx, FILE_ID_INFO,
    };
    let mut id = FILE_ID_INFO::default();
    // The handle is owned by file throughout this call. The buffer has exactly
    // the layout and size required for FileIdInfo.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut id as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(format!(
        "{:016x}-{:032x}",
        id.VolumeSerialNumber,
        u128::from_be_bytes(id.FileId.Identifier)
    ))
}

#[cfg(unix)]
fn object_id(file: &File) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let stat = file.metadata()?;
    Ok(format!("{}-{}", stat.dev(), stat.ino()))
}

fn read_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ,
        };
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    options.open(path)
}

// A durable one-use dispatch grant for each new native attempt. The worker
// redeems it in this journal immediately before its first SetValue, so an
// unredeemed grant proves that no UIA mutation of that attempt happened.
// Both transitions are conditional and one-way: redeem requires that the
// grant was never fenced, and fencing (the only way to authorize a successor)
// requires that it was never redeemed. SQLite serializes the two.
const GRANT_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS uia_grant (
    receipt TEXT PRIMARY KEY NOT NULL,
    employee TEXT NOT NULL,
    generation INTEGER NOT NULL CHECK (generation IN (1, 2)),
    amount TEXT NOT NULL,
    store_id TEXT NOT NULL,
    issued_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    redeemed_at TEXT,
    fenced_at TEXT,
    UNIQUE (employee, generation),
    CHECK (redeemed_at IS NULL OR fenced_at IS NULL)
) STRICT;
CREATE TABLE IF NOT EXISTS uia_resolution (
    employee TEXT NOT NULL,
    generation INTEGER NOT NULL CHECK (generation = 1),
    actor TEXT NOT NULL,
    decided_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    prior_state TEXT NOT NULL,
    decision TEXT NOT NULL CHECK (decision = 'retry_unspent'),
    prior_receipt TEXT NOT NULL UNIQUE,
    successor_receipt TEXT NOT NULL UNIQUE,
    evidence TEXT NOT NULL,
    reason TEXT NOT NULL,
    PRIMARY KEY (employee, generation)
) STRICT;
CREATE TRIGGER IF NOT EXISTS uia_grant_permanent BEFORE DELETE ON uia_grant
BEGIN SELECT RAISE(ABORT, 'grant history is permanent'); END;
CREATE TRIGGER IF NOT EXISTS uia_grant_one_way BEFORE UPDATE ON uia_grant
WHEN NEW.receipt IS NOT OLD.receipt OR NEW.employee IS NOT OLD.employee
  OR NEW.generation IS NOT OLD.generation OR NEW.amount IS NOT OLD.amount
  OR NEW.store_id IS NOT OLD.store_id OR NEW.issued_at IS NOT OLD.issued_at
  OR (OLD.redeemed_at IS NOT NULL AND NEW.redeemed_at IS NOT OLD.redeemed_at)
  OR (OLD.fenced_at IS NOT NULL AND NEW.fenced_at IS NOT OLD.fenced_at)
BEGIN SELECT RAISE(ABORT, 'grant transitions are one-way'); END;
CREATE TRIGGER IF NOT EXISTS uia_resolution_immutable BEFORE UPDATE ON uia_resolution
BEGIN SELECT RAISE(ABORT, 'resolution audit is immutable'); END;
CREATE TRIGGER IF NOT EXISTS uia_resolution_permanent BEFORE DELETE ON uia_resolution
BEGIN SELECT RAISE(ABORT, 'resolution audit is immutable'); END;
CREATE TABLE IF NOT EXISTS uia_journal_identity (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    file_id TEXT NOT NULL,
    bound_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
CREATE TABLE IF NOT EXISTS uia_journal_quarantine (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    observed_file_id TEXT NOT NULL,
    detected_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;
CREATE TRIGGER IF NOT EXISTS uia_journal_identity_fixed BEFORE UPDATE ON uia_journal_identity
BEGIN SELECT RAISE(ABORT, 'journal identity is fixed'); END;
CREATE TRIGGER IF NOT EXISTS uia_journal_identity_permanent BEFORE DELETE ON uia_journal_identity
BEGIN SELECT RAISE(ABORT, 'journal identity is fixed'); END;
CREATE TRIGGER IF NOT EXISTS uia_journal_quarantine_fixed BEFORE UPDATE ON uia_journal_quarantine
BEGIN SELECT RAISE(ABORT, 'journal quarantine is permanent'); END;
CREATE TRIGGER IF NOT EXISTS uia_journal_quarantine_permanent BEFORE DELETE ON uia_journal_quarantine
BEGIN SELECT RAISE(ABORT, 'journal quarantine is permanent'); END;
CREATE TRIGGER IF NOT EXISTS uia_grant_insert_verified BEFORE INSERT ON uia_grant
BEGIN SELECT RAISE(ABORT, 'journal identity not verified') WHERE lensweft_journal_verified() IS NOT 1; END;
CREATE TRIGGER IF NOT EXISTS uia_grant_update_verified BEFORE UPDATE ON uia_grant
BEGIN SELECT RAISE(ABORT, 'journal identity not verified') WHERE lensweft_journal_verified() IS NOT 1; END;
CREATE TRIGGER IF NOT EXISTS uia_resolution_insert_verified BEFORE INSERT ON uia_resolution
BEGIN SELECT RAISE(ABORT, 'journal identity not verified') WHERE lensweft_journal_verified() IS NOT 1; END;
";

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

fn grant_table_exists(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='uia_grant')",
        [],
        |r| r.get(0),
    )?)
}

// Grant authority lives in one physical journal file. Every byte of a copy,
// a restored backup or a synced replica also says "unredeemed", so a grant
// could be spent once per copy, and a restore could forget a redemption and
// let retry authorize a successor (ADR C: bypassable authority). The journal
// records the OS identity of the file its first grant was minted in; a file
// with any other identity is quarantined durably, inside that file, and can
// never redeem, retry or mint grants again. Read-only recovery still works.
// Not detected: older bytes written back into the same file (same identity).
// Identity of the journal file this connection has open, read without a
// second handle on Unix.
#[cfg(windows)]
fn journal_file_id(_db: &Connection, directory: &Path) -> Result<String> {
    // SQLite's win32 VFS opens the journal with FILE_SHARE_READ|FILE_SHARE_WRITE
    // and no FILE_SHARE_DELETE, so while this connection is open the path cannot
    // be renamed, deleted or replaced and this handle names the same file.
    // Closing it releases nothing of SQLite's: Windows byte-range locks belong to
    // the handle that took them.
    Ok(object_id(&File::open(directory.join("uia.sqlite3"))?)?)
}

#[cfg(unix)]
fn journal_file_id(db: &Connection, directory: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    // stat, not open: closing any descriptor of a file drops every POSIX lock
    // this process holds on it, SQLite's included, and another connection could
    // then checkpoint and delete the WAL under an open write transaction.
    let stat = std::fs::metadata(directory.join("uia.sqlite3"))?;
    // The path must still name the file SQLite opened. A rename or a replacement
    // in between fails closed.
    let mut moved: std::ffi::c_int = 0;
    // The connection and the out-parameter outlive the call; "main" is the
    // journal itself.
    let rc = unsafe {
        rusqlite::ffi::sqlite3_file_control(
            db.handle(),
            c"main".as_ptr(),
            rusqlite::ffi::SQLITE_FCNTL_HAS_MOVED,
            (&mut moved as *mut std::ffi::c_int).cast(),
        )
    };
    if rc != rusqlite::ffi::SQLITE_OK || moved != 0 {
        return Err("journal path no longer names the open journal".into());
    }
    // Unix reuses a deleted file's inode number at once (delete, then copy a
    // backup in). Its birth time is new. NTFS/ReFS file IDs already carry a
    // reuse sequence number.
    let id = format!("{}-{}", stat.dev(), stat.ino());
    if let Ok(born) = stat.created() {
        let born = born
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        return Ok(format!("{id}-{}", born.as_nanos()));
    }
    Ok(id)
}

// Grant and audit writes fire triggers that call this function. Only a
// connection that has just matched the journal's identity registers it, so a
// build without the identity check (or a connection that skipped it) cannot
// redeem, fence, mint or resolve: its statement fails to prepare.
fn verified(db: &Connection) -> Result<()> {
    db.create_scalar_function(
        "lensweft_journal_verified",
        0,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_INNOCUOUS,
        |_| Ok(1),
    )?;
    Ok(())
}

// ADR A/C rollback switch, shared with the native lab: no new grants, no
// redemption and no retry transition. Recovery and audit stay available.
fn dispatch_disabled() -> bool {
    std::env::var_os("LENSWEFT_DISABLE_NATIVE_DISPATCH").is_some_and(|value| value == "1")
}

// Bring an existing grant journal up to the current guards in a transaction
// of its own, committed before any business transaction starts. The guards
// must not share a transaction with an operation that can be refused or fail:
// a rolled-back refusal would also roll back the guards, and an older build
// could then redeem and retry in a journal this build had already touched.
// Only idempotent DDL runs here, so nothing of an operation commits early.
// A journal that never minted a grant is left alone: its grant tables are
// created atomically with its identity binding by the first durable intent.
fn migrate_grant_schema(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if grant_table_exists(&tx)? {
        tx.execute_batch(GRANT_SCHEMA)?;
        fault("migrate-before-commit");
        tx.commit()?;
    }
    Ok(())
}

fn quarantined(tx: &Transaction<'_>, directory: &Path) -> Result<bool> {
    // Journals with grants from a build before identity binding have none.
    tx.execute_batch(GRANT_SCHEMA)?;
    if tx
        .query_row("SELECT 1 FROM uia_journal_quarantine", [], |_| Ok(()))
        .optional()?
        .is_some()
    {
        return Ok(true);
    }
    let current = journal_file_id(tx, directory)?;
    let bound: Option<String> = tx
        .query_row("SELECT file_id FROM uia_journal_identity", [], |r| r.get(0))
        .optional()?;
    if bound.as_deref() == Some(current.as_str()) {
        verified(tx)?;
        return Ok(false);
    }
    // Missing identity (a journal from an earlier build) fails closed too.
    tx.execute(
        "INSERT INTO uia_journal_quarantine(id, observed_file_id) VALUES (1, ?1)",
        [current],
    )?;
    Ok(true)
}

// Debug-only crash points for the integration tests. Release builds ignore them.
fn fault(point: &str) {
    #[cfg(debug_assertions)]
    if std::env::var("LENSWEFT_UIA_FAULT").as_deref() == Ok(point) {
        std::process::exit(57);
    }
    #[cfg(not(debug_assertions))]
    let _ = point;
}

fn open_contended(directory: &Path) -> Result<Connection> {
    let db = open_durable(&directory.join("uia.sqlite3"), false)?;
    db.busy_timeout(Duration::from_secs(5))?;
    Ok(db)
}

/// Spend the grant of the current attempt. `Ok(false)` means the grant is
/// missing, already redeemed, fenced, bound to another request or its intent
/// is no longer outstanding: the caller must not mutate the target.
pub fn redeem(directory: &Path, receipt: &str, key: &str, amount: &str) -> Result<bool> {
    if dispatch_disabled() {
        return Ok(false);
    }
    let mut db = open_contended(directory)?;
    migrate_grant_schema(&mut db)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !grant_table_exists(&tx)? {
        return Ok(false);
    }
    if quarantined(&tx, directory)? {
        tx.commit()?;
        return Ok(false);
    }
    let redeemed = tx.execute(
        &format!(
            "UPDATE uia_grant SET redeemed_at={NOW}
             WHERE receipt=?1 AND employee=?2 AND amount=?3
               AND redeemed_at IS NULL AND fenced_at IS NULL
               AND EXISTS (SELECT 1 FROM uia_save s
                   WHERE s.receipt=?1 AND s.employee=?2 AND s.amount=?3
                     AND s.store_id=uia_grant.store_id
                     AND s.certainty='intent' AND s.duplicate_seen=0)"
        ),
        params![receipt, key, amount],
    )?;
    fault("redeem-before-commit");
    tx.commit()?;
    Ok(redeemed == 1)
}

/// Authorize at most one generation-2 attempt for an operation whose first
/// durable grant was provably never redeemed (ADR C). One IMMEDIATE transaction
/// fences the old grant, binds the successor to the same request and store and
/// records the audit row. Returns the successor receipt or a refusal reason.
pub fn retry(
    directory: &Path,
    store: &Path,
    key: &str,
    actor: &str,
    reason: &str,
) -> Result<std::result::Result<String, &'static str>> {
    let bounded = |text: &str| {
        !text.trim().is_empty() && text.len() <= 200 && !text.chars().any(char::is_control)
    };
    if !bounded(actor) || actor.len() > 64 || !bounded(reason) {
        return Err("actor and reason must be short printable text".into());
    }
    if dispatch_disabled() {
        return Ok(Err("native_dispatch_disabled"));
    }
    let mut db = open_contended(directory)?;
    migrate_grant_schema(&mut db)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !grant_table_exists(&tx)? {
        return Ok(Err("no_durable_grant"));
    }
    if quarantined(&tx, directory)? {
        tx.commit()?;
        return Ok(Err("journal_quarantined"));
    }
    type Current = (
        String,
        String,
        String,
        Option<String>,
        bool,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let current: Option<Current> = tx
        .query_row(
            "SELECT s.receipt, s.store_id, s.certainty, s.reason, s.duplicate_seen,
                    g.generation, g.redeemed_at, g.fenced_at, g.store_id
             FROM uia_save s LEFT JOIN uia_grant g ON g.receipt=s.receipt AND g.employee=s.employee
                 AND g.amount=s.amount
             WHERE s.employee=?1",
            [key],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            },
        )
        .optional()?;
    let Some((
        receipt,
        store_id,
        certainty,
        prior,
        duplicate_seen,
        generation,
        redeemed,
        fenced,
        granted_store,
    )) = current
    else {
        return Ok(Err("unknown_operation"));
    };
    let refusal = match generation {
        None => Some("no_durable_grant"),
        Some(_) if granted_store.as_deref() != Some(bound_store(&store_id)) => {
            Some("grant_mismatch")
        }
        Some(2) => Some("successor_exists"),
        Some(_) if redeemed.is_some() => Some("grant_redeemed"),
        Some(_) if fenced.is_some() => Some("grant_fenced"),
        Some(_) if duplicate_seen => Some("previous_duplicate"),
        Some(_) if store_id.starts_with(PARTIAL_BINDING) => Some("partial_history"),
        // A quiescent recovery must already have classified the intent as absent.
        Some(_) if certainty != "uncertain" || prior.as_deref() != Some("absent") => {
            Some("requires_absent_reconciliation")
        }
        Some(_) => None,
    };
    if let Some(refusal) = refusal {
        return Ok(Err(refusal));
    }
    if PartialHistory::read(&tx, &store_id)?.is_some() {
        return Ok(Err("partial_history"));
    }
    // Re-read the authoritative target under its ownership lock. This is a
    // consistency check, not the authority: the unredeemed grant is.
    let Ok((_ownership, target)) = observe(store) else {
        return Ok(Err("target_unavailable"));
    };
    if target.id != store_id {
        return Ok(Err("wrong_store"));
    }
    if target.partial.is_some() {
        return Ok(Err("partial_target"));
    }
    if target.rows.contains_key(key) {
        return Ok(Err("target_row_present"));
    }
    let fenced = tx.execute(
        &format!(
            "UPDATE uia_grant SET fenced_at={NOW}
             WHERE receipt=?1 AND generation=1 AND redeemed_at IS NULL AND fenced_at IS NULL"
        ),
        [&receipt],
    )?;
    if fenced != 1 {
        return Ok(Err("grant_redeemed"));
    }
    let successor: String = tx.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
    let rebound = tx.execute(
        "UPDATE uia_save SET receipt=?3, certainty='intent', reason=NULL
         WHERE employee=?1 AND receipt=?2 AND certainty='uncertain'",
        params![key, receipt, successor],
    )?;
    if rebound != 1 {
        return Err("intent changed during retry".into());
    }
    tx.execute(
        "INSERT INTO uia_grant(receipt, employee, generation, amount, store_id)
         SELECT receipt, employee, 2, amount, store_id FROM uia_save WHERE employee=?1",
        [key],
    )?;
    let evidence = serde_json::json!({
        "grant": "never_redeemed", "target_rows": target.count, "employee_rows": 0,
    })
    .to_string();
    tx.execute(
        "INSERT INTO uia_resolution(employee, generation, actor, prior_state, decision,
             prior_receipt, successor_receipt, evidence, reason)
         VALUES (?1, 1, ?2, 'uncertain:absent', 'retry_unspent', ?3, ?4, ?5, ?6)",
        params![key, actor, receipt, successor, evidence, reason],
    )?;
    fault("retry-before-commit");
    tx.commit()?;
    fault("retry-after-commit");
    Ok(Ok(successor))
}

pub fn intent(
    directory: &Path,
    store: &Path,
    key: &str,
    amount: &str,
    durable_grant: bool,
) -> Result<String> {
    if key.trim().is_empty() {
        return Err("empty business key".into());
    }
    if durable_grant && dispatch_disabled() {
        return Err("native dispatch is disabled; no new grants".into());
    }
    let mut target = timed("journal_preflight", || Target::read(store))?;
    if target.partial.is_some() {
        return Err("fixture records are incomplete".into());
    }
    if target.rows.contains_key(key) {
        return Err("business key already exists in the fixture".into());
    }
    let mut db = timed("journal_prepare", || {
        let mut db = open_durable(&directory.join("uia.sqlite3"), true)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS uia_save (
            employee TEXT PRIMARY KEY NOT NULL, amount TEXT NOT NULL, store_id TEXT NOT NULL,
            receipt TEXT UNIQUE NOT NULL DEFAULT (hex(randomblob(16))),
            certainty TEXT NOT NULL DEFAULT 'intent'
                CHECK (certainty IN ('intent','uncertain','verified_applied')),
            reason TEXT, last_verified_row INTEGER, duplicate_seen INTEGER NOT NULL DEFAULT 0,
            CHECK ((certainty = 'uncertain') = (reason IS NOT NULL)),
            CHECK (certainty != 'verified_applied' OR last_verified_row IS NOT NULL)
        );",
        )?;
        migrate_grant_schema(&mut db)?;
        Ok(db)
    })?;
    // In this one-Save-per-employee run the key is also the operation ID.
    // An existing intent (including an uncertain one) can never grant a second Save.
    timed("journal_commit", || {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let history = PartialHistory::read(&tx, &target.id)?;
        let store_id = if history.is_some() {
            let continuous =
                check_partial_history(&tx, &mut target, history, true, &mut Target::fingerprint)?;
            protect_partial_bindings(&tx)?;
            let binding = format!("{PARTIAL_BINDING}{}", target.id);
            if !continuous {
                tx.execute(
                    "UPDATE uia_save SET certainty='uncertain', reason='partial_history_changed'
                     WHERE store_id=?1",
                    [&binding],
                )?;
                tx.commit()?;
                return Err("fixture records lost previously observed evidence".into());
            }
            binding
        } else {
            target.id
        };
        if durable_grant {
            tx.execute_batch(GRANT_SCHEMA)?;
            tx.execute(
                "INSERT INTO uia_journal_identity(id, file_id)
                 SELECT 1, ?1 WHERE NOT EXISTS (SELECT 1 FROM uia_grant)
                 ON CONFLICT(id) DO NOTHING",
                [journal_file_id(&tx, directory)?],
            )?;
            if quarantined(&tx, directory)? {
                tx.commit()?;
                return Err("journal is a copy or restore; native grants are quarantined".into());
            }
        }
        tx.execute(
            "INSERT INTO uia_save(employee, amount, store_id) VALUES (?1, ?2, ?3)",
            (key, amount, store_id),
        )?;
        // The grant commits with the intent, before any dispatch can exist.
        if durable_grant {
            tx.execute(
                "INSERT INTO uia_grant(receipt, employee, generation, amount, store_id)
                 SELECT receipt, employee, 1, amount, store_id FROM uia_save WHERE employee=?1",
                [key],
            )?;
        }
        Ok(tx.commit()?)
    })?;
    let receipt = timed("journal_receipt", || {
        Ok(db.query_row(
            "SELECT receipt FROM uia_save WHERE employee=?1",
            [key],
            |r| r.get(0),
        )?)
    })?;
    timed("journal_close", || {
        drop(db);
        Ok(receipt)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Record {
    employee_id: String,
    amount: String,
    // Legacy rows without a receipt still count towards business-key multiplicity.
    #[serde(default, deserialize_with = "read_receipt")]
    receipt: Option<String>,
}

fn read_receipt<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

struct Target {
    id: String,
    rows: HashMap<String, Vec<(i64, Record)>>,
    count: usize,
    partial: Option<PartialEvidence>,
    records: File,
}

#[derive(Clone, Copy, Serialize)]
struct PartialEvidence {
    readable_rows: usize,
    // First byte of the first row we cannot trust, measured from the start of the file.
    damaged_from: u64,
    reason: &'static str,
}

impl Target {
    fn read(store: &Path) -> Result<Self> {
        let directory = read_file(store)?;
        let mut manifest = read_file(&store.join("store.id"))?;
        let records = read_file(&store.join("lensweft-qa-records.jsonl"))?;
        let mut guid = String::new();
        manifest.read_to_string(&mut guid)?;
        if guid.len() != 32 || !guid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid fixture store identity".into());
        }
        let id = format!(
            "{guid}/{}/{}/{}",
            object_id(&directory)?,
            object_id(&manifest)?,
            object_id(&records)?
        );
        let mut reader = BufReader::new(records);
        let mut line = Vec::new();
        let mut rows = HashMap::new();
        let mut count = 0;
        let mut offset = 0;
        let partial = loop {
            line.clear();
            let reason = match reader.read_until(b'\n', &mut line) {
                Ok(0) => break None,
                Err(error) if offset == 0 && line.is_empty() => return Err(error.into()),
                Err(_) => "read_error",
                Ok(_) if !line.ends_with(b"\n") => "unterminated_row",
                Ok(_) => match serde_json::from_slice::<Record>(&line) {
                    Ok(row) if !row.employee_id.trim().is_empty() => {
                        count += 1;
                        rows.entry(row.employee_id.clone())
                            .or_insert_with(Vec::new)
                            .push((count as i64, row));
                        offset += line.len() as u64;
                        continue;
                    }
                    _ => "malformed_row",
                },
            };
            break Some(PartialEvidence {
                readable_rows: count,
                damaged_from: offset,
                reason,
            });
        };
        Ok(Self {
            id,
            rows,
            count,
            partial,
            records: reader.into_inner(),
        })
    }

    fn fingerprint(&mut self, length: u64) -> io::Result<(u64, Vec<u8>)> {
        self.records.rewind()?;
        let mut hash = Sha256::new();
        let count = io::copy(&mut (&mut self.records).take(length), &mut hash)?;
        Ok((count, hash.finalize().to_vec()))
    }
}

#[derive(Default)]
struct PartialHistory {
    bytes: i64,
    digest: Vec<u8>,
    discontinuity: bool,
}

impl PartialHistory {
    fn table_exists(db: &Connection) -> Result<bool> {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='uia_partial_history')",
            [], |r| r.get(0),
        )?)
    }

    fn read(db: &Connection, id: &str) -> Result<Option<Self>> {
        if !Self::table_exists(db)? {
            return Ok(None);
        }
        Ok(db
            .query_row(
                "SELECT bytes, digest, discontinuity FROM uia_partial_history WHERE store_id=?1",
                [id],
                |r| {
                    Ok(Self {
                        bytes: r.get(0)?,
                        digest: r.get(1)?,
                        discontinuity: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    fn write(&self, tx: &Transaction<'_>, id: &str) -> Result<()> {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS uia_partial_history (
                store_id TEXT PRIMARY KEY NOT NULL, bytes INTEGER NOT NULL, digest BLOB NOT NULL,
                discontinuity INTEGER NOT NULL)",
        )?;
        tx.execute(
            "INSERT INTO uia_partial_history VALUES (?1,?2,?3,?4)
             ON CONFLICT(store_id) DO UPDATE SET bytes=excluded.bytes, digest=excluded.digest,
                 discontinuity=excluded.discontinuity",
            params![id, self.bytes, self.digest, self.discontinuity],
        )?;
        Ok(())
    }
}

// A later clean snapshot can settle a torn append only if the bytes we saw
// still exist. Deleting the uncertain suffix could erase a second effect.
fn history_matches(
    history: Option<&PartialHistory>,
    fingerprint: impl FnOnce(u64) -> io::Result<(u64, Vec<u8>)>,
) -> bool {
    let Some(prior) = history else { return true };
    if prior.discontinuity {
        return false;
    }
    let Ok(length) = u64::try_from(prior.bytes) else {
        return false;
    };
    match fingerprint(length) {
        Ok((bytes, digest)) => bytes == length && digest == prior.digest,
        Err(error) => {
            eprintln!("fixture fingerprint: {error}");
            false
        }
    }
}

fn protect_partial_bindings(tx: &Transaction<'_>) -> Result<()> {
    // Migrate bindings recorded before this protection was introduced. Keep
    // receipt, rowid, duplicate history and last verification evidence intact.
    tx.execute(
        "UPDATE uia_save SET store_id=?1 || store_id, certainty='uncertain',
             reason='partial_history_changed'
         WHERE store_id IN (SELECT store_id FROM uia_partial_history)",
        [PARTIAL_BINDING],
    )?;
    tx.execute_batch(
        "CREATE TRIGGER IF NOT EXISTS uia_partial_require_protected_binding
         BEFORE INSERT ON uia_save
         WHEN EXISTS (SELECT 1 FROM uia_partial_history WHERE store_id=NEW.store_id)
         BEGIN
             SELECT RAISE(ABORT, 'store requires partial evidence recovery');
         END;",
    )?;
    Ok(())
}

// Hold the fixture's ownership lock from before reading until SQLite commits.
fn observe(store: &Path) -> Result<(File, Target)> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let ownership = options.open(store.join("lensweft-qa.lock"))?;
    ownership.try_lock()?;
    Ok((ownership, Target::read(store)?))
}

#[derive(Default, Serialize)]
struct Report {
    intents: usize,
    rows: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    partial: Option<PartialEvidence>,
    verified: usize,
    duplicates: usize,
    unexpected_rows: usize,
    attention: Vec<Attention>,
    // Additive: grant authority in this journal file is permanently refused.
    journal_quarantined: bool,
}

#[derive(Serialize)]
struct Attention {
    employee: String,
    reason: &'static str,
}

pub fn recover(directory: &Path, store: &Path) -> Result<ExitCode> {
    let mut db = open_durable(&directory.join("uia.sqlite3"), false)?;
    migrate_grant_schema(&mut db)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // A copy or restore found here is recorded, so it can never redeem later.
    let journal_quarantined = grant_table_exists(&tx)? && quarantined(&tx, directory)?;
    let (mut report, _ownership) = reconcile(&tx, store, true)?;
    report.journal_quarantined = journal_quarantined;
    timed("recovery_commit", || Ok(tx.commit()?))?;
    println!("{}", serde_json::to_string(&report)?);
    Ok(
        if report.intents > 0 && report.attention.is_empty() && report.unexpected_rows == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        },
    )
}

// Inspect the same authoritative observations without changing the journal.
// Emit only aggregates and the last committed ordinal from a fresh lab journal.
pub fn evidence(directory: &Path, store: &Path) -> Result<ExitCode> {
    use serde_json::json;

    let journal = directory.join("uia.sqlite3");
    if journal.try_exists()? {
        let mut db = Connection::open_with_flags(journal, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        // The diagnostic caller has five seconds for the entire process.
        // A busy journal is unavailable, not evidence of an empty ledger.
        db.busy_timeout(Duration::ZERO)?;
        let tx = db.transaction()?;
        let has_table: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='uia_save')",
            [],
            |row| row.get(0),
        )?;
        if has_table {
            let last: Option<(i64, String)> = tx
                .query_row(
                    "SELECT rowid, certainty FROM uia_save ORDER BY rowid DESC LIMIT 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (report, _ownership) = reconcile(&tx, store, false)?;
            let mut attention = std::collections::BTreeMap::new();
            for entry in report.attention {
                *attention.entry(entry.reason).or_insert(0) += 1;
            }
            let last = last.map(|(ordinal, certainty)| {
                let certainty = match certainty.as_str() {
                    "intent" => "intent",
                    "uncertain" => "uncertain",
                    "verified_applied" => "verified_applied",
                    _ => "unknown",
                };
                json!({"ordinal": ordinal, "certainty": certainty})
            });
            let mut summary = json!({
                "status": "observed", "last_durable_intent": last,
                "intents": report.intents, "rows": report.rows, "verified": report.verified,
                "duplicates": report.duplicates, "unexpected_rows": report.unexpected_rows,
                "attention_by_reason": attention,
            });
            if let Some(partial) = report.partial {
                summary["partial"] = json!(partial);
            }
            println!("{summary}");
            return Ok(ExitCode::SUCCESS);
        }
    }
    println!("{{\"status\":\"no_journal_intents\"}}");
    Ok(ExitCode::SUCCESS)
}

fn reconcile(tx: &Transaction<'_>, store: &Path, persist: bool) -> Result<(Report, Option<File>)> {
    let mut snapshot = timed("recovery_observe", || Ok(observe(store)))?
        .map_err(|err| eprintln!("fixture snapshot: {err}"))
        .ok();
    let report = reconcile_target(
        tx,
        snapshot.as_mut().map(|(_, target)| target),
        persist,
        Target::fingerprint,
    )?;
    Ok((report, snapshot.map(|(ownership, _)| ownership)))
}

fn reconcile_target(
    tx: &Transaction<'_>,
    mut snapshot: Option<&mut Target>,
    persist: bool,
    mut fingerprint: impl FnMut(&mut Target, u64) -> io::Result<(u64, Vec<u8>)>,
) -> Result<Report> {
    let mut query =
        tx.prepare("SELECT employee, amount, store_id, receipt, duplicate_seen FROM uia_save ORDER BY employee")?;
    let intents: Vec<(String, String, String, String, bool)> = query
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    drop(query);
    let mut continuous = true;
    if let Some(target) = &mut snapshot {
        if intents
            .iter()
            .any(|(_, _, id, _, _)| bound_store(id) == target.id)
        {
            let history = PartialHistory::read(tx, &target.id)?;
            continuous = check_partial_history(tx, target, history, persist, &mut fingerprint)?;
        }
    }
    if persist && PartialHistory::table_exists(tx)? {
        protect_partial_bindings(tx)?;
    }
    let mut report = Report {
        rows: snapshot
            .as_ref()
            .filter(|s| s.partial.is_none())
            .map(|s| s.count),
        partial: snapshot.as_ref().and_then(|s| s.partial),
        ..Report::default()
    };
    for (key, amount, store_id, receipt, duplicate_seen) in intents {
        report.intents += 1;
        let observation = match &mut snapshot {
            None => Err("target_unavailable"),
            Some(s) if s.id != bound_store(&store_id) => Err("wrong_store"),
            Some(s) => match s.rows.remove(&key).as_deref() {
                Some([_, _, ..]) => {
                    report.duplicates += 1;
                    Err("duplicate_key")
                }
                _ if s.partial.is_some() => Err("partial_target"),
                Some([_]) | None if duplicate_seen => Err("previous_duplicate"),
                _ if !continuous => Err("partial_history_changed"),
                Some([]) | None => Err("absent"),
                Some([(_, observed)]) if observed.amount != amount => Err("payload_mismatch"),
                Some([(_, observed)]) if observed.receipt.as_deref() != Some(&receipt) => {
                    Err("receipt_mismatch")
                }
                Some([(index, _)]) => Ok(*index),
            },
        };
        let (certainty, reason, evidence) = match observation {
            Ok(index) => {
                report.verified += 1;
                ("verified_applied", None, Some(index))
            }
            Err(reason) => {
                report.attention.push(Attention {
                    employee: key.clone(),
                    reason,
                });
                ("uncertain", Some(reason), None)
            }
        };
        if persist {
            tx.execute(
                "UPDATE uia_save SET certainty=?2, reason=?3,
             last_verified_row=COALESCE(?4,last_verified_row),
             duplicate_seen=MAX(duplicate_seen, ?5) WHERE employee=?1",
                params![
                    key,
                    certainty,
                    reason,
                    evidence,
                    reason == Some("duplicate_key")
                ],
            )?;
        }
    }
    if let Some(s) = &snapshot {
        report.unexpected_rows = s.rows.values().map(Vec::len).sum();
    }
    Ok(report)
}

fn check_partial_history(
    tx: &Transaction<'_>,
    target: &mut Target,
    history: Option<PartialHistory>,
    persist: bool,
    fingerprint: &mut impl FnMut(&mut Target, u64) -> io::Result<(u64, Vec<u8>)>,
) -> Result<bool> {
    let mut continuous = history_matches(history.as_ref(), |length| fingerprint(target, length));
    if !persist {
        return Ok(continuous);
    }
    if let Some(partial) = target.partial.filter(|_| continuous) {
        if partial.reason != "read_error" {
            match fingerprint(target, u64::MAX) {
                Ok((bytes, digest)) if bytes > partial.damaged_from => {
                    PartialHistory {
                        bytes: i64::try_from(bytes)?,
                        digest,
                        discontinuity: false,
                    }
                    .write(tx, &target.id)?;
                    return Ok(true);
                }
                Ok(_) => {}
                Err(error) => eprintln!("fixture fingerprint: {error}"),
            }
        }
        continuous = false;
    }
    if !continuous {
        PartialHistory {
            discontinuity: true,
            ..history.unwrap_or_default()
        }
        .write(tx, &target.id)?;
    }
    Ok(continuous)
}

fn bound_store(binding: &str) -> &str {
    binding.strip_prefix(PARTIAL_BINDING).unwrap_or(binding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    fn journal_fixture(name: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("lensweft-identity-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    // POSIX locks this process holds on the journal, from /proc/locks.
    #[cfg(target_os = "linux")]
    fn locks_held(journal: &Path) -> usize {
        use std::os::unix::fs::MetadataExt;
        let inode = std::fs::metadata(journal).unwrap().ino();
        let me = format!(" {} ", std::process::id());
        std::fs::read_to_string("/proc/locks")
            .unwrap()
            .lines()
            .filter(|line| line.contains(&me) && line.contains(&format!(":{inode} ")))
            .count()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reading_the_journal_identity_keeps_sqlites_locks() -> Result<()> {
        let directory = journal_fixture("locks");
        let journal = directory.join("uia.sqlite3");
        let mut db = open_durable(&journal, true)?;
        db.execute_batch("CREATE TABLE t(x)")?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO t VALUES (1)", [])?;
        let before = locks_held(&journal);
        assert!(before > 0, "SQLite holds a lock on the open journal");
        journal_file_id(&tx, &directory)?;
        assert_eq!(locks_held(&journal), before);
        tx.commit()?;
        drop(db);
        std::fs::remove_dir_all(&directory)?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_journal_path_replaced_while_open_is_refused() -> Result<()> {
        let directory = journal_fixture("moved");
        let journal = directory.join("uia.sqlite3");
        let db = open_durable(&journal, true)?;
        db.execute_batch("CREATE TABLE t(x)")?;
        let original = journal_file_id(&db, &directory)?;
        std::fs::rename(&journal, directory.join("elsewhere.sqlite3"))?;
        std::fs::copy(directory.join("elsewhere.sqlite3"), &journal)?;
        let err = journal_file_id(&db, &directory).unwrap_err().to_string();
        assert!(err.contains("no longer names"), "{err} ({original})");
        drop(db);
        std::fs::remove_dir_all(&directory)?;
        Ok(())
    }

    #[test]
    fn fingerprint_read_failure_commits_discontinuity_with_uncertainty() -> Result<()> {
        for has_history in [false, true] {
            let mut db = Connection::open_in_memory()?;
            db.execute_batch(
                "CREATE TABLE uia_save (
                    employee TEXT PRIMARY KEY, amount TEXT, store_id TEXT, receipt TEXT,
                    certainty TEXT, reason TEXT, last_verified_row INTEGER, duplicate_seen INTEGER
                 );
                 INSERT INTO uia_save VALUES ('E1','1','store','receipt','intent',NULL,NULL,0);",
            )?;
            let tx = db.transaction()?;
            if has_history {
                PartialHistory {
                    bytes: 10,
                    digest: vec![1],
                    discontinuity: false,
                }
                .write(&tx, "store")?;
            }
            let mut target = Target {
                id: "store".into(),
                rows: HashMap::from([(
                    "E1".into(),
                    vec![(
                        1,
                        Record {
                            employee_id: "E1".into(),
                            amount: "1".into(),
                            receipt: Some("receipt".into()),
                        },
                    )],
                )]),
                count: 1,
                partial: (!has_history).then_some(PartialEvidence {
                    readable_rows: 1,
                    damaged_from: 40,
                    reason: "unterminated_row",
                }),
                records: File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))?,
            };
            let mut reads = 0;
            let report = reconcile_target(&tx, Some(&mut target), true, |_, length| {
                reads += 1;
                assert_eq!(length, if has_history { 10 } else { u64::MAX });
                Err(io::Error::other("injected fingerprint read failure"))
            })?;
            assert_eq!(reads, 1);
            assert_eq!(report.verified, 0);
            let reason = if has_history {
                "partial_history_changed"
            } else {
                "partial_target"
            };
            assert_eq!(report.attention[0].reason, reason);
            tx.commit()?;

            let history = PartialHistory::read(&db, "store")?.unwrap();
            assert!(history.discontinuity);
            assert_eq!(history.bytes, if has_history { 10 } else { 0 });
            assert_eq!(history.digest, if has_history { vec![1] } else { vec![] });
            let saved: (String, String, String) = db.query_row(
                "SELECT certainty, reason, store_id FROM uia_save",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            assert_eq!(
                saved,
                ("uncertain".into(), reason.into(), "partial:store".into())
            );
        }
        Ok(())
    }
}
