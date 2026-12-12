//! A synchronous, duplicate-friendly SQLite fixture. Only the coordinator owns
//! the queue writer and target directory. No worker-supplied result is trusted.
use crate::{
    bounded, claims::require_attempt, write_transaction, ClaimError, Coordinator, EmployeeWorkItem,
    Lease,
};
use lensweft_journal::{append_record, file_identity, open_durable, verify_target};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::path::Path;

/// One in-memory authorization. Private fields, no Clone and no way to reissue
/// within its generation. Dropping or losing it requires reconciliation.
#[must_use = "dispatch once or reconcile the outstanding intent"]
pub struct SavePermit {
    lease: Lease,
    target_id: String,
    receipt: String,
    operation: Option<String>,
    key: String,
    payload: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Verified { target_record_id: i64 },
    Attention,
}

impl EmployeeWorkItem {
    fn request_digest(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"lensweft:employee-save:v1");
        for field in [
            &self.queue_id,
            &self.employee_id,
            &self.name,
            &self.start_month,
            &self.amount,
            &self.workflow_id,
            &self.revision_hash,
            &self.profile_hash,
        ] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        hash.finalize().into()
    }

    fn target_payload(&self) -> String {
        // Ordered strings preserve leading zeroes, whitespace, and UTF-8 exactly.
        serde_json::to_string(&[&self.name, &self.start_month, &self.amount])
            .expect("string arrays always serialize to JSON")
    }
}

pub(super) fn durable_queue_tx(db: &mut Connection) -> Result<Transaction<'_>, ClaimError> {
    let tx = write_transaction(db)?;
    if !crate::supported_version(&tx)? {
        return Err(ClaimError::DurableStoreRequired);
    }
    let mode: String = tx.query_row("PRAGMA main.journal_mode", [], |row| row.get(0))?;
    if !matches!(mode.as_str(), "delete" | "truncate" | "persist" | "wal") {
        return Err(ClaimError::DurableStoreRequired);
    }
    Ok(tx)
}

impl Coordinator {
    /// Normal entry point for a live claim. A target write error can occur after
    /// commit, so it goes through the same independent observation as a delivered Save.
    pub fn save_employee(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
    ) -> Result<SaveOutcome, ClaimError> {
        let permit = self.prepare_employee_save(db, lease, target)?;
        match permit.dispatch(self, db, target) {
            Ok(()) | Err(ClaimError::TargetUnavailable) => {
                self.verify_employee_save(db, lease, target)
            }
            Err(error) => Err(error),
        }
    }

