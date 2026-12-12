//! Opt-in admission for the coordinator-owned, single-store employee fixture.
//! A display filename is provenance only and never enters this boundary.
use super::{
    bounded, employee_save::durable_queue_tx, insert_validated, restore, validate_input, Admission,
    AdmissionError, Binding, ClaimError, Coordinator, Employee,
};
use lensweft_journal::file_identity;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) fn enabled(db: &Connection) -> rusqlite::Result<bool> {
    Ok(db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 4)
}

/// Explicit offline transition. Never infer a manifest from existing items.
/// Existing stores with history stay on their original format.
pub fn enable_batch_admission(db: &mut Connection) -> Result<(), ClaimError> {
    let tx = durable_queue_tx(db)?;
    Coordinator::require_dispatch_enabled(&tx)?;
    if enabled(&tx)? {
        return Ok(());
    }
    if !restore::matches_queue_schema(&tx, false)?
        || tx.prepare(
            "SELECT 1 FROM employee_work_item_v1 UNION ALL SELECT 1 FROM employee_operation_v2
            UNION ALL SELECT 1 FROM employee_work_attempt_v1 UNION ALL SELECT 1 FROM employee_save_v1
            UNION ALL SELECT 1 FROM employee_resolution_v2"
        )?.exists([])?
    {
        return Err(ClaimError::IncompleteHistory);
    }
    tx.execute_batch(include_str!("batch.sql"))?;
    // Invalidate any pre-transition coordinator before the first admission.
    tx.execute("DELETE FROM employee_queue_coordinator_v1", [])?;
    tx.commit()?;
    Ok(())
}

/// One complete ordered snapshot. The trusted upstream supplies queue_id as the
/// stable submission ID, validates the business scope and pins bytes and rows.
pub struct Batch<'a> {
    pub binding: &'a Binding<'a>,
    pub target_file_id: &'a str,
    pub process_id: &'a str,
    pub intent_id: &'a str,
    pub period_id: &'a str,
    pub source_sha256: [u8; 32],
    pub rows: &'a [Employee<'a>],
}

#[derive(Debug, PartialEq)]
#[must_use]
pub enum BatchOutcome {
    Admitted(Vec<Admission>),
    Redelivery(Vec<Admission>),
    ConflictingSubmission,
    ReviewDuplicate,
    HoldIncomplete,
    HoldUnresolved,
}

fn field(hash: &mut Sha256, value: &str) {
    hash.update((value.len() as u64).to_be_bytes());
    hash.update(value.as_bytes());
}

impl Batch<'_> {
    fn digest(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"lensweft:employee-batch:v1:exact_utf8");
        hash.update(self.source_sha256);
        let b = self.binding;
        for value in [
            b.queue_id,
            self.target_file_id,
            self.process_id,
            self.intent_id,
            self.period_id,
            b.workflow_id,
            b.revision_hash,
            b.profile_hash,
        ] {
            field(&mut hash, value);
        }
        for row in self.rows {
            for value in [row.id, row.name, row.start_month, row.amount] {
                field(&mut hash, value);
            }
        }
        hash.finalize().into()
    }
}

// Compare the whole synthetic target with the verified ledger. Read the external
// snapshot before acquiring the queue writer. Intervening Saves either leave an
// unresolved intent or a changed ledger. Neither permits speculative admission.
fn evidence(db: &Connection, sql: &str, args: impl rusqlite::Params) -> rusqlite::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query(args)?;
    while let Some(row) = rows.next()? {
        hash.update(row.get::<_, i64>(0)?.to_be_bytes());
        for index in 1..5 {
            field(&mut hash, &row.get::<_, String>(index)?);
        }
    }
    Ok(hash.finalize().into())
}

