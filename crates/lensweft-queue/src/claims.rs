use crate::bounded;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use std::{fmt, time::Instant};

/// Authority for the currently active coordinator process. Share it across connections.
pub struct Coordinator {
    epoch: String,
    started: Instant,
    #[cfg(test)]
    now_ms_for_test: Option<i64>,
}

/// A worker mutation must present the current lease, including the expiry from its last grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub item_id: i64,
    pub epoch: String,
    pub worker_incarnation: String,
    pub generation: i64,
    /// Monotonic milliseconds since this epoch began. The deadline is exclusive.
    pub expires_at_ms: i64,
}

pub struct EmployeeWorkItem {
    pub queue_id: String,
    pub employee_id: String,
    pub name: String,
    pub start_month: String,
    pub amount: String,
    pub workflow_id: String,
    pub revision_hash: String,
    pub profile_hash: String,
}

impl EmployeeWorkItem {
    pub(crate) fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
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
}

pub struct Claim {
    pub lease: Lease,
    pub item: EmployeeWorkItem,
}

#[derive(Debug, PartialEq, Eq)]
pub struct OutstandingClaim {
    pub lease: Lease,
    pub needs_reconciliation: bool,
}

// Keep the projection and the authoritative outstanding-claim lookup on
// the same definition of an unresolved generation.
const OUTSTANDING: &str = "SELECT a.item_id, a.epoch, a.worker_incarnation, a.generation, a.expires_at_ms,
        a.state='needs_reconciliation'
 FROM employee_work_item_v1 AS item
 JOIN employee_work_attempt_v1 AS a ON a.item_id=item.id
 WHERE item.queue_id=?1 AND a.state IN ('processing', 'needs_reconciliation')
   AND NOT EXISTS(SELECT 1 FROM employee_resolution_v2 r WHERE r.item_id=a.item_id AND r.generation=a.generation)";

/// Queue facts from one read snapshot. Neither a dispatch token nor a run state.
#[derive(Debug, PartialEq, Eq)]
pub struct QueueObservation {
    pub restore_quarantined: bool,
    /// None says nothing about pending items, completion or worker health.
    pub outstanding: Option<AttemptObservation>,
}

/// No worker identity, epoch, grant, admission payload or target evidence.
#[derive(Debug, PartialEq, Eq)]
pub struct AttemptObservation {
    pub item_id: i64,
    pub generation: i64,
    pub lease_clock: LeaseClock,
    /// A durable Attention marker. False does not establish effect certainty.
    pub needs_reconciliation: bool,
}

/// A timing observation only. Even BeforeDeadline does not prove liveness.
#[derive(Debug, PartialEq, Eq)]
pub enum LeaseClock {
    BeforeDeadline,
    DeadlineReached,
    OtherEpoch,
}

fn lease_clock(same_epoch: bool, expires_at_ms: i64, now_ms: i64) -> LeaseClock {
    if !same_epoch {
        LeaseClock::OtherEpoch
    } else if now_ms >= expires_at_ms {
        LeaseClock::DeadlineReached
    } else {
        LeaseClock::BeforeDeadline
    }
}

#[derive(Debug)]
pub enum ClaimError {
    InvalidIdentity,
    IncompleteHistory,
    InvalidLeaseDuration,
    StaleEpoch,
    StaleLease,
    LeaseStillActive,
    SaveAlreadyPrepared,
    InvalidSavePermit,
    RetryUnavailable,
    TargetUnavailable,
    DurableStoreRequired,
    RestoreQuarantined,
    Storage(rusqlite::Error),
}