    /// Bind one logical Save to the exact admission row and an existing local
    /// fixture initialized by initialize_employee_target. No worker data enters the request.
    pub fn prepare_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
    ) -> Result<SavePermit, ClaimError> {
        let target_id = file_identity(target).map_err(|_| ClaimError::TargetUnavailable)?;
        let queue_path: String = db.query_row(
            "SELECT file FROM pragma_database_list WHERE name='main'",
            [],
            |row| row.get(0),
        )?;
        let queue_file_id =
            file_identity(Path::new(&queue_path)).map_err(|_| ClaimError::DurableStoreRequired)?;
        if queue_file_id == target_id {
            return Err(ClaimError::DurableStoreRequired);
        }
        let tx = durable_queue_tx(db)?;
        self.require_active(&tx, lease)?;
        let item = tx.query_row(
            "SELECT queue_id, employee_id, name, start_month, amount, workflow_id,
                    revision_hash, profile_hash FROM employee_work_item_v1 WHERE id=?1",
            [lease.item_id],
            EmployeeWorkItem::read,
        )?;
        if !crate::batch::target_available(&tx, &item.queue_id, lease.item_id, Some(&target_id))? {
            return Err(ClaimError::IncompleteHistory);
        }
        let operation: Option<String> = tx
            .query_row(
                "SELECT operation_id FROM employee_operation_v2 WHERE item_id=?1",
                [lease.item_id],
                |row| row.get(0),
            )
            .optional()?;
        if lease.generation == 2 {
            let bound: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM employee_save_v1 s
                 JOIN employee_resolution_v2 r USING(item_id,generation)
                 WHERE s.item_id=?1 AND s.generation=1 AND r.decision='retry_unspent'
                   AND r.operation_id=?2 AND s.target_file_id=?3 AND s.request_digest=?4
                   AND s.permit_spent_at IS NULL)",
                params![lease.item_id, operation, target_id, item.request_digest()],
                |r| r.get(0),
            )?;
            // target_available checked the guarded catalog, operation mapping
            // and complete history. The no-permit branch binds the same item
            // and target without manufacturing a generation-1 receipt.
            let never_issued = !bound
                && crate::batch::enabled(&tx)?
                && tx
                    .prepare(
                        "SELECT 1 FROM employee_work_attempt_v1 a
                 JOIN employee_resolution_v2 r USING(item_id,generation)
                 JOIN employee_work_item_v1 i ON i.id=a.item_id
                 JOIN employee_batch_v1 b USING(queue_id)
                 WHERE a.item_id=?1 AND a.generation=1 AND a.prepared=0
                   AND a.state='needs_reconciliation' AND r.decision='retry_unspent'
                   AND r.operation_id=?2 AND b.target_file_id=?3
                   AND NOT EXISTS (SELECT 1 FROM employee_save_v1 s
                                   WHERE s.item_id=a.item_id AND s.generation=1)",
                    )?
                    .exists(params![lease.item_id, operation, target_id])?;
            if !bound && !never_issued {
                return Err(ClaimError::RetryUnavailable);
            }
        }
        let receipt = tx
            .query_row(
                "INSERT INTO employee_save_v1 (item_id, generation, target_file_id, request_digest, receipt)
             VALUES (?1,?2,?3,?4,?5 || lower(hex(randomblob(16)))) ON CONFLICT(item_id,generation) DO NOTHING RETURNING receipt",
                params![
                    lease.item_id,
                    lease.generation,
                    target_id,
                    item.request_digest(),
                    if operation.is_some() { "op2:" } else { "" }
                ],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(ClaimError::SaveAlreadyPrepared)?;
        tx.commit()?;
        Ok(SavePermit {
            lease: lease.clone(),
            target_id,
            receipt,
            operation,
            payload: item.target_payload(),
            key: item.employee_id,
        })
    }

    /// Check the authoritative target, then atomically record the checkpoint and
    /// terminal attempt. Both before observation and at commit the lease must be live.
    pub fn verify_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
    ) -> Result<SaveOutcome, ClaimError> {
        self.verify_save(db, lease, target, Verification::Live)
    }

    /// Only the current coordinator may reconcile the exact quarantined attempt.
    /// A receipt proves this single synchronous Save has committed. An empty
    /// read cannot rule out a delayed Save and never enables another dispatch.
    pub fn reconcile_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
    ) -> Result<SaveOutcome, ClaimError> {
        self.verify_save(db, lease, target, Verification::Quarantined)
    }

    /// Explicitly resolve a quarantined first attempt and schedule one successor.
    /// Format 4 also accepts positive evidence that no permit was issued.
    /// Only this portable dispatcher issues op2 grants. Every emitter redeems
    /// its grant under the queue writer lock before it can acquire the target writer.
    pub fn retry_unspent_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
    ) -> Result<(), ClaimError> {
        self.retry_before_commit(db, lease, || {})
    }

    pub(super) fn retry_before_commit(
        &self,
        db: &mut Connection,
        lease: &Lease,
        before_commit: impl FnOnce(),
    ) -> Result<(), ClaimError> {
        let tx = durable_queue_tx(db)?;
        Verification::Quarantined.check(self, &tx, lease)?;
        Self::require_dispatch_enabled(&tx)?;
        let guarded = crate::batch::enabled(&tx)?;
        if guarded && crate::batch::incomplete(&tx)? {
            return Err(ClaimError::IncompleteHistory);
        }
        let mut inserted = tx.execute(
            "INSERT INTO employee_resolution_v2
             (item_id,generation,operation_id,actor,prior_state,decision,evidence,reason)
             SELECT s.item_id,s.generation,o.operation_id,'coordinator','needs_reconciliation',
                    'retry_unspent',s.receipt,'portable grant fenced before redemption'
             FROM employee_save_v1 s JOIN employee_operation_v2 o USING(item_id)
             WHERE s.item_id=?1 AND s.generation=?2 AND s.generation=1 AND s.receipt GLOB 'op2:*'
               AND s.permit_spent_at IS NULL AND s.verified_at IS NULL",
            params![lease.item_id, lease.generation],
        )?;
        if inserted == 0 && guarded {
            // Quarantined.check excludes any existing resolution, including
            // final abandonment. The prepared marker and Save commit together.
            inserted = tx.execute(
                "INSERT INTO employee_resolution_v2
                 (item_id,generation,operation_id,actor,prior_state,decision,evidence,reason)
                 SELECT a.item_id,a.generation,o.operation_id,'coordinator',a.state,
                        'retry_unspent','no permit issued (prepared=0)','first attempt stopped before prepare'
                 FROM employee_work_attempt_v1 a JOIN employee_operation_v2 o USING(item_id)
                 WHERE a.item_id=?1 AND a.generation=?2 AND a.generation=1
                   AND a.state='needs_reconciliation' AND a.prepared=0
                   AND NOT EXISTS (SELECT 1 FROM employee_save_v1 s
                                   WHERE s.item_id=a.item_id AND s.generation=1)",
                params![lease.item_id, lease.generation],
            )?;
        }
        if inserted != 1 {
            return Err(ClaimError::RetryUnavailable);
        }
        before_commit();
        tx.commit()?;
        Ok(())
    }

    /// Complete only on independent verification and commit the operator note with the checkpoint.
    pub fn operator_verify_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
        note: ResolutionNote<'_>,
    ) -> Result<SaveOutcome, ClaimError> {
        note.validate()?;
        self.verify_save(db, lease, target, Verification::Operator(note))
    }

    /// Release the queue explicitly while preserving the unresolved outcome.
    pub fn abandon_employee_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        note: ResolutionNote<'_>,
    ) -> Result<(), ClaimError> {
        note.validate()?;
        let tx = durable_queue_tx(db)?;
        Verification::Quarantined.check(self, &tx, lease)?;
        note.record(&tx, lease, "abandoned_unresolved")?;
        tx.commit()?;
        Ok(())
    }

    fn verify_save(
        &self,
        db: &mut Connection,
        lease: &Lease,
        target: &Path,
        mode: Verification<'_>,
    ) -> Result<SaveOutcome, ClaimError> {
        let tx = durable_queue_tx(db)?;
        mode.check(self, &tx, lease)?;
        let intent = tx
            .query_row(
                "SELECT queue_id, employee_id, name, start_month, amount, workflow_id,
                    revision_hash, profile_hash, receipt, target_file_id, request_digest, o.operation_id
             FROM employee_work_item_v1 i JOIN employee_save_v1 s ON i.id=s.item_id
             LEFT JOIN employee_operation_v2 o ON o.item_id=i.id
             WHERE i.id=?1 AND s.generation=?2 AND s.permit_spent_at IS NOT NULL AND s.target_record_id IS NULL",
                params![lease.item_id, lease.generation],
                |row| {
                    Ok((
                        EmployeeWorkItem::read(row)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, Vec<u8>>(10)?,
                        row.get::<_, Option<String>>(11)?,
                    ))
                },
            )
            .optional()?;
        tx.commit()?;

        // Only a unique match on the originally bound store constitutes proof.
        // Missing/locked/unreadable/replaced stores all leave a durable Attention item.
        let record_id = intent.and_then(|(item, receipt, target_id, digest, operation)| {
            if file_identity(target).ok()? != target_id || digest != item.request_digest() {
                return None;
            }
            if let Some(operation) = operation {
                let reader = Connection::open_with_flags(target, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
                if file_identity(target).ok()? != target_id { return None; }
                return reader.query_row(
                    "SELECT MIN(id) FROM records
                     WHERE operation_id=?1 OR receipt=?2 OR (operation_id IS NULL AND business_key=?3)
                     HAVING count(*)=1 AND MIN(operation_id)=?1 AND MIN(receipt)=?2
                         AND MIN(business_key)=?3 AND MIN(payload)=?4",
                    params![operation, receipt, item.employee_id, item.target_payload()], |r| r.get(0),
                ).optional().ok().flatten();
            }
            verify_target(target, &item.employee_id, &item.target_payload(), &receipt)
                .ok()
                .flatten()
        });

        let tx = durable_queue_tx(db)?;
        mode.check(self, &tx, lease)?;
        let (state, outcome) = if let Some(record_id) = record_id {
            tx.query_row(
                "UPDATE employee_save_v1 SET target_record_id=?3, verified_at=CURRENT_TIMESTAMP
                 WHERE item_id=?1 AND generation=?2 AND verified_at IS NULL RETURNING item_id",
                params![lease.item_id, lease.generation, record_id],
                |_| Ok(()),
            )?;
            if let Verification::Operator(note) = mode {
                note.record(&tx, lease, "verified")?;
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
            "UPDATE employee_work_attempt_v1 SET state=?3 WHERE item_id=?1 AND generation=?2
             RETURNING item_id",
            params![lease.item_id, lease.generation, state],
            |_| Ok(()),
        )?;
        tx.commit()?;
        Ok(outcome)
    }
}

pub struct ResolutionNote<'a> {
    pub actor: &'a str,
    pub evidence: &'a str,
    pub reason: &'a str,
}