fn observe(target: &Path, id: &str) -> Option<[u8; 32]> {
    if file_identity(target).ok()? != id {
        return None;
    }
    let db = Connection::open_with_flags(target, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let tx = db.unchecked_transaction().ok()?;
    let digest = if tx.prepare("SELECT 1 FROM records").ok()?.exists([]).ok()? {
        evidence(
            &tx,
            "SELECT id,business_key,payload,receipt,operation_id FROM records ORDER BY id",
            [],
        )
        .ok()?
    } else {
        Sha256::digest([]).into()
    };
    (file_identity(target).ok()? == id).then_some(digest)
}

fn unresolved(
    tx: &Transaction<'_>,
    target: &str,
    except_queue: Option<&str>,
) -> rusqlite::Result<bool> {
    // A fenced first attempt can have a verified successor under ADR C.
    tx.prepare(
        "SELECT 1 FROM employee_save_v1 s JOIN employee_work_item_v1 i ON i.id=s.item_id
         WHERE s.target_file_id=?1 AND (?2 IS NULL OR i.queue_id<>?2)
           AND s.verified_at IS NULL AND NOT EXISTS (
             SELECT 1 FROM employee_save_v1 v WHERE v.item_id=s.item_id AND v.verified_at IS NOT NULL)"
    )?.exists(params![target,except_queue])
}

fn incomplete(tx: &Transaction<'_>) -> rusqlite::Result<bool> {
    tx.prepare(
        "SELECT 1 FROM employee_work_item_v1 i
         LEFT JOIN employee_operation_v2 o ON o.item_id=i.id
         LEFT JOIN employee_batch_v1 b USING(queue_id)
         WHERE b.queue_id IS NULL OR o.operation_id IS NOT json_array(i.queue_id,i.employee_id)
         UNION ALL SELECT 1 FROM employee_batch_v1 b
         WHERE item_count<>(SELECT count(*) FROM employee_work_item_v1 i WHERE i.queue_id=b.queue_id)
         UNION ALL SELECT 1 FROM employee_work_attempt_v1 a
         LEFT JOIN employee_save_v1 s USING(item_id,generation)
         WHERE (a.state='succeeded')<>(s.verified_at IS NOT NULL)
            OR (a.state='needs_reconciliation' AND s.item_id IS NULL)"
    )?.exists([])
}

pub(super) fn check_target(
    tx: &Transaction<'_>,
    queue: &str,
    target: &str,
) -> Result<(), ClaimError> {
    if enabled(tx)?
        && (!tx
            .prepare("SELECT 1 FROM employee_batch_v1 WHERE queue_id=?1 AND target_file_id=?2")?
            .exists([queue, target])?
            || incomplete(tx)?
            || unresolved(tx, target, Some(queue))?)
    {
        return Err(ClaimError::IncompleteHistory);
    }
    Ok(())
}

impl Coordinator {
    /// Recheck durable evidence and reserve and insert in one IMMEDIATE transaction.
    /// No outcome authorizes dispatch, a successor attempt or a review override.
    pub fn admit_batch(
        &self,
        db: &mut Connection,
        target: &Path,
        batch: &Batch<'_>,
    ) -> Result<BatchOutcome, AdmissionError> {
        self.admit_batch_inner(db, target, batch, || {})
    }

    fn admit_batch_inner(
        &self,
        db: &mut Connection,
        target: &Path,
        batch: &Batch<'_>,
        before_commit: impl FnOnce(),
    ) -> Result<BatchOutcome, AdmissionError> {
        use BatchOutcome::*;
        let b = batch.binding;
        validate_input(b, batch.rows)?;
        let id = batch.target_file_id;
        if batch.rows.is_empty()
            || [
                b.queue_id,
                id,
                batch.process_id,
                batch.intent_id,
                batch.period_id,
            ]
            .iter()
            .any(|v| !bounded(v, 256) || v.trim().is_empty())
        {
            return Ok(HoldIncomplete);
        }
        let mut keys = std::collections::BTreeSet::new();
        for (index, row) in batch.rows.iter().enumerate() {
            if !keys.insert(row.id) {
                return Err(AdmissionError::InvalidRow(index + 1));
            }
        }
        let digest = batch.digest();
        let observed = observe(target, id);
        let tx = durable_queue_tx(db).map_err(AdmissionError::Coordinator)?;
        self.require_current(&tx)
            .map_err(AdmissionError::Coordinator)?;
        Self::require_dispatch_enabled(&tx).map_err(AdmissionError::Coordinator)?;
        if !enabled(&tx)? {
            return Ok(HoldIncomplete);
        }
        let previous = tx
            .query_row(
                "SELECT request_sha256 FROM employee_batch_v1 WHERE queue_id=?1",
                [b.queue_id],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?;
        if previous.as_ref().is_some_and(|p| *p != digest) {
            return Ok(ConflictingSubmission);
        }
        if unresolved(&tx, id, None)? {
            return Ok(HoldUnresolved);
        }
        if incomplete(&tx)? {
            return Ok(HoldIncomplete);
        }
        let expected = evidence(&tx,"SELECT s.target_record_id,i.employee_id,json_array(i.name,i.start_month,i.amount),s.receipt,o.operation_id
              FROM employee_save_v1 s JOIN employee_work_item_v1 i ON i.id=s.item_id
              JOIN employee_operation_v2 o USING(item_id) WHERE s.target_file_id=?1 AND s.verified_at IS NOT NULL
              ORDER BY s.target_record_id", [id])?;
        if observed != Some(expected) {
            return Ok(HoldIncomplete);
        }
        if previous.is_some() {
            let mut stmt =
                tx.prepare("SELECT id FROM employee_work_item_v1 WHERE queue_id=?1 ORDER BY id")?;
            let items = stmt
                .query_map([b.queue_id], |r| {
                    Ok(Admission {
                        item_id: r.get(0)?,
                        inserted: false,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            return Ok(Redelivery(items));
        }
        if tx.execute("INSERT INTO employee_batch_v1
            (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
            ON CONFLICT(target_file_id,process_id,intent_id,period_id) DO NOTHING",
            params![b.queue_id,id,batch.process_id,batch.intent_id,batch.period_id,batch.source_sha256,digest,batch.rows.len() as i64])? == 0 {
            return Ok(ReviewDuplicate);
        }
        let items = insert_validated(&tx, b, batch.rows)?;
        before_commit();
        tx.commit()?;
        Ok(Admitted(items))
    }
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
