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
            match row.get_ref(index)?.as_str() {
                Ok(text) => field(&mut hash, text),
                // Let Row::get attach the original column and conversion error.
                Err(_) => field(&mut hash, &row.get::<_, String>(index)?),
            }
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

// A claim occupies the target from insertion, including a predecessor epoch.
// Only the same item can consume its fenced successor slot. Abandonment
// retires an unprepared claim, but never clears an unresolved permit.
fn blocked(tx: &Transaction<'_>, target: &str, claimant: Option<i64>) -> rusqlite::Result<bool> {
    tx.prepare(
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

pub(super) fn incomplete(tx: &Transaction<'_>) -> rusqlite::Result<bool> {
    tx.prepare(
        "SELECT 1 FROM employee_work_item_v1 i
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
                  AND prior.generation=1 AND prior.decision='retry_unspent'))"
    )?.exists([])
}

// Both claim and prepare run this under the same writer lock as their insert.
pub(super) fn target_available(
    tx: &Transaction<'_>,
    queue: &str,
    item_id: i64,
    expected: Option<&str>,
) -> Result<bool, ClaimError> {
    if !enabled(tx)? {
        return Ok(true);
    }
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

// Return IDs only for the original complete, ordered request. No target
// observation can turn redelivery into effect verification or a new grant.
fn redelivery(tx: &Transaction<'_>, batch: &Batch<'_>) -> rusqlite::Result<BatchOutcome> {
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

impl Coordinator {
    /// Recheck durable evidence and reserve and insert in one IMMEDIATE transaction.
    /// No outcome authorizes dispatch, a successor attempt or a review override.
    pub fn admit_batch(
        &self,
        db: &mut Connection,
        target: &Path,
        batch: &Batch<'_>,
    ) -> Result<BatchOutcome, AdmissionError> {
        self.admit_batch_inner(
            db,
            target,
            batch,
            #[cfg(test)]
            observe,
            || {},
        )
    }

    fn admit_batch_inner(
        &self,
        db: &mut Connection,
        target: &Path,
        batch: &Batch<'_>,
        #[cfg(test)] observe: impl FnOnce(&Path, &str) -> Option<[u8; 32]> + Send,
        before_commit: impl FnOnce(),
    ) -> Result<BatchOutcome, AdmissionError> {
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
        let digest = batch.digest();
        // This unlocked hint only avoids an unnecessary external scan. Repeat
        // the lookup under BEGIN IMMEDIATE before deciding anything.
        let known = enabled(db)?
            && db
                .prepare("SELECT 1 FROM employee_batch_v1 WHERE queue_id=?1")?
                .exists([b.queue_id])?;
        let same_target = file_identity(target).as_deref().ok() == Some(id);
        let observed = if known || !same_target {
            None
        } else {
            observe(target, id)
        };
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
        if incomplete(&tx)? {
            return Ok(HoldIncomplete);
        }
        if previous.is_some() {
            let matches = tx.prepare(
                "SELECT 1 FROM employee_batch_v1 WHERE queue_id=?1 AND target_file_id=?2
                 AND process_id=?3 AND intent_id=?4 AND period_id=?5 AND source_sha256=?6 AND item_count=?7"
            )?.exists(params![
                b.queue_id, id, batch.process_id, batch.intent_id, batch.period_id,
                batch.source_sha256, batch.rows.len() as i64
            ])?;
            if !same_target || !matches {
                return Ok(HoldIncomplete);
            }
            return Ok(redelivery(&tx, batch)?);
        }
        if blocked(&tx, id, None)? {
            return Ok(HoldUnresolved);
        }
        let expected = evidence(&tx,"SELECT s.target_record_id,i.employee_id,json_array(i.name,i.start_month,i.amount),s.receipt,o.operation_id
              FROM employee_save_v1 s JOIN employee_work_item_v1 i ON i.id=s.item_id
              JOIN employee_operation_v2 o USING(item_id) WHERE s.target_file_id=?1 AND s.verified_at IS NOT NULL
              ORDER BY s.target_record_id", [id])?;
        if observed != Some(expected) {
            return Ok(HoldIncomplete);
        }
        // Hold the same IMMEDIATE transaction across this check and insertion.
        if tx
            .prepare(
                "SELECT 1 FROM employee_batch_v1
            WHERE target_file_id=?1 AND process_id=?2 AND intent_id=?3 AND period_id=?4",
            )?
            .exists([id, batch.process_id, batch.intent_id, batch.period_id])?
        {
            return Ok(ReviewDuplicate);
        }
        tx.execute("INSERT INTO employee_batch_v1
            (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![b.queue_id,id,batch.process_id,batch.intent_id,batch.period_id,batch.source_sha256,digest,batch.rows.len() as i64])?;
        let items = insert_validated(&tx, b, batch.rows)?;
        before_commit();
        tx.commit()?;
        Ok(Admitted(items))
    }
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