impl ResolutionNote<'_> {
    fn validate(&self) -> Result<(), ClaimError> {
        if [
            (self.actor, 256),
            (self.evidence, 1024),
            (self.reason, 1024),
        ]
        .into_iter()
        .all(|(value, limit)| bounded(value, limit) && !value.trim().is_empty())
        {
            Ok(())
        } else {
            Err(ClaimError::InvalidIdentity)
        }
    }
    fn record(&self, tx: &Transaction<'_>, lease: &Lease, decision: &str) -> rusqlite::Result<()> {
        tx.query_row(
            "INSERT INTO employee_resolution_v2
             (item_id,generation,operation_id,actor,prior_state,decision,evidence,reason)
             SELECT i.id,?2,coalesce(o.operation_id,'legacy-item:' || i.id),?3,'needs_reconciliation',?4,?5,?6
             FROM employee_work_item_v1 i LEFT JOIN employee_operation_v2 o ON o.item_id=i.id
             WHERE i.id=?1 RETURNING item_id",
            params![lease.item_id, lease.generation, self.actor, decision, self.evidence, self.reason], |_| Ok(()))
    }
}

enum Verification<'a> {
    Live,
    Quarantined,
    Operator(ResolutionNote<'a>),
}

impl Verification<'_> {
    fn check(
        &self,
        coordinator: &Coordinator,
        tx: &Transaction<'_>,
        lease: &Lease,
    ) -> Result<(), ClaimError> {
        match self {
            Self::Live => coordinator.require_active(tx, lease).map(|_| ()),
            Self::Quarantined | Self::Operator(_) => {
                coordinator.require_current(tx)?;
                require_attempt(tx, lease, "needs_reconciliation")
            }
        }
    }
}

