//! Journal and authoritative verifier for the synthetic WinForms target.
use super::{open_durable, Result};
use rusqlite::{
    params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

// The native harness drains this diagnostic stream separately from the receipt/report.
fn timed<T>(stage: &str, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    if std::env::var_os("LENSWEFT_UIA_TIMING").is_none() {
        return operation();
    }
    eprintln!("timing {stage} started");
    let start = Instant::now();
    let value = operation()?;
    eprintln!("timing {stage} {}", start.elapsed().as_micros());
    Ok(value)
}

#[cfg(windows)]
fn object_id(file: &File) -> io::Result<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandleEx, FILE_ID_INFO,
    };
    let mut id = FILE_ID_INFO::default();
    // The handle is owned by file throughout this call. The buffer has exactly
    // the layout and size required for FileIdInfo.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut id as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(format!(
        "{:016x}-{:032x}",
        id.VolumeSerialNumber,
        u128::from_be_bytes(id.FileId.Identifier)
    ))
}

#[cfg(unix)]
fn object_id(file: &File) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let stat = file.metadata()?;
    Ok(format!("{}-{}", stat.dev(), stat.ino()))
}

fn read_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ,
        };
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    options.open(path)
}

pub fn intent(directory: &Path, store: &Path, key: &str, amount: &str) -> Result<String> {
    if key.trim().is_empty() {
        return Err("empty business key".into());
    }
    let target = timed("journal_preflight", || Target::read(store))?;
    if target.rows.contains_key(key) {
        return Err("business key already exists in the fixture".into());
    }
    let store_id = target.id;
    let db = timed("journal_prepare", || {
        let db = open_durable(&directory.join("uia.sqlite3"), true)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS uia_save (
            employee TEXT PRIMARY KEY NOT NULL, amount TEXT NOT NULL, store_id TEXT NOT NULL,
            receipt TEXT UNIQUE NOT NULL DEFAULT (hex(randomblob(16))),
            certainty TEXT NOT NULL DEFAULT 'intent'
                CHECK (certainty IN ('intent','uncertain','verified_applied')),
            reason TEXT, last_verified_row INTEGER, duplicate_seen INTEGER NOT NULL DEFAULT 0,
            CHECK ((certainty = 'uncertain') = (reason IS NOT NULL)),
            CHECK (certainty != 'verified_applied' OR last_verified_row IS NOT NULL)
        );",
        )?;
        Ok(db)
    })?;
    // In this one-Save-per-employee run the key is also the operation ID.
    // An existing intent (including an uncertain one) can never grant a second Save.
    timed("journal_commit", || {
        Ok(db.execute(
            "INSERT INTO uia_save(employee, amount, store_id) VALUES (?1, ?2, ?3)",
            (key, amount, store_id),
        )?)
    })?;
    let receipt = timed("journal_receipt", || {
        Ok(db.query_row(
            "SELECT receipt FROM uia_save WHERE employee=?1",
            [key],
            |r| r.get(0),
        )?)
    })?;
    timed("journal_close", || {
        drop(db);
        Ok(receipt)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Record {
    employee_id: String,
    amount: String,
    // Legacy rows without a receipt still count towards business-key multiplicity.
    #[serde(default, deserialize_with = "read_receipt")]
    receipt: Option<String>,
}

fn read_receipt<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

struct Target {
    id: String,
    rows: HashMap<String, Vec<(i64, Record)>>,
    count: usize,
}

impl Target {
    fn read(store: &Path) -> Result<Self> {
        let directory = read_file(store)?;
        let mut manifest = read_file(&store.join("store.id"))?;
        let mut records = read_file(&store.join("lensweft-qa-records.jsonl"))?;
        let mut guid = String::new();
        manifest.read_to_string(&mut guid)?;
        if guid.len() != 32 || !guid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid fixture store identity".into());
        }
        let id = format!(
            "{guid}/{}/{}/{}",
            object_id(&directory)?,
            object_id(&manifest)?,
            object_id(&records)?
        );
        let mut log = String::new();
        records.read_to_string(&mut log)?;
        let mut rows = HashMap::new();
        let mut count = 0;
        for line in log.split_inclusive('\n') {
            let row: Record = serde_json::from_str(line.strip_suffix('\n').ok_or("torn row")?)?;
            if row.employee_id.trim().is_empty() {
                return Err("invalid employee ID in fixture".into());
            }
            count += 1;
            rows.entry(row.employee_id.clone())
                .or_insert_with(Vec::new)
                .push((count as i64, row));
        }
        Ok(Self { id, rows, count })
    }
}

// Hold the fixture's ownership lock from before reading until SQLite commits.
fn observe(store: &Path) -> Result<(File, Target)> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let ownership = options.open(store.join("lensweft-qa.lock"))?;
    ownership.try_lock()?;
    Ok((ownership, Target::read(store)?))
}

