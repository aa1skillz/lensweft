//! Transactional admission for the first employee-entry processor.
//! The coordinator provides an open database and immutable publication pins.
//! Admission only records pending work; it never dispatches an effect.

use rusqlite::{params, Connection, TransactionBehavior};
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
    BatchTooLarge,
    InvalidRow(usize),
    ConflictingIntent(usize),
    Storage(rusqlite::Error),
}

impl fmt::Display for AdmissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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

pub fn initialize(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS employee_work_item_v1 (
        id INTEGER PRIMARY KEY,
        queue_id TEXT NOT NULL, employee_id TEXT NOT NULL,
        name TEXT NOT NULL, start_month TEXT NOT NULL, amount TEXT NOT NULL,
        workflow_id TEXT NOT NULL, revision_hash TEXT NOT NULL, profile_hash TEXT NOT NULL,
        state TEXT NOT NULL DEFAULT 'pending' CHECK (state = 'pending'),
        UNIQUE(queue_id, employee_id)
    ) STRICT",
    )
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

/// A single transaction admits at most 1,000 already-decoded records.
/// Output preserves input order. Errors use one-based rows and omit business data.
pub fn admit(
    db: &mut Connection,
    binding: &Binding<'_>,
    rows: &[Employee<'_>],
) -> Result<Vec<Admission>, AdmissionError> {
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
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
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
    tx.commit()?;
    Ok(result)
}
