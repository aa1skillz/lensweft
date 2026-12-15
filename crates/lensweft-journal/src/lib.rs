//! Local SQLite fixture shared by the journal spike and portable coordinator.
pub mod read_step;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::{error::Error, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const MIN_SQLITE_VERSION: i32 = 3_051_003;

pub fn require_patched_sqlite() -> Result<()> {
    if rusqlite::version_number() < MIN_SQLITE_VERSION {
        return Err("SQLite 3.51.3 or later is required for WAL".into());
    }
    Ok(())
}

pub fn open_durable(path: &Path, create: bool) -> Result<Connection> {
    open_durable_with_timeout(path, create, None)
}

fn open_durable_with_timeout(
    path: &Path,
    create: bool,
    busy_timeout: Option<std::time::Duration>,
) -> Result<Connection> {
    require_patched_sqlite()?;
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let db = Connection::open_with_flags(path, flags)?;
    // Switching to WAL can itself contend for a lock. Install the caller's
    // policy before any SQL, preserving rusqlite's default for other stores.
    if let Some(timeout) = busy_timeout {
        db.busy_timeout(timeout)?;
    }
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
    if mode != "wal" {
        return Err("SQLite did not enable WAL".into());
    }
    db.pragma_update(None, "synchronous", "FULL")?;
    Ok(db)
}

pub fn initialize_target(path: &Path) -> Result<Connection> {
    let target = open_durable(path, true)?;
    // Each save creates a fresh row, including repeated saves of the same key.
    target.execute(
        "CREATE TABLE IF NOT EXISTS records (
            id INTEGER PRIMARY KEY,
            business_key TEXT NOT NULL,
            payload TEXT NOT NULL,
            receipt TEXT NOT NULL
        )",
        [],
    )?;
    Ok(target)
}

pub fn append_record(
    target: &Connection,
    key: &str,
    payload: &str,
    receipt: &str,
) -> rusqlite::Result<()> {
    target.execute(
        "INSERT INTO records (business_key, payload, receipt) VALUES (?1, ?2, ?3)",
        (key, payload, receipt),
    )?;
    Ok(())
}

pub fn verify_target(path: &Path, key: &str, payload: &str, receipt: &str) -> Result<Option<i64>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let target = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let initialized: bool = target.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'records')",
        [],
        |row| row.get(0),
    )?;
    if !initialized {
        return Ok(None);
    }
    // Count by business key so an exact match plus a conflicting row is ambiguous.
    Ok(target
        .query_row(
            "SELECT MIN(id) FROM records WHERE business_key = ?1 OR receipt = ?3
             HAVING COUNT(*) = 1 AND MIN(business_key) = ?1 AND MIN(payload) = ?2 AND MIN(receipt) = ?3",
            (key, payload, receipt),
            |row| row.get(0),
        )
        .optional()?)
}

#[cfg(unix)]
pub fn file_identity(path: &Path) -> std::io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path)?;
    Ok(format!("unix:{}:{}", metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
pub fn file_identity(path: &Path) -> std::io::Result<String> {
    let file = std::fs::File::open(path)?;
    let info = winapi_util::file::information(&file)?;
    Ok(format!(
        "windows:{}:{}",
        info.volume_serial_number(),
        info.file_index()
    ))
}