#[derive(Default, Serialize)]
struct Report {
    intents: usize,
    rows: Option<usize>,
    verified: usize,
    duplicates: usize,
    unexpected_rows: usize,
    attention: Vec<Attention>,
}

#[derive(Serialize)]
struct Attention {
    employee: String,
    reason: &'static str,
}

pub fn recover(directory: &Path, store: &Path) -> Result<ExitCode> {
    let mut db = open_durable(&directory.join("uia.sqlite3"), false)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (report, _ownership) = reconcile(&tx, store, true)?;
    timed("recovery_commit", || Ok(tx.commit()?))?;
    println!("{}", serde_json::to_string(&report)?);
    Ok(
        if report.intents > 0 && report.attention.is_empty() && report.unexpected_rows == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        },
    )
}

// Inspect the same authoritative observations without changing the journal.
// Emit only aggregates and the last committed ordinal from a fresh lab journal.
pub fn evidence(directory: &Path, store: &Path) -> Result<ExitCode> {
    use serde_json::json;

    let journal = directory.join("uia.sqlite3");
    if journal.try_exists()? {
        let mut db = Connection::open_with_flags(journal, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let tx = db.transaction()?;
        let has_table: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='uia_save')",
            [],
            |row| row.get(0),
        )?;
        if has_table {
            let last: Option<(i64, String)> = tx
                .query_row(
                    "SELECT rowid, certainty FROM uia_save ORDER BY rowid DESC LIMIT 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (report, _ownership) = reconcile(&tx, store, false)?;
            let mut attention = std::collections::BTreeMap::new();
            for entry in report.attention {
                *attention.entry(entry.reason).or_insert(0) += 1;
            }
            let last = last.map(|(ordinal, certainty)| {
                let certainty = match certainty.as_str() {
                    "intent" => "intent",
                    "uncertain" => "uncertain",
                    "verified_applied" => "verified_applied",
                    _ => "unknown",
                };
                json!({"ordinal": ordinal, "certainty": certainty})
            });
            println!(
                "{}",
                json!({
                    "status": "observed", "last_durable_intent": last,
                    "intents": report.intents, "rows": report.rows, "verified": report.verified,
                    "duplicates": report.duplicates, "unexpected_rows": report.unexpected_rows,
                    "attention_by_reason": attention,
                })
            );
            return Ok(ExitCode::SUCCESS);
        }
    }
    println!("{{\"status\":\"no_journal_intents\"}}");
    Ok(ExitCode::SUCCESS)
}

fn reconcile(tx: &Transaction<'_>, store: &Path, persist: bool) -> Result<(Report, Option<File>)> {
    let mut query =
        tx.prepare("SELECT employee, amount, store_id, receipt, duplicate_seen FROM uia_save ORDER BY employee")?;
    let intents: Vec<(String, String, String, String, bool)> = query
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    drop(query);
    let mut snapshot = timed("recovery_observe", || Ok(observe(store)))?
        .map_err(|err| eprintln!("fixture snapshot: {err}"))
        .ok();
    let mut report = Report {
        rows: snapshot.as_ref().map(|(_, s)| s.count),
        ..Report::default()
    };
    for (key, amount, store_id, receipt, duplicate_seen) in intents {
        report.intents += 1;
        let observation = match &mut snapshot {
            None => Err("target_unavailable"),
            Some((_, s)) if s.id != store_id => Err("wrong_store"),
            Some((_, s)) => match s.rows.remove(&key).as_deref() {
                Some([_]) | None if duplicate_seen => Err("previous_duplicate"),
                None => Err("absent"),
                Some([(_, observed)]) if observed.amount != amount => Err("payload_mismatch"),
                Some([(_, observed)]) if observed.receipt.as_deref() != Some(&receipt) => {
                    Err("receipt_mismatch")
                }
                Some([(index, _)]) => Ok(*index),
                _ => {
                    report.duplicates += 1;
                    Err("duplicate_key")
                }
            },
        };
        let (certainty, reason, evidence) = match observation {
            Ok(index) => {
                report.verified += 1;
                ("verified_applied", None, Some(index))
            }
            Err(reason) => {
                report.attention.push(Attention {
                    employee: key.clone(),
                    reason,
                });
                ("uncertain", Some(reason), None)
            }
        };
        if persist {
            tx.execute(
                "UPDATE uia_save SET certainty=?2, reason=?3,
             last_verified_row=COALESCE(?4,last_verified_row),
             duplicate_seen=MAX(duplicate_seen, ?5) WHERE employee=?1",
                params![
                    key,
                    certainty,
                    reason,
                    evidence,
                    reason == Some("duplicate_key")
                ],
            )?;
        }
    }
    if let Some((_, s)) = &snapshot {
        report.unexpected_rows = s.rows.values().map(Vec::len).sum();
    }
    Ok((report, snapshot.map(|(ownership, _)| ownership)))
}
