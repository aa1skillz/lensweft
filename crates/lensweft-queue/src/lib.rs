//! Transactional admission and coordinator-owned claims for employee-entry work.
//! The portable coordinator can dispatch and verify one synthetic employee Save per item.

mod batch;
mod claims;
mod employee_save;
pub mod format5;
mod reader;
mod restore;

pub use batch::{enable_batch_admission, Batch, BatchOutcome};
pub use employee_save::{ResolutionNote, SaveOutcome, SavePermit};
pub use lensweft_journal::initialize_target as initialize_employee_target;

pub use claims::{
    AttemptObservation, Claim, ClaimError, Coordinator, EmployeeWorkItem, Lease, LeaseClock,
    OutstandingClaim, QueueObservation,
};
pub use reader::QueueReader;
pub use restore::{publish_queue_restore, stage_queue_restore, RestoreError};

use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use std::fmt;

pub struct Binding<'a> {
    pub queue_id: &'a str,
    pub workflow_id: &'a str,
    pub revision_hash: &'a str,
    pub profile_hash: &'a str,
}

pub struct Employee<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub start_month: &'a str,
    pub amount: &'a str,
}

#[derive(Debug, PartialEq)]
pub struct Admission {
    pub item_id: i64,
    pub inserted: bool,
}

#[derive(Debug)]
pub enum AdmissionError {
    InvalidBinding,
    Coordinator(ClaimError),
    BatchTooLarge,
    InvalidRow(usize),
    ConflictingIntent(usize),
    Storage(rusqlite::Error),
}

impl fmt::Display for AdmissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Coordinator(err) => err.fmt(f),
            Self::InvalidBinding => f.write_str("invalid queue or publication binding"),
            Self::BatchTooLarge => f.write_str("admission batch exceeds its limit"),
            Self::InvalidRow(n) => write!(f, "invalid employee fields in row {n}"),
            Self::ConflictingIntent(n) => {
                write!(f, "business key conflicts with existing intent in row {n}")
            }
            Self::Storage(e) => write!(f, "queue storage error: {e}"),
        }
    }
}

impl std::error::Error for AdmissionError {}
impl From<rusqlite::Error> for AdmissionError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error)
    }
}

/// Installs the queue schema without rewriting previously admitted items.
/// The coordinator must use a local database with durable journaling enabled.
pub fn initialize(db: &Connection) -> rusqlite::Result<()> {
    configure_writer(db)?;
    // Keep the admission API's shared connection reference for initialization.
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    if !supported_version(&tx)? {
        return Err(rusqlite::Error::InvalidQuery);
    }
    if batch::enabled(&tx)? {
        return tx.commit();
    }
    // The original attempt CHECK allowed only processing and reconciliation.
    // Rebuild it once, inside the same transaction that installs the effect table.
    let upgrade: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='employee_work_attempt_v1')
         AND NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='employee_save_v1')",
        [], |row| row.get(0),
    )?;
    if upgrade {
        tx.execute_batch(
            "ALTER TABLE employee_work_attempt_v1 RENAME TO employee_work_attempt_legacy",
        )?;
    }
    let single_save: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('employee_save_v1')
                       WHERE name='generation' AND pk=0)",
        [],
        |r| r.get(0),
    )?;
    if single_save {
        tx.execute_batch(
            "DROP TRIGGER IF EXISTS employee_require_operation_writer_v2;
                          DROP TRIGGER IF EXISTS employee_protocol_prepare_v2;
                          DROP TRIGGER IF EXISTS employee_protocol_checkpoint_v2;
                          ALTER TABLE employee_save_v1 RENAME TO employee_single_save;",
        )?;
    }
    tx.execute_batch(include_str!("schema.sql"))?;
    if single_save {
        tx.execute_batch("INSERT INTO employee_save_v1
            (item_id,generation,request_digest,target_file_id,receipt,intended_at,permit_spent_at,target_record_id,verified_at)
            SELECT item_id,generation,request_digest,target_file_id,receipt,intended_at,permit_spent_at,target_record_id,verified_at
            FROM employee_single_save; DROP TABLE employee_single_save;")?;
    }
    if upgrade {
        tx.execute_batch(
            "INSERT INTO employee_work_attempt_v1
             SELECT item_id, generation, epoch, worker_incarnation, claimed_at_ms, expires_at_ms, state
             FROM employee_work_attempt_legacy;
             DROP TABLE employee_work_attempt_legacy;",
        )?;
    }
    tx.commit()
}

fn supported_version(db: &Connection) -> rusqlite::Result<bool> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let app: i64 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
    Ok(app == 0
        && match version {
            0 => !db
                .prepare("SELECT 1 FROM sqlite_schema WHERE name='employee_batch_v1'")?
                .exists([])?,
            4 => restore::matches_queue_schema(db, true)?,
            _ => false,
        })
}

fn configure_writer(db: &Connection) -> rusqlite::Result<()> {
    // Historical clients cannot resolve this connection-local function in persisted triggers.
    db.create_scalar_function(
        "employee_writer_protocol",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_INNOCUOUS,
        |_| Ok(6_i64),
    )?;
    // SQLite REPLACE must fire the retained-history DELETE guards too.
    db.pragma_update(None, "recursive_triggers", true)?;
    db.pragma_update(None, "synchronous", "FULL")?;
    db.pragma_update(None, "foreign_keys", true)
}

fn write_transaction(db: &mut Connection) -> rusqlite::Result<Transaction<'_>> {
    configure_writer(db)?;
    db.transaction_with_behavior(TransactionBehavior::Immediate)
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

/// A single transaction admits at most 1,000 already-decoded records.
/// Output preserves input order. Errors use one-based rows and omit business data.
pub fn admit(
    db: &mut Connection,
    binding: &Binding<'_>,
    rows: &[Employee<'_>],
) -> Result<Vec<Admission>, AdmissionError> {
    validate_input(binding, rows)?;
    let tx = write_transaction(db)?;
    if !supported_version(&tx)? || batch::enabled(&tx)? {
        return Err(AdmissionError::InvalidBinding);
    }
    let result = insert_validated(&tx, binding, rows)?;
    tx.commit()?;
    Ok(result)
}

fn insert_validated(
    tx: &Transaction<'_>,
    binding: &Binding<'_>,
    rows: &[Employee<'_>],
) -> Result<Vec<Admission>, AdmissionError> {
    let mut result = Vec::with_capacity(rows.len());
    {
        let mut insert = tx.prepare("INSERT INTO employee_work_item_v1
            (queue_id, employee_id, name, start_month, amount, workflow_id, revision_hash, profile_hash)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(queue_id, employee_id) DO NOTHING")?;
        let mut existing = tx.prepare("SELECT id,
            name=?3 AND start_month=?4 AND amount=?5 AND workflow_id=?6 AND revision_hash=?7 AND profile_hash=?8
            FROM employee_work_item_v1 WHERE queue_id=?1 AND employee_id=?2")?;
        for (i, r) in rows.iter().enumerate() {
            let fields = params![
                binding.queue_id,
                r.id,
                r.name,
                r.start_month,
                r.amount,
                binding.workflow_id,
                binding.revision_hash,
                binding.profile_hash
            ];
            let inserted = insert.execute(fields)? == 1;
            let (item_id, matches): (i64, bool) =
                existing.query_row(fields, |row| Ok((row.get(0)?, row.get(1)?)))?;
            if !matches {
                return Err(AdmissionError::ConflictingIntent(i + 1));
            }
            result.push(Admission { item_id, inserted });
        }
    }
    Ok(result)
}
