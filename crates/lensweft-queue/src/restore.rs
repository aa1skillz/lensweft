use crate::{initialize, ClaimError, Coordinator};
use lensweft_publication::{publish, Mode, PublicationError};
use rusqlite::{Connection, OpenFlags};
use std::{
    fmt,
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

#[derive(Debug)]
pub enum RestoreError {
    NotStandaloneSnapshot,
    UnsupportedSchema,
    IntegrityCheckFailed,
    VisibleDurabilityUncertain(io::Error),
    Io(io::Error),
    Sqlite(rusqlite::Error),
    Quarantine(ClaimError),
}

impl fmt::Display for RestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotStandaloneSnapshot => "expected a standalone rollback-journal SQLite snapshot",
            Self::UnsupportedSchema => "unsupported queue database schema or format metadata",
            Self::IntegrityCheckFailed => "queue snapshot failed SQLite integrity checks",
            Self::VisibleDurabilityUncertain(_) => "restore is visible but durability is uncertain; retain the quarantined destination for inspection",
            Self::Io(_) => "queue restore file operation failed",
            Self::Sqlite(_) => "SQLite could not validate or close the staged queue",
            Self::Quarantine(_) => "could not commit queue restore quarantine",
        })
    }
}

impl std::error::Error for RestoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) | Self::VisibleDurabilityUncertain(error) => Some(error),
            Self::Sqlite(error) => Some(error),
            Self::Quarantine(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for RestoreError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for RestoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

/// Copy a closed, consistent queue snapshot into a new file in private local staging.
///
/// The caller supplies a trusted snapshot and exclusively controls both paths and
/// their directories for the duration of this call. A successful return means the
/// current queue schema and SQLite integrity checks passed, quarantine committed,
/// and the staged connection closed. This check does not authenticate provenance.
///
/// Keep the active store and later ledger separately. The caller owns publication
/// and must independently quiesce previous emitters. On any error, discard only
/// staging files created by this attempt.
pub fn stage_queue_restore(snapshot: &Path, staged: &Path) -> Result<(), RestoreError> {
    let (source, header) = read_snapshot(snapshot)?;
    require_no_sidecars(staged)?;
    let copy = File::create_new(staged)?;
    let result = copy_and_quarantine(source, header, copy, staged);
    if result.is_err() {
        // Best effort in the private staging directory. A cleanup failure never
        // makes a staged copy eligible for publication.
        let _ = fs::remove_file(staged);
    }
    result
}

/// Publish a trusted snapshot to a new, offline destination after emitter quiescence.
/// Both directories must be stable, private and controlled by the caller. An
/// uncertain acknowledgement leaves the published quarantine in place. A retry
/// can never replace it or an existing active database.
pub fn publish_queue_restore(snapshot: &Path, destination: &Path) -> Result<(), RestoreError> {
    publish_restore_with(snapshot, destination, publish)
}

fn publish_restore_with(
    snapshot: &Path,
    destination: &Path,
    publish_stage: impl FnOnce(NamedTempFile, &Path, Mode) -> Result<(), PublicationError>,
) -> Result<(), RestoreError> {
    let name = destination
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing restore filename"))?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent)?;
    let destination = parent.join(name);
    require_no_sidecars(&destination)?;
    let (source, header) = read_snapshot(snapshot)?;
    let stage = NamedTempFile::new_in(parent)?;
    require_no_sidecars(stage.path())?;
    copy_and_quarantine(source, header, stage.reopen()?, stage.path())?;
    publish_stage(stage, &destination, Mode::CreateNew).map_err(|error| match error {
        PublicationError::BeforePublication(e) => RestoreError::Io(e),
        PublicationError::VisibleDurabilityUncertain(e) => {
            RestoreError::VisibleDurabilityUncertain(e)
        }
    })
}

fn read_snapshot(snapshot: &Path) -> Result<(File, [u8; 100]), RestoreError> {
    if !fs::symlink_metadata(snapshot)?.is_file() {
        return Err(RestoreError::NotStandaloneSnapshot);
    }
    require_no_sidecars(snapshot)?;

    let mut source = File::open(snapshot)?;
    let mut header = [0; 100];
    match source.read_exact(&mut header) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            return Err(RestoreError::NotStandaloneSnapshot);
        }
        result => result?,
    }
    // The file format read/write bytes must both indicate rollback journaling.
    if &header[..16] != b"SQLite format 3\0" || header[18..20] != [1, 1] {
        return Err(RestoreError::NotStandaloneSnapshot);
    }

    Ok((source, header))
}