impl fmt::Display for ClaimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IncompleteHistory => f.write_str("batch evidence requires reconciliation"),
            Self::InvalidIdentity => f.write_str("invalid queue or worker incarnation"),
            Self::InvalidLeaseDuration => f.write_str("invalid lease duration or extension"),
            Self::StaleEpoch => f.write_str("coordinator epoch is no longer current"),
            Self::StaleLease => f.write_str("attempt lease is stale or expired"),
            Self::LeaseStillActive => f.write_str("attempt lease is still active"),
            Self::SaveAlreadyPrepared => f.write_str("employee save intent already exists"),
            Self::InvalidSavePermit => {
                f.write_str("save permit is spent or does not match the intent")
            }
            Self::RetryUnavailable => f.write_str("no fenced, unspent first grant"),
            Self::TargetUnavailable => {
                f.write_str("synthetic target unavailable or identity changed")
            }
            Self::DurableStoreRequired => {
                f.write_str("save requires a separate, durable queue database")
            }
            Self::RestoreQuarantined => {
                f.write_str("restored queue is quarantined; dispatch disabled")
            }
            Self::Storage(e) => write!(f, "queue storage error: {e}"),
        }
    }
}

impl std::error::Error for ClaimError {}

impl From<rusqlite::Error> for ClaimError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error)
    }
}

// Even a connection retained across activation must check the current
// catalog under the writer lock before changing the epoch or any claim.
fn write_transaction(db: &mut Connection) -> Result<Transaction<'_>, ClaimError> {
    let tx = crate::write_transaction(db)?;
    if !crate::supported_version(&tx)? {
        return Err(ClaimError::DurableStoreRequired);
    }
    Ok(tx)
}

impl Coordinator {
    /// Start a new epoch explicitly at coordinator startup. Opening a connection alone
    /// leaves the epoch intact. Outstanding attempts remain blocked across restart.
    pub fn start_epoch(db: &mut Connection) -> Result<Self, ClaimError> {
        Self::begin_epoch(db, false)
    }

    /// Install the durable dispatch barrier on an offline, staged restored queue.
    /// The caller must keep the staged database unavailable to workers until this
    /// commits, and must quiesce previous emitters independently. This is not a
    /// backup/import API or online rollback detector; it never replaces a database.
    /// All pending items require external reconciliation too. No release API exists.
    pub fn quarantine_restore(db: &mut Connection) -> Result<Self, ClaimError> {
        Self::begin_epoch(db, true)
    }

