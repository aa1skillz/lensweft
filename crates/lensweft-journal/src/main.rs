mod uia;

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::error::Error;
use std::path::Path;
use std::process::{self, ExitCode};

const HELP: &str = "Usage: lensweft-journal <command>

  run <directory> [--crash-after-target-commit]
  recover <directory>
  uia-intent <journal directory> <fixture store> <employee ID> <amount>
  uia-recover <journal directory> <fixture store>
  sqlite-info
  --help

Use an existing directory dedicated to this synthetic fixture.";

const OPERATION_ID: &str = "fixture-v1:employee-001:save";
const BUSINESS_KEY: &str = "synthetic-employee-001";
const EXPECTED_PAYLOAD: &str = "department=synthetic-qa";
const CRASH_EXIT: i32 = 57;
const MIN_SQLITE_VERSION: i32 = 3_051_003;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    match cli() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("lensweft-journal: {error}");
            ExitCode::FAILURE
        }
    }
}

fn cli() -> Result<ExitCode> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let code = match args.as_slice() {
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        [command] if command == "sqlite-info" => {
            let db = Connection::open_in_memory()?;
            let source_id: String =
                db.query_row("SELECT sqlite_source_id()", [], |row| row.get(0))?;
            println!("SQLite {}\nsource_id={source_id}", rusqlite::version());
            require_patched_sqlite()?;
            ExitCode::SUCCESS
        }
        [command, directory, store, key, amount] if command == "uia-intent" => {
            let key = key.to_str().ok_or("invalid employee ID")?;
            let amount = amount.to_str().ok_or("invalid amount")?;
            println!(
                "{}",
                uia::intent(Path::new(directory), Path::new(store), key, amount)?
            );
            ExitCode::SUCCESS
        }
        [command, directory, store] if command == "uia-recover" => {
            uia::recover(Path::new(directory), Path::new(store))?
        }
        [command, directory] if command == "run" => run(Path::new(directory), false)?,
        [command, directory, flag] if command == "run" && flag == "--crash-after-target-commit" => {
            run(Path::new(directory), true)?
        }
        [command, directory] if command == "recover" => {
            let journal = open_durable(&Path::new(directory).join("journal.sqlite3"), false)?;
            recover(&journal, Path::new(directory))?
        }
        _ => return Err("invalid arguments (see --help)".into()),
    };
    Ok(code)
}

fn require_patched_sqlite() -> Result<()> {
    if rusqlite::version_number() < MIN_SQLITE_VERSION {
        return Err("SQLite 3.51.3 or later is required for WAL".into());
    }
    Ok(())
}

fn open_durable(path: &Path, create: bool) -> Result<Connection> {
    require_patched_sqlite()?;
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let db = Connection::open_with_flags(path, flags)?;
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
    if mode != "wal" {
        return Err("SQLite did not enable WAL".into());
    }
    db.pragma_update(None, "synchronous", "FULL")?;
    Ok(db)
}

fn run(directory: &Path, crash: bool) -> Result<ExitCode> {
    let journal = open_durable(&directory.join("journal.sqlite3"), true)?;
    journal.execute(
        "CREATE TABLE IF NOT EXISTS effect (
            operation_id TEXT PRIMARY KEY NOT NULL,
            state TEXT NOT NULL CHECK (state IN ('intent', 'verified_applied')),
            receipt TEXT NOT NULL DEFAULT (hex(randomblob(16))),
            target_record_id INTEGER,
            CHECK ((state = 'verified_applied') = (target_record_id IS NOT NULL))
        )",
        [],
    )?;
    // This standalone statement commits the intent before opening the target.
    let inserted = journal.execute(
        "INSERT INTO effect (operation_id, state) VALUES (?1, 'intent')
         ON CONFLICT(operation_id) DO NOTHING",
        [OPERATION_ID],
    )?;
    if inserted == 0 {
        return Err("operation already recorded (use recover)".into());
    }

    let receipt: String = journal.query_row(
        "SELECT receipt FROM effect WHERE operation_id = ?1",
        [OPERATION_ID],
        |row| row.get(0),
    )?;
    let path = directory.join("target.sqlite3");
    let target = open_durable(&path, true)?;
    journal.execute(
        "CREATE TABLE IF NOT EXISTS target_binding (
            operation_id TEXT PRIMARY KEY NOT NULL, file_id TEXT NOT NULL
        )",
        [],
    )?;
    journal.execute(
        "INSERT INTO target_binding(operation_id, file_id) VALUES (?1, ?2)",
        (OPERATION_ID, file_identity(&path)?),
    )?;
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
    target.execute(
        "INSERT INTO records (business_key, payload, receipt) VALUES (?1, ?2, ?3)",
        (BUSINESS_KEY, EXPECTED_PAYLOAD, receipt),
    )?;
    if crash {
        // Exit before returning an acknowledgement or closing either connection.
        process::exit(CRASH_EXIT);
    }

    recover(&journal, directory)
}

fn recover(journal: &Connection, directory: &Path) -> Result<ExitCode> {
    let (state, receipt): (String, String) = journal.query_row(
        "SELECT state, receipt FROM effect WHERE operation_id = ?1",
        [OPERATION_ID],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if state == "verified_applied" {
        println!("verified_applied");
        return Ok(ExitCode::SUCCESS);
    }

    let path = directory.join("target.sqlite3");
    // Older or interrupted intents may have no binding. Never infer one at recovery.
    let bound: bool = journal.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='target_binding')",
        [],
        |row| row.get(0),
    )?;
    let expected: Option<String> = if bound {
        journal
            .query_row(
                "SELECT file_id FROM target_binding WHERE operation_id=?1",
                [OPERATION_ID],
                |row| row.get(0),
            )
            .optional()?
    } else {
        None
    };
    let record_id = match expected {
        Some(id) if path.try_exists()? && file_identity(&path)? == id => {
            verify_target(&path, &receipt)?
        }
        _ => None,
    };
    let Some(record_id) = record_id else {
        println!("needs_reconciliation");
        return Ok(ExitCode::from(2));
    };

    // Persist the verification state and checkpoint together.
    journal.execute(
        "UPDATE effect SET state = 'verified_applied', target_record_id = ?2
         WHERE operation_id = ?1 AND state = 'intent'",
        (OPERATION_ID, record_id),
    )?;
    println!("verified_applied");
    Ok(ExitCode::SUCCESS)
}

fn verify_target(path: &Path, receipt: &str) -> Result<Option<i64>> {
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
            "SELECT MIN(id) FROM records WHERE business_key = ?1
             HAVING COUNT(*) = 1 AND MIN(payload) = ?2 AND MIN(receipt) = ?3",
            (BUSINESS_KEY, EXPECTED_PAYLOAD, receipt),
            |row| row.get(0),
        )
        .optional()?)
}

#[cfg(unix)]
fn file_identity(path: &Path) -> std::io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path)?;
    Ok(format!("unix:{}:{}", metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn file_identity(path: &Path) -> std::io::Result<String> {
    let file = std::fs::File::open(path)?;
    let info = winapi_util::file::information(&file)?;
    Ok(format!(
        "windows:{}:{}",
        info.volume_serial_number(),
        info.file_index()
    ))
}