fn copy_and_quarantine(
    mut source: File,
    header: [u8; 100],
    mut copy: File,
    staged: &Path,
) -> Result<(), RestoreError> {
    copy.write_all(&header)?;
    let size = header.len() as u64 + io::copy(&mut source, &mut copy)?;
    drop(copy);
    validate_and_quarantine(staged, size)
}

fn require_no_sidecars(path: &Path) -> Result<(), RestoreError> {
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        match fs::symlink_metadata(sidecar) {
            Ok(_) => return Err(RestoreError::NotStandaloneSnapshot),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn validate_and_quarantine(staged: &Path, size: u64) -> Result<(), RestoreError> {
    let mut db = Connection::open_with_flags(
        staged,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.pragma_update(None, "trusted_schema", false)?;
    db.pragma_update(None, "query_only", true)?;
    let application_id: i64 = db.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let user_version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    // Existing queue files leave both application metadata fields unset.
    if application_id != 0 || user_version != 0 {
        return Err(RestoreError::UnsupportedSchema);
    }
    let expected = Connection::open_in_memory()?;
    initialize(&expected)?;
    if schema(&db)? != schema(&expected)? {
        return Err(RestoreError::UnsupportedSchema);
    }

    let page_count: u32 = db.pragma_query_value(None, "page_count", |row| row.get(0))?;
    let page_size: u32 = db.pragma_query_value(None, "page_size", |row| row.get(0))?;
    if u64::from(page_count) * u64::from(page_size) != size
        || db.query_row("PRAGMA main.integrity_check", [], |row| {
            row.get::<_, String>(0)
        })? != "ok"
        || db.prepare("PRAGMA main.foreign_key_check")?.exists([])?
    {
        return Err(RestoreError::IntegrityCheckFailed);
    }

    db.pragma_update(None, "query_only", false)?;
    Coordinator::quarantine_restore(&mut db).map_err(RestoreError::Quarantine)?;
    db.close().map_err(|(_, error)| error)?;
    require_no_sidecars(staged)
}

type SchemaObject = (String, String, String, Option<String>);

fn schema(db: &Connection) -> rusqlite::Result<Vec<SchemaObject>> {
    let mut query =
        db.prepare("SELECT type, name, tbl_name, sql FROM main.sqlite_schema ORDER BY type, name")?;
    let rows = query.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_publication_failures_preserve_quarantine_and_refuse_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = dir.path().join("snapshot");
        let destination = dir.path().join("restored");
        let db = Connection::open(&snapshot).unwrap();
        initialize(&db).unwrap();
        db.close().unwrap();
        let original = fs::read(&snapshot).unwrap();

        let injected = || io::Error::other("injected publication fault");
        let result = publish_restore_with(&snapshot, &destination, |_, _, _| {
            Err(PublicationError::BeforePublication(injected()))
        });
        assert!(matches!(result, Err(RestoreError::Io(_))));
        assert!(!destination.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        let result = publish_restore_with(&snapshot, &destination, |stage, path, mode| {
            publish(stage, path, mode)?;
            Err(PublicationError::VisibleDurabilityUncertain(injected()))
        });
        assert!(matches!(
            result,
            Err(RestoreError::VisibleDurabilityUncertain(_))
        ));
        let visible = fs::read(&destination).unwrap();
        assert!(matches!(publish_queue_restore(&snapshot, &destination),
            Err(RestoreError::Io(e)) if e.kind() == io::ErrorKind::AlreadyExists));
        assert_eq!(visible, fs::read(&destination).unwrap());
        let db =
            Connection::open_with_flags(&destination, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert!(db
            .prepare("SELECT 1 FROM employee_queue_restore_quarantine_v1")
            .unwrap()
            .exists([])
            .unwrap());
        assert_eq!(original, fs::read(snapshot).unwrap());
    }
}