impl SavePermit {
    /// Consume the only grant even on failure. Acquire the target writer before
    /// the final fence check so waiting on another target writer cannot age the
    /// grant between validation and dispatch. No queue transaction spans the Save.
    pub fn dispatch(
        self,
        coordinator: &Coordinator,
        db: &mut Connection,
        target: &Path,
    ) -> Result<(), ClaimError> {
        self.dispatch_before_commit(coordinator, db, target, || {})
    }

    fn dispatch_before_commit(
        self,
        coordinator: &Coordinator,
        db: &mut Connection,
        target: &Path,
        before_commit: impl FnOnce(),
    ) -> Result<(), ClaimError> {
        if file_identity(target).map_err(|_| ClaimError::TargetUnavailable)? != self.target_id {
            return Err(ClaimError::TargetUnavailable);
        }
        // Redeem the receipt exactly once in its own durable journal. A crash
        // after this commit leaves an unknown effect and permanently rules out retry.
        let tx = durable_queue_tx(db)?;
        coordinator.require_active(&tx, &self.lease)?;
        let spent = tx.execute(
            "UPDATE employee_save_v1 SET permit_spent_at=CURRENT_TIMESTAMP
             WHERE item_id=?1 AND generation=?2 AND receipt=?3 AND target_file_id=?4
             AND permit_spent_at IS NULL AND verified_at IS NULL",
            params![
                self.lease.item_id,
                self.lease.generation,
                self.receipt,
                self.target_id
            ],
        )?;
        if spent != 1 {
            return Err(ClaimError::InvalidSavePermit);
        }
        tx.commit()?;

        let mut writer = open_durable(target, false).map_err(|_| ClaimError::TargetUnavailable)?;
        let save = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| ClaimError::TargetUnavailable)?;
        let tx = durable_queue_tx(db)?;
        coordinator.require_active(&tx, &self.lease)?;
        tx.commit()?;
        if file_identity(target).map_err(|_| ClaimError::TargetUnavailable)? != self.target_id {
            return Err(ClaimError::TargetUnavailable);
        }
        if let Some(operation) = self.operation {
            // Upgrade an existing fixture atomically with its first tagged effect.
            let tagged = save.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('records') WHERE name='operation_id')", [], |r| r.get::<_,bool>(0))?;
            if !tagged {
                save.execute_batch("ALTER TABLE records ADD COLUMN operation_id TEXT")
                    .map_err(|_| ClaimError::TargetUnavailable)?;
            }
            save.execute("INSERT INTO records(business_key,payload,receipt,operation_id) VALUES(?1,?2,?3,?4)",
                params![self.key,self.payload,self.receipt,operation]).map_err(|_| ClaimError::TargetUnavailable)?;
        } else {
            append_record(&save, &self.key, &self.payload, &self.receipt)
                .map_err(|_| ClaimError::TargetUnavailable)?;
        }
        before_commit();
        save.commit().map_err(|_| ClaimError::TargetUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{admit, initialize, initialize_employee_target, Binding, Employee};

    #[test]
    fn target_commit_after_epoch_fence_is_observed_once_without_replay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.db");
        let target = dir.path().join("target.db");
        let mut db = Connection::open(&path).unwrap();
        initialize(&db).unwrap();
        initialize_employee_target(&target).unwrap();
        let hash = "a".repeat(64);
        for queue_id in ["first", "independent"] {
            admit(
                &mut db,
                &Binding {
                    queue_id,
                    workflow_id: "form",
                    revision_hash: &hash,
                    profile_hash: &hash,
                },
                &[Employee {
                    id: "E1",
                    name: "Synthetic",
                    start_month: "01/2026",
                    amount: "1",
                }],
            )
            .unwrap();
        }
        let c = Coordinator::start_epoch(&mut db).unwrap();
        let lease = c
            .claim_next(&mut db, "first", "sender", 60_000)
            .unwrap()
            .unwrap()
            .lease;
        let grant = c.prepare_employee_save(&mut db, &lease, &target).unwrap();
        let mut recovery = Connection::open(&path).unwrap();
        let mut takeover = None;
        grant
            .dispatch_before_commit(&c, &mut db, &target, || {
                let next = Coordinator::start_epoch(&mut recovery).unwrap();
                next.quarantine_lost(&mut recovery, &lease).unwrap();
                assert!(matches!(
                    next.retry_unspent_employee_save(&mut recovery, &lease),
                    Err(ClaimError::RetryUnavailable)
                ));
                assert_eq!(
                    next.reconcile_employee_save(&mut recovery, &lease, &target)
                        .unwrap(),
                    SaveOutcome::Attention
                );
                assert!(next
                    .claim_next(&mut recovery, "first", "sibling", 60_000)
                    .unwrap()
                    .is_none());
                assert!(next
                    .claim_next(&mut recovery, "independent", "another", 60_000)
                    .unwrap()
                    .is_some());
                takeover = Some(next);
            })
            .unwrap();
        let next = takeover.unwrap();
        assert_eq!(
            next.reconcile_employee_save(&mut recovery, &lease, &target)
                .unwrap(),
            SaveOutcome::Verified {
                target_record_id: 1
            }
        );
        assert_eq!(
            Connection::open(target)
                .unwrap()
                .query_row("SELECT count(*) FROM records", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(next
            .claim_next(&mut recovery, "first", "again", 60_000)
            .unwrap()
            .is_none());
    }
}
