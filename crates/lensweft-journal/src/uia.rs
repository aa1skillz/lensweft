//! Journal and authoritative verifier for the synthetic WinForms target.
use super::{open_durable, Result};
use rusqlite::params;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::Path;
use std::process::ExitCode;

fn identity(store: &Path) -> Result<String> {
    let id = fs::read_to_string(store.join("store.id"))?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid fixture store identity".into());
    }
    Ok(id)
}

pub fn intent(directory: &Path, store: &Path, key: &str, amount: &str) -> Result<String> {
    if key.trim().is_empty() {
        return Err("empty business key".into());
    }
    let store_id = identity(store)?;
    let db = open_durable(&directory.join("uia.sqlite3"), true)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS uia_save (
            employee TEXT PRIMARY KEY NOT NULL, amount TEXT NOT NULL, store_id TEXT NOT NULL,
            receipt TEXT UNIQUE NOT NULL DEFAULT (hex(randomblob(16))),
            certainty TEXT NOT NULL DEFAULT 'intent'
                CHECK (certainty IN ('intent','uncertain','verified_applied')),
            reason TEXT, last_verified_row INTEGER,
            CHECK ((certainty = 'uncertain') = (reason IS NOT NULL)),
            CHECK (certainty != 'verified_applied' OR last_verified_row IS NOT NULL)
        );",
    )?;
    // In this one-Save-per-employee run the key is also the operation ID.
    // An existing intent (including an uncertain one) can never grant a second Save.
    db.execute(
        "INSERT INTO uia_save(employee, amount, store_id) VALUES (?1, ?2, ?3)",
        (key, amount, store_id),
    )?;
    Ok(db.query_row(
        "SELECT receipt FROM uia_save WHERE employee=?1",
        [key],
        |r| r.get(0),
    )?)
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

struct Snapshot {
    _ownership: File,
    id: String,
    rows: HashMap<String, Vec<(i64, Record)>>,
    count: usize,
}

impl Snapshot {
    fn open(store: &Path) -> Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let ownership = options.open(store.join("lensweft-qa.lock"))?;
        // On Windows share_mode(0) excludes the fixture and all other openers.
        // Also take an OS lock for the portable verifier tests.
        ownership.try_lock()?;
        let id = identity(store)?;
        let log = match fs::read_to_string(store.join("lensweft-qa-records.jsonl")) {
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            other => other?,
        };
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
        Ok(Self {
            _ownership: ownership,
            id,
            rows,
            count,
        })
    }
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
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut query =
        tx.prepare("SELECT employee, amount, store_id, receipt FROM uia_save ORDER BY employee")?;
    let intents: Vec<(String, String, String, String)> = query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    drop(query);
    let mut snapshot = Snapshot::open(store)
        .map_err(|err| eprintln!("fixture snapshot: {err}"))
        .ok();
    let mut report = Report {
        rows: snapshot.as_ref().map(|s| s.count),
        ..Report::default()
    };
    for (key, amount, store_id, receipt) in intents {
        report.intents += 1;
        let observation = match &mut snapshot {
            None => Err("target_unavailable"),
            Some(s) if s.id != store_id => Err("wrong_store"),
            Some(s) => match s.rows.remove(&key).as_deref() {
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
        tx.execute(
            "UPDATE uia_save SET certainty=?2, reason=?3,
             last_verified_row=COALESCE(?4,last_verified_row) WHERE employee=?1",
            params![key, certainty, reason, evidence],
        )?;
    }
    if let Some(s) = &snapshot {
        report.unexpected_rows = s.rows.values().map(Vec::len).sum();
    }
    tx.commit()?;
    println!("{}", serde_json::to_string(&report)?);
    Ok(
        if report.intents > 0 && report.attention.is_empty() && report.unexpected_rows == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        },
    )
}
