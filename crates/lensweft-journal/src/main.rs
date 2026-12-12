mod uia;

use lensweft_journal::{
    append_record, file_identity, initialize_target, open_durable, require_patched_sqlite,
    verify_target,
};
use rusqlite::{Connection, OptionalExtension};
use std::error::Error;
use std::path::Path;
use std::process::{self, ExitCode};

const HELP: &str = "Usage: lensweft-journal <command>

  run <directory> [--crash-after-target-commit]
  recover <directory>
  uia-intent <journal directory> <fixture store> <employee ID> <amount> [--durable-grant]
  uia-redeem <journal directory> <receipt> <employee ID> <amount>
  uia-retry <journal directory> <fixture store> <employee ID> <actor> <reason>
  uia-recover <journal directory> <fixture store>
  uia-evidence <journal directory> <fixture store>
  sqlite-info
  --help

Use an existing directory dedicated to this synthetic fixture.";

const OPERATION_ID: &str = "fixture-v1:employee-001:save";
const BUSINESS_KEY: &str = "synthetic-employee-001";
const EXPECTED_PAYLOAD: &str = "department=synthetic-qa";
const CRASH_EXIT: i32 = 57;
// A refused grant transition: nothing changed and no dispatch is authorized.
const REFUSED_EXIT: u8 = 3;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn text(value: &std::ffi::OsString) -> Result<&str> {
    Ok(value.to_str().ok_or("invalid argument")?)
}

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
        [command, directory, store, key, amount, grant @ ..]
            if command == "uia-intent"
                && (grant.is_empty() || grant.len() == 1 && grant[0] == "--durable-grant") =>
        {
            let key = key.to_str().ok_or("invalid employee ID")?;
            let amount = amount.to_str().ok_or("invalid amount")?;
            let durable_grant = !grant.is_empty();
            println!(
                "{}",
                uia::intent(
                    Path::new(directory),
                    Path::new(store),
                    key,
                    amount,
                    durable_grant
                )?
            );
            ExitCode::SUCCESS
        }
        [command, directory, receipt, key, amount] if command == "uia-redeem" => {
            if uia::redeem(
                Path::new(directory),
                text(receipt)?,
                text(key)?,
                text(amount)?,
            )? {
                ExitCode::SUCCESS
            } else {
                eprintln!("lensweft-journal: grant refused");
                ExitCode::from(REFUSED_EXIT)
            }
        }
        [command, directory, store, key, actor, reason] if command == "uia-retry" => {
            match uia::retry(
                Path::new(directory),
                Path::new(store),
                text(key)?,
                text(actor)?,
                text(reason)?,
            )? {
                Ok(successor) => {
                    println!("{successor}");
                    ExitCode::SUCCESS
                }
                Err(refusal) => {
                    eprintln!("lensweft-journal: retry refused: {refusal}");
                    ExitCode::from(REFUSED_EXIT)
                }
            }
        }
        [command, directory, store] if command == "uia-recover" => {
            uia::recover(Path::new(directory), Path::new(store))?
        }
        [command, directory, store] if command == "uia-evidence" => {
            uia::evidence(Path::new(directory), Path::new(store))?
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
    let target = initialize_target(&path)?;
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
    append_record(&target, BUSINESS_KEY, EXPECTED_PAYLOAD, &receipt)?;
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
            verify_target(&path, BUSINESS_KEY, EXPECTED_PAYLOAD, &receipt)?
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
