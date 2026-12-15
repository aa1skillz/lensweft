//! One selected read in a fresh, private, local store. No grants, source
//! paths, cell contents or replay instructions are persisted. A missing
//! second event means interrupted/unknown completion, never authorization.
use super::{file_identity, open_durable_with_timeout, Result};
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SCHEMA: &str = "CREATE TABLE read_step_v1(
                seq INTEGER PRIMARY KEY CHECK(seq IN (1,2)),
                event TEXT NOT NULL,
                at_utc TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                elapsed_us INTEGER NOT NULL,
                revision BLOB NOT NULL CHECK(length(revision)=32),
                approval BLOB NOT NULL CHECK(length(approval)=32)
            ) STRICT;";

pub struct ReadStep {
    db: Connection,
    path: PathBuf,
    identity: String,
    revision: [u8; 32],
    approval: [u8; 32],
    started: Instant,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Verified,
    Failed,
    Cancelled,
}

impl ReadStep {
    /// The coordinator owns a newly-created empty local file and its
    /// directory exclusively. Never open an imported or shared database.
    pub fn begin(path: &Path, revision: &[u8; 32], approval: &[u8; 32]) -> Result<Self> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() != 0 {
            return Err("expected a fresh step journal".into());
        }
        let identity = file_identity(path)?;
        let mut db = open_durable_with_timeout(path, false, Some(Duration::ZERO))?;
        let tx = db.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.execute(
            "INSERT INTO read_step_v1(seq,event,elapsed_us,revision,approval)
             VALUES(1,'admitted',0,?1,?2)",
            params![revision.as_slice(), approval.as_slice()],
        )?;
        tx.commit()?;
        let step = Self {
            db,
            path: path.into(),
            identity,
            revision: *revision,
            approval: *approval,
            started: Instant::now(),
        };
        check_store(path, &step.identity)?;
        Ok(step)
    }

    /// Consume the only writer before releasing any preview.
    pub fn finish(mut self, outcome: Outcome) -> Result<()> {
        self.commit_completion(&outcome)?;
        drop(self.db);
        if recover(&self.path, &self.identity, &self.revision, &self.approval)? != outcome {
            return Err("unexpected read completion".into());
        }
        Ok(())
    }

    fn commit_completion(&mut self, outcome: &Outcome) -> Result<()> {
        check_store(&self.path, &self.identity)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if inspect(&tx, &self.revision, &self.approval)?.is_some() {
            return Err("read already completed".into());
        }
        let event = match outcome {
            Outcome::Verified => "verified",
            Outcome::Failed => "failed",
            Outcome::Cancelled => "cancelled",
        };
        let count = tx.execute(
            "INSERT INTO read_step_v1(seq,event,elapsed_us,revision,approval)
             SELECT 2,?1,?2,revision,approval FROM read_step_v1 WHERE seq=1 AND event='admitted'",
            params![event, i64::try_from(self.started.elapsed().as_micros())?],
        )?;
        if count != 1 {
            return Err("missing read admission".into());
        }
        tx.commit()?;
        Ok(())
    }
}

// A fresh two-page database with two commits fits even at 64 KiB/page.
// Bound physical input before SQLite can parse schema or reconstruct a WAL.
fn check_store(path: &Path, identity: &str) -> Result<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        match std::fs::symlink_metadata(name) {
            Ok(meta) if meta.is_file() && meta.len() <= 1024 * 1024 => (),
            Err(e) if !suffix.is_empty() && e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err("invalid step journal file".into()),
        }
    }
    if file_identity(path)? != identity {
        return Err("step journal identity changed".into());
    }
    Ok(())
}

/// Inspect only the coordinator's private store using the identity captured
/// before dispatch and the original commitments. An error (including an
/// admission alone) leaves completion unknown and never authorizes replay.
pub fn recover(
    path: &Path,
    identity: &str,
    revision: &[u8; 32],
    approval: &[u8; 32],
) -> Result<Outcome> {
    super::require_patched_sqlite()?;
    check_store(path, identity)?;
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::ZERO)?;
    let tx = db.transaction()?;
    let outcome = inspect(&tx, revision, approval)?.ok_or("incomplete read step")?;
    check_store(path, identity)?;
    Ok(outcome)
}