    fn begin_epoch(db: &mut Connection, restored: bool) -> Result<Self, ClaimError> {
        let tx = write_transaction(db)?;
        if restored {
            let mode: String = tx.query_row("PRAGMA main.journal_mode", [], |row| row.get(0))?;
            if !matches!(mode.as_str(), "delete" | "truncate" | "persist" | "wal") {
                return Err(ClaimError::DurableStoreRequired);
            }
            tx.execute(
                "INSERT INTO employee_queue_restore_quarantine_v1(id) VALUES(1)
                 ON CONFLICT(id) DO NOTHING",
                [],
            )?;
        }
        let epoch = tx.query_row(
            "INSERT INTO employee_queue_coordinator_v1 (id, epoch)
             VALUES (1, lower(hex(randomblob(16))))
             ON CONFLICT(id) DO UPDATE SET epoch=excluded.epoch RETURNING epoch",
            [],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(Self {
            epoch,
            started: Instant::now(),
            #[cfg(test)]
            now_ms_for_test: None,
        })
    }

    /// Claim one pending item in admission order for this queue. All admitted rows
    /// have equal priority and immediate availability. An outstanding attempt blocks
    /// further claims for the queue. The coordinator supplies an opaque incarnation
    /// unique to the worker process it launched, never a reusable PID or display name.
    pub fn claim_next(
        &self,
        db: &mut Connection,
        queue_id: &str,
        worker_incarnation: &str,
        lease_ms: i64,
    ) -> Result<Option<Claim>, ClaimError> {
        if !bounded(queue_id, 256) || !bounded(worker_incarnation, 256) {
            return Err(ClaimError::InvalidIdentity);
        }
        let tx = write_transaction(db)?;
        self.require_current(&tx)?;
        Self::require_dispatch_enabled(&tx)?;
        let now = self.now_ms();
        let expires_at = deadline(now, lease_ms)?;
        if Self::outstanding(&tx, queue_id)?.is_some() {
            return Ok(None);
        }
        let next = tx
            .query_row(
                "SELECT queue_id, employee_id, name, start_month, amount, workflow_id,
                        revision_hash, profile_hash, id,
                        1 + (retry.item_id IS NOT NULL) AS next_generation
                 FROM employee_work_item_v1 AS item
                 LEFT JOIN employee_resolution_v2 AS retry
                   ON retry.item_id=item.id AND retry.generation=1 AND retry.decision='retry_unspent'
                 WHERE queue_id=?1 AND NOT EXISTS (
                     SELECT 1 FROM employee_work_attempt_v1 AS a
                     WHERE a.item_id=item.id AND a.generation=1 + (retry.item_id IS NOT NULL)
                 )
                 ORDER BY id LIMIT 1",
                [queue_id],
                |row| Ok((row.get::<_, i64>(8)?, EmployeeWorkItem::read(row)?, row.get::<_, i64>(9)?)),
            )
            .optional()?;
        let Some((item_id, item, generation)) = next else {
            return Ok(None);
        };
        if !crate::batch::target_available(&tx, queue_id, item_id, None)? {
            return Ok(None);
        }
        let lease = tx.query_row(
            "INSERT INTO employee_work_attempt_v1
             (item_id, generation, epoch, worker_incarnation, claimed_at_ms, expires_at_ms, state)
             VALUES (?1,?6,?2,?3,?4,?5,'processing')
             RETURNING item_id, epoch, worker_incarnation, generation, expires_at_ms",
            params![
                item_id,
                self.epoch,
                worker_incarnation,
                now,
                expires_at,
                generation
            ],
            read_lease,
        )?;
        tx.commit()?;
        Ok(Some(Claim { lease, item }))
    }

    /// Read the outstanding lease for a queue, including a predecessor's epoch after reopen.
    pub fn outstanding(
        db: &Connection,
        queue_id: &str,
    ) -> rusqlite::Result<Option<OutstandingClaim>> {
        db.query_row(OUTSTANDING, [queue_id], |row| {
            Ok(OutstandingClaim {
                lease: read_lease(row)?,
                needs_reconciliation: row.get(5)?,
            })
        })
        .optional()
    }

    /// Read local employee queue facts on a dedicated, initialized connection.
    /// Errors mean unavailable, never idle. The snapshot may already be stale
    /// when displayed. It cannot acknowledge Stop or authorize retry or replay.
    pub fn observe_queue(
        &self,
        db: &mut Connection,
        queue_id: &str,
    ) -> Result<QueueObservation, ClaimError> {
        if !bounded(queue_id, 256) {
            return Err(ClaimError::InvalidIdentity);
        }
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
        if !crate::supported_version(&tx)? {
            return Err(ClaimError::DurableStoreRequired);
        }
        self.require_current(&tx)?;
        let restore_quarantined = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM employee_queue_restore_quarantine_v1 WHERE id=1)",
            [],
            |row| row.get(0),
        )?;
        // Refuse ambiguous histories instead of displaying an arbitrary owner.
        let outstanding = tx
            .query_one(OUTSTANDING, [queue_id], |row| {
                Ok(AttemptObservation {
                    item_id: row.get(0)?,
                    generation: row.get(3)?,
                    lease_clock: lease_clock(
                        row.get::<_, String>(1)? == self.epoch,
                        row.get(4)?,
                        self.now_ms(),
                    ),
                    needs_reconciliation: row.get(5)?,
                })
            })
            .optional()?;
        tx.commit()?;
        Ok(QueueObservation {
            restore_quarantined,
            outstanding,
        })
    }

    /// Extend a live lease by setting a later deadline relative to the current time.
    /// The worker must use the returned lease for subsequent mutations.
    pub fn renew(
        &self,
        db: &mut Connection,
        lease: &Lease,
        lease_ms: i64,
    ) -> Result<Lease, ClaimError> {
        let tx = write_transaction(db)?;
        let now = self.require_active(&tx, lease)?;
        let expires_at = deadline(now, lease_ms)?;
        if expires_at <= lease.expires_at_ms {
            return Err(ClaimError::InvalidLeaseDuration);
        }
        let renewed = tx.query_row(
            "UPDATE employee_work_attempt_v1 SET expires_at_ms=?3 WHERE item_id=?1 AND generation=?2
             RETURNING item_id, epoch, worker_incarnation, generation, expires_at_ms",
            params![lease.item_id, lease.generation, expires_at],
            read_lease,
        )?;
        tx.commit()?;
        Ok(renewed)
    }

    /// Record uncertainty reported by the current worker while its lease is live.
    pub fn report_uncertain(&self, db: &mut Connection, lease: &Lease) -> Result<(), ClaimError> {
        let tx = write_transaction(db)?;
        self.require_active(&tx, lease)?;
        quarantine(tx, lease)
    }

    /// Coordinator-only recovery for an expired lease or a predecessor's attempt.
    /// This records uncertainty without asserting worker quiescence or effect outcome.
    /// The queue stays blocked until independent effect reconciliation succeeds.
    pub fn quarantine_lost(&self, db: &mut Connection, lease: &Lease) -> Result<(), ClaimError> {
        let tx = write_transaction(db)?;
        self.require_current(&tx)?;
        require_attempt(&tx, lease, "processing")?;
        if lease.epoch == self.epoch && self.now_ms() < lease.expires_at_ms {
            return Err(ClaimError::LeaseStillActive);
        }
        quarantine(tx, lease)
    }

    pub(crate) fn require_active(
        &self,
        tx: &Transaction<'_>,
        lease: &Lease,
    ) -> Result<i64, ClaimError> {
        self.require_current(tx)?;
        Self::require_dispatch_enabled(tx)?;
        require_attempt(tx, lease, "processing")?;
        let now = self.now_ms();
        if lease.epoch != self.epoch || now >= lease.expires_at_ms {
            return Err(ClaimError::StaleLease);
        }
        Ok(now)
    }

    pub(crate) fn require_current(&self, tx: &Transaction<'_>) -> Result<(), ClaimError> {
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

    pub(crate) fn require_dispatch_enabled(tx: &Transaction<'_>) -> Result<(), ClaimError> {
        let quarantined: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM employee_queue_restore_quarantine_v1 WHERE id=1)",
            [],
            |row| row.get(0),
        )?;
        if quarantined {
            Err(ClaimError::RestoreQuarantined)
        } else {
            Ok(())
        }
    }

    fn now_ms(&self) -> i64 {
        #[cfg(test)]
        if let Some(now) = self.now_ms_for_test {
            return now;
        }
        i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX)
    }
}

