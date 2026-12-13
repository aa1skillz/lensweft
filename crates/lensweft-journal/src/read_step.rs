//! One selected read in a fresh, private, local store. No grants, source
//! paths, cell contents or replay instructions are persisted. A missing
//! second event means interrupted/unknown completion, never authorization.
use super::{file_identity, open_durable, Result};
use rusqlite::{params, Connection};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub struct ReadStep {
    db: Connection,
    path: PathBuf,
    identity: String,
    started: Instant,
}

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
        let mut db = open_durable(path, false)?;
        db.busy_timeout(Duration::ZERO)?;
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE read_step_v1(
                seq INTEGER PRIMARY KEY CHECK(seq IN (1,2)),
                event TEXT NOT NULL,
                at_utc TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                elapsed_us INTEGER NOT NULL,
                revision BLOB NOT NULL CHECK(length(revision)=32),
                approval BLOB NOT NULL CHECK(length(approval)=32)
            ) STRICT;",
        )?;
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
            started: Instant::now(),
        };
        step.check_identity()?;
        Ok(step)
    }

    fn check_identity(&self) -> Result<()> {
        if !self.path.symlink_metadata()?.is_file() || file_identity(&self.path)? != self.identity {
            return Err("step journal identity changed".into());
        }
        Ok(())
    }

    /// Consume the only writer before releasing any preview.
    pub fn finish(self, outcome: Outcome) -> Result<()> {
        self.check_identity()?;
        let event = match outcome {
            Outcome::Verified => "verified",
            Outcome::Failed => "failed",
            Outcome::Cancelled => "cancelled",
        };
        let count = self.db.execute(
            "INSERT INTO read_step_v1(seq,event,elapsed_us,revision,approval)
             SELECT 2,?1,?2,revision,approval FROM read_step_v1 WHERE seq=1 AND event='admitted'",
            params![event, i64::try_from(self.started.elapsed().as_micros())?],
        )?;
        if count != 1 {
            return Err("missing read admission".into());
        }
        self.check_identity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_step_is_never_reused_and_failed_commit_is_reported() {
        for (name, event) in [
            ("crash", None),
            ("fault", None),
            ("ok", Some("verified")),
            ("stop", Some("cancelled")),
            ("invalid", Some("failed")),
        ] {
            let path =
                std::env::temp_dir().join(format!("lensweft-read-{}-{name}", std::process::id()));
            std::fs::File::create_new(&path).unwrap();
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
            std::fs::remove_file(path).unwrap();
        }
    }
}