fn inspect(db: &Connection, revision: &[u8; 32], approval: &[u8; 32]) -> Result<Option<Outcome>> {
    let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
    let pages: i64 = db.query_row("PRAGMA page_count", [], |r| r.get(0))?;
    if mode != "wal"
        || pages != 2
        || !db.query_row(
            "SELECT count(*) = 1 AND min(type='table' AND name='read_step_v1' AND sql=?1)
         FROM sqlite_schema",
            [SCHEMA.trim_end_matches(';')],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err("invalid step journal schema".into());
    }
    let integrity: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if integrity != "ok" {
        return Err("damaged step journal".into());
    }
    let mut stmt = db.prepare(
        "SELECT seq, event, revision=?1 AND approval=?2 AND
                elapsed_us >= 0 AND (seq != 1 OR elapsed_us = 0) AND
                at_utc = datetime(at_utc,'+0 seconds') AND substr(at_utc,12,2) < '24'
         FROM read_step_v1 ORDER BY seq LIMIT 3",
    )?;
    let mut rows = stmt.query(params![revision.as_slice(), approval.as_slice()])?;
    let mut admitted = false;
    let mut outcome = None;
    while let Some(row) = rows.next()? {
        if !row.get::<_, bool>(2)? {
            return Err("invalid step journal evidence".into());
        }
        match (row.get::<_, i64>(0)?, row.get::<_, String>(1)?.as_str()) {
            (1, "admitted") if !admitted => admitted = true,
            (2, event) if admitted && outcome.is_none() => {
                outcome = Some(match event {
                    "verified" => Outcome::Verified,
                    "failed" => Outcome::Failed,
                    "cancelled" => Outcome::Cancelled,
                    _ => return Err("unknown read outcome".into()),
                });
            }
            _ => return Err("invalid step journal sequence".into()),
        }
    }
    if !admitted {
        return Err("missing read admission".into());
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_durable;

    #[test]
    fn busy_receipt_refuses_admission_before_wal_setup_can_retry() {
        let (path, _) = fixture("busy-admission");
        let holder = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);

        // This is a fresh file, not an existing receipt rejected by the size guard.
        let start = Instant::now();
        let error = ReadStep::begin(&path, &[1; 32], &[2; 32]).err().unwrap();
        let elapsed = start.elapsed();
        holder.execute_batch("ROLLBACK").unwrap();
        drop(holder);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();

        assert_eq!(
            error
                .downcast_ref::<rusqlite::Error>()
                .and_then(rusqlite::Error::sqlite_error_code),
            Some(rusqlite::ErrorCode::DatabaseBusy)
        );
        assert!(
            elapsed < Duration::from_secs(1),
            "busy admission took {elapsed:?}"
        );
    }

    #[test]
    fn no_busy_retry_is_local_to_the_receipt_writer() {
        let (path, _) = fixture("busy-policy");
        let timeout = |db: &Connection| {
            db.pragma_query_value(None, "busy_timeout", |row| row.get::<_, i64>(0))
                .unwrap()
        };
        let step = ReadStep::begin(&path, &[1; 32], &[2; 32]).unwrap();
        assert_eq!(timeout(&step.db), 0);
        step.finish(Outcome::Cancelled).unwrap();

        let default = timeout(&Connection::open_in_memory().unwrap());
        assert_eq!(timeout(&open_durable(&path, false).unwrap()), default);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn interrupted_step_is_never_reused_and_failed_commit_is_reported() {
        for (name, event) in [
            ("crash", None),
            ("fault", None),
            ("ok", Some("verified")),
            ("stop", Some("cancelled")),
            ("invalid", Some("failed")),
        ] {
            let (path, _) = fixture(name);
            let step = ReadStep::begin(&path, &[1; 32], &[2; 32]).unwrap();
            match name {
                "crash" => drop(step),
                "fault" => {
                    step.db.execute_batch("PRAGMA query_only=ON").unwrap();
                    assert!(step.finish(Outcome::Verified).is_err());
                }
                "ok" => step.finish(Outcome::Verified).unwrap(),
                "stop" => step.finish(Outcome::Cancelled).unwrap(),
                _ => step.finish(Outcome::Failed).unwrap(),
            }
            assert!(ReadStep::begin(&path, &[1; 32], &[2; 32]).is_err());
            let db = open_durable(&path, false).unwrap();
            let actual: String = db
                .query_row(
                    "SELECT group_concat(event, ',' ORDER BY seq) FROM read_step_v1",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                actual,
                event.map_or("admitted".to_owned(), |e| format!("admitted,{e}"))
            );
            drop(db);
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }

    fn fixture(name: &str) -> (PathBuf, String) {
        let dir =
            std::env::temp_dir().join(format!("lensweft-receipt-{}-{name}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("step.sqlite3");
        std::fs::File::create_new(&path).unwrap();
        let identity = file_identity(&path).unwrap();
        (path, identity)
    }

    fn exit_at_boundary(path: &Path, phase: &str, event: &str) -> ! {
        let mut step = ReadStep::begin(path, &[1; 32], &[2; 32]).unwrap();
        if phase == "admitted" {
            std::process::exit(41);
        }
        let outcome = match event {
            "verified" => Outcome::Verified,
            "failed" => Outcome::Failed,
            "cancelled" => Outcome::Cancelled,
            _ => panic!("unexpected terminal event"),
        };
        if phase == "committed" {
            step.commit_completion(&outcome).unwrap();
            std::process::exit(42);
        }

        // Synthetic interrupted writer: the row is valid to this transaction
        // and a dirty page has reached the WAL, but no COMMIT has occurred.
        // Do not add an interruption hook to the production writer.
        assert_eq!(phase, "staged");
        let wal = path.with_file_name("step.sqlite3-wal");
        let before = std::fs::metadata(&wal).unwrap().len();
        let tx = step
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        assert_eq!(
            tx.execute(
                "INSERT INTO read_step_v1(seq,event,elapsed_us,revision,approval)
                 SELECT 2,?1,1,revision,approval FROM read_step_v1 WHERE seq=1",
                [event],
            )
            .unwrap(),
            1
        );
        assert_eq!(inspect(&tx, &[1; 32], &[2; 32]).unwrap(), Some(outcome));
        tx.cache_flush().unwrap();
        assert!(!tx.is_autocommit());
        assert!(std::fs::metadata(&wal).unwrap().len() > before);
        std::process::exit(43);
    }

    #[test]
    fn process_exit_at_commit_boundaries() {
        const CHILD: &str = "LENSWEFT_READ_STEP_CHILD_PATH";
        const PHASE: &str = "LENSWEFT_READ_STEP_PHASE";
        const EVENT: &str = "LENSWEFT_READ_STEP_EVENT";
        if let Some(path) = std::env::var_os(CHILD) {
            exit_at_boundary(
                Path::new(&path),
                &std::env::var(PHASE).unwrap(),
                &std::env::var(EVENT).unwrap(),
            );
        }

        for (phase, event, code, expected) in [
            ("admitted", "", 41, None),
            ("staged", "verified", 43, None),
            ("staged", "failed", 43, None),
            ("staged", "cancelled", 43, None),
            ("committed", "verified", 42, Some(Outcome::Verified)),
            ("committed", "failed", 42, Some(Outcome::Failed)),
            ("committed", "cancelled", 42, Some(Outcome::Cancelled)),
        ] {
            let (path, identity) = fixture(&format!("{phase}-{event}"));
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .args([
                    "--exact",
                    "read_step::tests::process_exit_at_commit_boundaries",
                ])
                .env(CHILD, &path)
                .env(PHASE, phase)
                .env(EVENT, event);
            let mut child = command.spawn().unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break status;
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("read step child timed out");
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(status.code(), Some(code), "{phase} {event}");
            let wal = path.with_file_name("step.sqlite3-wal");
            let original = std::fs::read(&wal).unwrap();
            assert!(!original.is_empty());
            let database = std::fs::read(&path).unwrap();
            for _ in 0..2 {
                let result = recover(&path, &identity, &[1; 32], &[2; 32]);
                if let Some(terminal) = &expected {
                    assert_eq!(&result.unwrap(), terminal);
                } else {
                    assert_eq!(result.unwrap_err().to_string(), "incomplete read step");
                }
                assert!(ReadStep::begin(&path, &[1; 32], &[2; 32]).is_err());
                assert_eq!(std::fs::read(&wal).unwrap(), original);
                assert_eq!(std::fs::read(&path).unwrap(), database);
            }
            // Query independently, without warming the connection before recovery.
            let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let actual: String = db
                .query_row(
                    "SELECT group_concat(event, ',' ORDER BY seq) FROM read_step_v1",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                actual,
                expected.map_or("admitted".to_owned(), |_| format!("admitted,{event}"))
            );
            drop(db);
            eprintln!(
                "checked {phase} {event}: two recoveries, SQL {actual}, database and WAL unchanged"
            );
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn refuses_wrong_binding_busy_replacement_and_missing_store() {
        let (path, identity) = fixture("binding");
        let read = || recover(&path, &identity, &[1; 32], &[2; 32]);
        ReadStep::begin(&path, &[1; 32], &[2; 32])
            .unwrap()
            .finish(Outcome::Verified)
            .unwrap();
        assert!(recover(&path, &identity, &[3; 32], &[2; 32]).is_err());
        assert!(recover(&path, &identity, &[1; 32], &[3; 32]).is_err());
        let db = open_durable(&path, false).unwrap();
        db.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE")
            .unwrap();
        let start = Instant::now();
        assert!(read().is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
        drop(db);
        assert_eq!(read().unwrap(), Outcome::Verified);
        let moved = path.with_file_name("original");
        std::fs::rename(&path, &moved).unwrap();
        assert!(read().is_err());
        assert!(!path.exists());
        std::fs::copy(moved, &path).unwrap();
        assert!(read().is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn does_not_complete_a_changed_admission() {
        let (path, identity) = fixture("changed-admission");
        let step = ReadStep::begin(&path, &[1; 32], &[2; 32]).unwrap();
        let db = open_durable(&path, false).unwrap();
        db.execute_batch("UPDATE read_step_v1 SET revision=zeroblob(32)")
            .unwrap();
        assert!(step.finish(Outcome::Verified).is_err());
        db.execute(
            "UPDATE read_step_v1 SET revision=?1",
            [[1u8; 32].as_slice()],
        )
        .unwrap();
        let read = || recover(&path, &identity, &[1; 32], &[2; 32]);
        assert_eq!(read().unwrap_err().to_string(), "incomplete read step");
        drop(db);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn refuses_malformed_or_oversized_receipts() {
        for (i, sql) in [
            "DELETE FROM read_step_v1 WHERE seq=1",
            "UPDATE read_step_v1 SET event='verified' WHERE seq=1",
            "UPDATE read_step_v1 SET elapsed_us=1 WHERE seq=1",
            "UPDATE read_step_v1 SET revision=zeroblob(32) WHERE seq=1",
            "UPDATE read_step_v1 SET approval=zeroblob(32) WHERE seq=2",
            "UPDATE read_step_v1 SET event='unknown' WHERE seq=2",
            "UPDATE read_step_v1 SET elapsed_us=-1 WHERE seq=2",
            "UPDATE read_step_v1 SET at_utc='2026-02-31 01:02:03'",
            "CREATE TRIGGER extra AFTER INSERT ON read_step_v1 BEGIN SELECT 1; END",
            "PRAGMA ignore_check_constraints=ON; UPDATE read_step_v1 SET seq=3 WHERE seq=2",
        ]
        .into_iter()
        .enumerate()
        {
            let (path, identity) = fixture(&format!("malformed-{i}"));
            ReadStep::begin(&path, &[1; 32], &[2; 32])
                .unwrap()
                .finish(Outcome::Verified)
                .unwrap();
            let db = open_durable(&path, false).unwrap();
            db.execute_batch(sql).unwrap();
            assert!(
                recover(&path, &identity, &[1; 32], &[2; 32]).is_err(),
                "{sql}"
            );
            drop(db);
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
        let (path, identity) = fixture("oversize");
        ReadStep::begin(&path, &[1; 32], &[2; 32])
            .unwrap()
            .finish(Outcome::Verified)
            .unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(1024 * 1024 + 1)
            .unwrap();
        assert!(recover(&path, &identity, &[1; 32], &[2; 32]).is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