fn deadline(now: i64, lease_ms: i64) -> Result<i64, ClaimError> {
    now.checked_add(lease_ms)
        .filter(|expires| *expires > now)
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

pub(crate) fn require_attempt(
    tx: &Transaction<'_>,
    lease: &Lease,
    state: &str,
) -> Result<(), ClaimError> {
    let matches = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM employee_work_attempt_v1
         WHERE item_id=?1 AND epoch=?2 AND worker_incarnation=?3 AND generation=?4
               AND expires_at_ms=?5 AND state=?6
               AND NOT EXISTS(SELECT 1 FROM employee_resolution_v2 WHERE item_id=?1 AND generation=?4))",
        params![
            lease.item_id,
            lease.epoch,
            lease.worker_incarnation,
            lease.generation,
            lease.expires_at_ms,
            state
        ],
        |row| row.get(0),
    )?;
    if matches {
        Ok(())
    } else {
        Err(ClaimError::StaleLease)
    }
}

fn quarantine(tx: Transaction<'_>, lease: &Lease) -> Result<(), ClaimError> {
    tx.query_row(
        "UPDATE employee_work_attempt_v1 SET state='needs_reconciliation'
         WHERE item_id=?1 AND generation=?2 RETURNING item_id",
        params![lease.item_id, lease.generation],
        |_| Ok(()),
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod observation_tests {
    use super::*;

    #[test]
    fn deadline_is_exclusive_and_never_compared_across_epochs() {
        assert_eq!(lease_clock(true, 50, 49), LeaseClock::BeforeDeadline);
        assert_eq!(lease_clock(true, 50, 50), LeaseClock::DeadlineReached);
        assert_eq!(lease_clock(true, 50, 51), LeaseClock::DeadlineReached);
        assert_eq!(lease_clock(false, 50, 49), LeaseClock::OtherEpoch);
        assert_eq!(lease_clock(false, 50, 51), LeaseClock::OtherEpoch);
    }
}

#[cfg(test)]
mod expiry_tests {
    use super::*;
    use crate::{admit, initialize, initialize_employee_target, Binding, Employee, SaveOutcome};
    use std::path::{Path, PathBuf};

    fn seed(dir: &Path) -> (Connection, Coordinator, Claim, PathBuf) {
        let mut db = Connection::open(dir.join("queue.sqlite3")).unwrap();
        initialize(&db).unwrap();
        let target = dir.join("target.sqlite3");
        initialize_employee_target(&target).unwrap();
        let employee = |id| Employee {
            id,
            name: "Synthetic",
            start_month: "01/2026",
            amount: "1.50",
        };
        let binding = Binding {
            queue_id: "entry",
            workflow_id: "employee:v1",
            revision_hash: &"a".repeat(64),
            profile_hash: &"b".repeat(64),
        };
        admit(&mut db, &binding, &[employee("002"), employee("2")]).unwrap();
        let mut coordinator = Coordinator::start_epoch(&mut db).unwrap();
        coordinator.now_ms_for_test = Some(0);
        let claim = coordinator
            .claim_next(&mut db, "entry", "worker", 1500)
            .unwrap()
            .unwrap();
        (db, coordinator, claim, target)
    }

    #[test]
    fn expired_lease_cannot_dispatch_or_complete_even_with_a_matching_receipt() {
        let before = tempfile::tempdir().unwrap();
        let after = tempfile::tempdir().unwrap();
        let (mut db, mut coordinator, claim, target) = seed(before.path());
        let permit = coordinator
            .prepare_employee_save(&mut db, &claim.lease, &target)
            .unwrap();
        let (mut saved_db, mut saved, saved_claim, saved_target) = seed(after.path());
        saved
            .prepare_employee_save(&mut saved_db, &saved_claim.lease, &saved_target)
            .unwrap()
            .dispatch(&saved, &mut saved_db, &saved_target)
            .unwrap();

        // Reach the exclusive deadline only after the live setup is complete.
        // Both permits and database lease identities still match their grants.
        coordinator.now_ms_for_test = Some(claim.lease.expires_at_ms);
        saved.now_ms_for_test = Some(saved_claim.lease.expires_at_ms);
        let count = |target: &Path| -> i64 {
            Connection::open(target)
                .unwrap()
                .query_row("SELECT count(*) FROM records", [], |row| row.get(0))
                .unwrap()
        };
        assert!(matches!(
            permit.dispatch(&coordinator, &mut db, &target),
            Err(ClaimError::StaleLease)
        ));
        assert!(matches!(
            saved.verify_employee_save(&mut saved_db, &saved_claim.lease, &saved_target),
            Err(ClaimError::StaleLease)
        ));
        coordinator.quarantine_lost(&mut db, &claim.lease).unwrap();
        saved
            .quarantine_lost(&mut saved_db, &saved_claim.lease)
            .unwrap();
        assert_eq!(
            coordinator
                .reconcile_employee_save(&mut db, &claim.lease, &target)
                .unwrap(),
            SaveOutcome::Attention
        );
        assert_eq!(
            saved
                .reconcile_employee_save(&mut saved_db, &saved_claim.lease, &saved_target)
                .unwrap(),
            SaveOutcome::Verified {
                target_record_id: 1
            }
        );
        assert_eq!(count(&target), 0);
        assert_eq!(count(&saved_target), 1);
    }
}
