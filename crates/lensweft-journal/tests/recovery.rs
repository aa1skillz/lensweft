use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{self, Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_lensweft-journal");

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("lensweft-journal-{}-{id}", process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create fixture directory: {err}"),
            }
        }
    }

    fn cli(&self, command: &str, extra: &[&str]) -> Output {
        Command::new(BIN)
            .arg(command)
            .arg(&self.0)
            .args(extra)
            .output()
            .unwrap()
    }

    fn crash_after_save(&self) {
        let output = self.cli("run", &["--crash-after-target-commit"]);
        assert_eq!(output.status.code(), Some(57), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }

    fn journal_entry(&self) -> (String, Option<i64>) {
        let journal = Connection::open_with_flags(
            self.0.join("journal.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        journal
            .query_row("SELECT state, target_record_id FROM effect", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap()
    }

    fn target(&self, flags: OpenFlags) -> Connection {
        Connection::open_with_flags(self.0.join("target.sqlite3"), flags).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn count_records(target: &Connection) -> i64 {
    target
        .query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn restart_verifies_target_commit_before_ack_without_replay() {
    let fixture = Fixture::new();
    fixture.crash_after_save();
    assert_eq!(fixture.journal_entry(), ("intent".into(), None));
    let target = fixture.target(OpenFlags::SQLITE_OPEN_READ_ONLY);
    let saved: (i64, String, String) = target
        .query_row("SELECT id, business_key, payload FROM records", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(saved.1, "synthetic-employee-001");
    assert_eq!(saved.2, "department=synthetic-qa");
    assert_eq!(count_records(&target), 1);
    drop(target);
    assert!(fixture.0.join("journal.sqlite3-wal").is_file());
    assert!(fixture.0.join("target.sqlite3-wal").is_file());

    for _ in 0..2 {
        let output = fixture.cli("recover", &[]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"verified_applied\n");
        assert_eq!(
            fixture.journal_entry(),
            ("verified_applied".into(), Some(saved.0))
        );
        assert_eq!(
            count_records(&fixture.target(OpenFlags::SQLITE_OPEN_READ_ONLY)),
            1
        );
    }

    let output = fixture.cli("run", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        count_records(&fixture.target(OpenFlags::SQLITE_OPEN_READ_ONLY)),
        1
    );
}

#[test]
fn ambiguous_target_evidence_leaves_intent_unresolved() {
    for (mutation, remaining_rows) in [
        ("DELETE FROM records", 0),
        ("UPDATE records SET payload = 'different-payload'", 1),
        (
            "INSERT INTO records (business_key, payload, receipt)
             SELECT business_key, 'different-payload', receipt FROM records",
            2,
        ),
    ] {
        let fixture = Fixture::new();
        fixture.crash_after_save();
        fixture
            .target(OpenFlags::SQLITE_OPEN_READ_WRITE)
            .execute(mutation, [])
            .unwrap();

        let output = fixture.cli("recover", &[]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert_eq!(output.stdout, b"needs_reconciliation\n");
        assert_eq!(fixture.journal_entry(), ("intent".into(), None));
        let output = fixture.cli("run", &[]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(
            count_records(&fixture.target(OpenFlags::SQLITE_OPEN_READ_ONLY)),
            remaining_rows
        );
    }
}

#[test]
fn receipt_from_another_execution_cannot_confirm_this_effect() {
    let fixture = Fixture::new();
    let other = Fixture::new();
    fixture.crash_after_save();
    other.crash_after_save();
    let foreign_receipt: String = other
        .target(OpenFlags::SQLITE_OPEN_READ_ONLY)
        .query_row("SELECT receipt FROM records", [], |row| row.get(0))
        .unwrap();
    fixture
        .target(OpenFlags::SQLITE_OPEN_READ_WRITE)
        .execute("UPDATE records SET receipt = ?1", [foreign_receipt])
        .unwrap();
    let output = fixture.cli("recover", &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(fixture.journal_entry(), ("intent".into(), None));
}

#[test]
fn intent_write_failure_prevents_dispatch() {
    let fixture = Fixture::new();
    let journal = Connection::open(fixture.0.join("journal.sqlite3")).unwrap();
    journal
        .execute_batch(
            "CREATE TABLE effect (operation_id TEXT PRIMARY KEY, state TEXT);
             CREATE TRIGGER reject_intent BEFORE INSERT ON effect
             BEGIN SELECT RAISE(ABORT, 'synthetic write failure'); END;",
        )
        .unwrap();
    drop(journal);
    let output = fixture.cli("run", &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("synthetic write failure"));
    assert!(!fixture.0.join("target.sqlite3").exists());
}

#[test]
fn cli_reports_bundled_patched_sqlite() {
    let help = Command::new(BIN).arg("--help").output().unwrap();
    assert!(help.status.success(), "{help:?}");
    assert!(String::from_utf8_lossy(&help.stdout).contains("--crash-after-target-commit"));

    let info = Command::new(BIN).arg("sqlite-info").output().unwrap();
    assert!(info.status.success(), "{info:?}");
    let stdout = String::from_utf8(info.stdout).unwrap();
    assert!(stdout.contains("SQLite 3.54.1\n"));
    assert!(stdout.contains(
        "source_id=2026-10-16 14:45:20 555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76"
    ));
}

#[test]
fn replacing_target_with_same_receipt_snapshot_keeps_intent_unresolved() {
    let fixture = Fixture::new();
    fixture.crash_after_save();
    let snapshot = fixture.0.join("snapshot.sqlite3");
    let target = fixture.target(OpenFlags::SQLITE_OPEN_READ_WRITE);
    target
        .execute("VACUUM INTO ?1", [snapshot.to_str().unwrap()])
        .unwrap();
    target
        .execute(
            "INSERT INTO records (business_key,payload,receipt)
                    SELECT business_key,payload,receipt FROM records",
            [],
        )
        .unwrap();
    assert_eq!(count_records(&target), 2);
    drop(target);
    let path = fixture.0.join("target.sqlite3");
    std::fs::rename(&path, fixture.0.join("original.sqlite3")).unwrap();
    std::fs::rename(snapshot, &path).unwrap();
    assert_eq!(
        count_records(&fixture.target(OpenFlags::SQLITE_OPEN_READ_ONLY)),
        1
    );
    let output = fixture.cli("recover", &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(fixture.journal_entry(), ("intent".into(), None));
}

#[test]
fn recovery_does_not_backfill_an_unbound_legacy_intent() {
    let fixture = Fixture::new();
    fixture.crash_after_save();
    Connection::open(fixture.0.join("journal.sqlite3"))
        .unwrap()
        .execute("DROP TABLE target_binding", [])
        .unwrap();
    let output = fixture.cli("recover", &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(fixture.journal_entry(), ("intent".into(), None));
}

#[test]
fn uia_recovery_reopens_the_quiescent_store_and_refuses_replay() {
    use serde_json::{json, Value};
    let fixture = Fixture::new();
    let store = fixture.0.join("store");
    fs::create_dir(&store).unwrap();
    let identity = store.join("store.id");
    let lock = store.join("lensweft-qa.lock");
    let log = store.join("lensweft-qa-records.jsonl");
    fs::write(&identity, "0123456789abcdef0123456789abcdef").unwrap();
    fs::write(&lock, "").unwrap();
    fs::write(&log, "").unwrap();
    let store_dir = store.to_str().unwrap();
    let intent = || fixture.cli("uia-intent", &[store_dir, "00123", " 0008.50 Δ "]);
    let grant = intent();
    assert!(grant.status.success(), "{grant:?}");
    let receipt = String::from_utf8(grant.stdout).unwrap();
    let exact = json!({"EmployeeId":"00123","Amount":" 0008.50 Δ ","Receipt":receipt.trim()});
    let record = format!("{exact}\n");
    let recover = |directory: &str, expected_code: i32| -> Value {
        let output = fixture.cli("uia-recover", &[directory]);
        assert_eq!(output.status.code(), Some(expected_code), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let verify = |code| recover(store_dir, code);
    assert_eq!(verify(2)["attention"][0]["reason"], "absent");
    assert!(!intent().status.success());
    assert_eq!(fs::read(&log).unwrap(), b"");
    fs::write(&log, &record).unwrap();
    for _ in 0..2 {
        assert_eq!(verify(0)["verified"], 1);
        assert_eq!(fs::read_to_string(&log).unwrap(), record);
        assert!(!intent().status.success());
    }

    let other = Fixture::new();
    let other_dir = other.0.to_str().unwrap();
    let missing = other.0.join("missing");
    assert_eq!(
        recover(missing.to_str().unwrap(), 2)["attention"][0]["reason"],
        "target_unavailable"
    );
    assert!(!missing.exists());
    fs::rename(&log, store.join("offlined-log")).unwrap();
    assert_eq!(verify(2)["attention"][0]["reason"], "target_unavailable");
    assert!(!log.exists());
    fs::rename(store.join("offlined-log"), &log).unwrap();
    assert_eq!(
        recover(other_dir, 2)["attention"][0]["reason"],
        "target_unavailable"
    );
    assert_eq!(fs::read_dir(&other.0).unwrap().count(), 0);
    fs::write(other.0.join("store.id"), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
    fs::write(other.0.join("lensweft-qa.lock"), "").unwrap();
    fs::write(other.0.join("lensweft-qa-records.jsonl"), &record).unwrap();
    assert_eq!(
        recover(other_dir, 2)["attention"][0]["reason"],
        "wrong_store"
    );

    // Clone all content after the Save, including the original GUID and receipt.
    fs::copy(&identity, other.0.join("store.id")).unwrap();
    assert_eq!(
        recover(other_dir, 2)["attention"][0]["reason"],
        "wrong_store"
    );
    // Put that snapshot at the original pathname after a later duplicate.
    fs::write(&log, format!("{record}{record}")).unwrap();
    let original = fixture.0.join("original");
    fs::rename(&store, &original).unwrap();
    fs::create_dir(&store).unwrap();
    for name in ["store.id", "lensweft-qa.lock", "lensweft-qa-records.jsonl"] {
        fs::copy(other.0.join(name), store.join(name)).unwrap();
    }
    assert_eq!(verify(2)["attention"][0]["reason"], "wrong_store");
    fs::remove_dir_all(&store).unwrap();
    fs::rename(&original, &store).unwrap();
    // New run against an already populated target must fail before dispatch.
    let new_run = Fixture::new();
    assert!(!new_run
        .cli("uia-intent", &[store_dir, "00123", " 0008.50 Δ "])
        .status
        .success());
    assert!(!new_run.0.join("uia.sqlite3").exists());
    fs::write(&log, &record).unwrap();

    let ownership = fs::File::open(&lock).unwrap();
    ownership.try_lock().unwrap();
    assert_eq!(verify(2)["attention"][0]["reason"], "target_unavailable");
    drop(ownership);
    assert_eq!(verify(0)["verified"], 1);

    let mut wrong_payload = exact.clone();
    wrong_payload["Amount"] = json!("0008.50 Δ");
    let mut wrong_receipt = exact.clone();
    wrong_receipt["Receipt"] = json!("foreign");
    let legacy = json!({"EmployeeId":"00123","Amount":" 0008.50 Δ "});
    for (contents, reason) in [
        (format!("{wrong_payload}\n"), "payload_mismatch"),
        (format!("{wrong_receipt}\n"), "receipt_mismatch"),
        (format!("{legacy}\n"), "receipt_mismatch"),
        (format!("{record}{legacy}\n"), "duplicate_key"),
        (record.trim_end().to_owned(), "partial_target"),
        (format!("{record}{{}}\n"), "partial_target"),
    ] {
        fs::write(&log, &contents).unwrap();
        let report = verify(2);
        assert_eq!(report["verified"], 0);
        assert_eq!(report["attention"][0]["reason"], reason);
        assert_eq!(report["duplicates"], usize::from(reason == "duplicate_key"));
        assert!(!intent().status.success());
        assert_eq!(fs::read_to_string(&log).unwrap(), contents);
    }
    let orphan = json!({"EmployeeId":"orphan","Amount":"0"});
    fs::write(&log, format!("{record}{orphan}\n")).unwrap();
    let report = verify(2);
    assert_eq!(report["unexpected_rows"], 1);
    assert_eq!(report["attention"][0]["reason"], "previous_duplicate");
}

#[test]
fn uia_intent_without_store_identity_never_grants_dispatch() {
    let fixture = Fixture::new();
    let output = fixture.cli("uia-intent", &[fixture.0.to_str().unwrap(), "001", "0"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 0);
}

#[test]
fn busy_uia_evidence_refuses_promptly_then_observes_the_unchanged_intent() {
    use std::time::{Duration, Instant};

    let fixture = Fixture::new();
    let store = fixture.0.join("store");
    fs::create_dir(&store).unwrap();
    fs::write(store.join("store.id"), "0123456789abcdef0123456789abcdef").unwrap();
    fs::write(store.join("lensweft-qa.lock"), "").unwrap();
    let records = store.join("lensweft-qa-records.jsonl");
    fs::write(&records, "").unwrap();
    let store = store.to_str().unwrap();
    // A legacy fixture intent only. No grant, dispatch or recovery.
    let intent = fixture.cli("uia-intent", &[store, "E1", "1"]);
    assert!(intent.status.success(), "{intent:?}");

    let journal = fixture.0.join("uia.sqlite3");
    let holder = Connection::open_with_flags(&journal, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    holder
        .execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE")
        .unwrap();
    let start = Instant::now();
    let blocked = fixture.cli("uia-evidence", &[store]);
    let elapsed = start.elapsed();
    assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
    assert!(blocked.stdout.is_empty());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("database is locked"));
    holder.execute_batch("ROLLBACK").unwrap();
    drop(holder);

    let fresh = fixture.cli("uia-evidence", &[store]);
    assert!(fresh.status.success(), "{fresh:?}");
    let report: serde_json::Value = serde_json::from_slice(&fresh.stdout).unwrap();
    assert_eq!(report["status"], "observed");
    assert_eq!(report["last_durable_intent"]["certainty"], "intent");
    assert_eq!(report["attention_by_reason"]["absent"], 1);
    assert_eq!(report["verified"], 0);
    assert!(fs::read(records).unwrap().is_empty());
    assert!(
        elapsed < Duration::from_secs(2),
        "busy diagnostic took {elapsed:?}"
    );
}

#[test]
fn uia_partial_evidence_is_redacted_and_does_not_change_certainty() {
    use serde_json::{json, Value};

    let fixture = Fixture::new();
    let store = fixture.0.join("store");
    fs::create_dir(&store).unwrap();
    fs::write(store.join("store.id"), "0123456789abcdef0123456789abcdef").unwrap();
    fs::write(store.join("lensweft-qa.lock"), "").unwrap();
    let records = store.join("lensweft-qa-records.jsonl");
    fs::write(&records, "").unwrap();
    let store = store.to_str().unwrap();
    let inspect = || -> Value {
        let output = fixture.cli("uia-evidence", &[store]);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    assert_eq!(inspect(), json!({"status":"no_journal_intents"}));
    assert!(!fixture.0.join("uia.sqlite3").exists());

    let intent = |employee: &str, amount: &str| {
        let output = Command::new(BIN)
            .args([
                "uia-intent",
                fixture.0.to_str().unwrap(),
                store,
                employee,
                amount,
            ])
            .env("LENSWEFT_UIA_TIMING", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        for stage in [
            "journal_preflight",
            "journal_prepare",
            "journal_commit",
            "journal_receipt",
            "journal_close",
        ] {
            let mut lines = stderr
                .lines()
                .filter_map(|line| line.strip_prefix(&format!("timing {stage} ")));
            assert_eq!(lines.next(), Some("started"));
            assert!(lines.next().unwrap().parse::<u64>().is_ok());
            assert!(lines.next().is_none());
        }
        let receipt = String::from_utf8(output.stdout).unwrap().trim().to_owned();
        assert_eq!(receipt.len(), 32);
        receipt
    };
    // Insert out of lexical order to check the last durable ordinal tracks dispatch order.
    let first = intent("000003", "1004.11");
    let second = intent("000002", "1002.70");
    intent("000001", "1001.37");
    let matching = json!({"EmployeeId":"000003","Amount":"1004.11","Receipt":first});
    let different = json!({"EmployeeId":"000002","Amount":"1002.7","Receipt":second});
    fs::write(&records, format!("{matching}\n{different}\n")).unwrap();
    assert_eq!(
        inspect(),
        json!({
            "status":"observed", "last_durable_intent":{"ordinal":3, "certainty":"intent"},
            "intents":3, "rows":2, "verified":1, "duplicates":0, "unexpected_rows":0,
            "attention_by_reason":{"absent":1,"payload_mismatch":1}
        })
    );
    let db = Connection::open_with_flags(
        fixture.0.join("uia.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let unchanged: i64 = db.query_row(
        "SELECT count(*) FROM uia_save WHERE certainty='intent' AND reason IS NULL AND last_verified_row IS NULL",
        [],
        |row| row.get(0),
    ).unwrap();
    assert_eq!(unchanged, 3);
}

#[test]
fn review_torn_tail_preserves_distinction_from_unavailable_target() {
    let fixture = Fixture::new();
    let store = fixture.0.join("store");
    fs::create_dir(&store).unwrap();
    fs::write(store.join("store.id"), "0123456789abcdef0123456789abcdef").unwrap();
    fs::write(store.join("lensweft-qa.lock"), "").unwrap();
    let records = store.join("lensweft-qa-records.jsonl");
    fs::write(&records, "").unwrap();
    let path = store.to_str().unwrap();
    let grant = fixture.cli("uia-intent", &[path, "E1", "1"]);
    assert!(grant.status.success(), "{grant:?}");
    let receipt = String::from_utf8(grant.stdout).unwrap();
    let complete = serde_json::json!({"EmployeeId":"E1","Amount":"1","Receipt":receipt.trim()});
    let prefix = format!("{complete}\n");
    for (suffix, reason) in [
        (b"{\"EmployeeId\":".as_slice(), "unterminated_row"),
        (b"{\"EmployeeId\":\"\xe2\x82", "unterminated_row"),
        (prefix.trim_end().as_bytes(), "unterminated_row"),
        (b"{}\n", "malformed_row"),
        (b"\xff\n", "malformed_row"),
        (format!("broken\n{prefix}").as_bytes(), "malformed_row"),
    ] {
        let bytes = [prefix.as_bytes(), suffix].concat();
        fs::write(&records, &bytes).unwrap();
        for command in ["uia-evidence", "uia-recover"] {
            let output = fixture.cli(command, &[path]);
            assert_eq!(
                output.status.code(),
                Some(if command == "uia-recover" { 2 } else { 0 })
            );
            let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(
                report["partial"],
                serde_json::json!({
                    "readable_rows": 1, "damaged_from": prefix.len(), "reason": reason
                })
            );
            assert!(report["rows"].is_null());
            assert_eq!(report["verified"], 0);
            if command == "uia-recover" {
                assert_eq!(report["attention"][0]["reason"], "partial_target");
            } else {
                assert_eq!(report["attention_by_reason"]["partial_target"], 1);
            }
        }
        assert!(!fixture
            .cli("uia-intent", &[path, "E2", "1"])
            .status
            .success());
        assert_eq!(fs::read(&records).unwrap(), bytes);
    }

    // Two readable rows already prove a duplicate, even with an unreadable suffix.
    fs::write(&records, format!("{prefix}{prefix}{{")).unwrap();
    let result = fixture.cli("uia-recover", &[path]);
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["duplicates"], 1);
    assert_eq!(report["attention"][0]["reason"], "duplicate_key");
    fs::write(&records, prefix).unwrap();
    let result = fixture.cli("uia-recover", &[path]);
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["attention"][0]["reason"], "previous_duplicate");
}

#[test]
fn partial_history_requires_append_continuity_before_verification() {
    use serde_json::{json, Value};
    for truncate in [true, false] {
        let fixture = Fixture::new();
        let store = fixture.0.join("store");
        fs::create_dir(&store).unwrap();
        fs::write(store.join("store.id"), "0123456789abcdef0123456789abcdef").unwrap();
        fs::write(store.join("lensweft-qa.lock"), "").unwrap();
        let records = store.join("lensweft-qa-records.jsonl");
        fs::write(&records, "").unwrap();
        let path = store.to_str().unwrap();
        let grant = fixture.cli("uia-intent", &[path, "E1", "1"]);
        assert!(grant.status.success());
        let receipt = String::from_utf8(grant.stdout).unwrap();
        let row = json!({"EmployeeId":"E1","Amount":"1","Receipt":receipt.trim()}).to_string();
        let torn = if truncate {
            format!("{row}\n{{")
        } else {
            row.clone()
        };
        fs::write(&records, torn).unwrap();
        assert_eq!(fixture.cli("uia-recover", &[path]).status.code(), Some(2));
        if !truncate {
            // Model the original PR schema and prove a valid append still
            // verifies when its existing partial history is migrated.
            let db = Connection::open(fixture.0.join("uia.sqlite3")).unwrap();
            db.execute_batch(
                "DROP TRIGGER uia_partial_require_protected_binding;
                 UPDATE uia_save SET store_id=substr(store_id,length('partial:')+1);",
            )
            .unwrap();
        }
        fs::write(&records, format!("{row}\n")).unwrap();
        let result = fixture.cli("uia-recover", &[path]);
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        if truncate {
            assert_eq!(result.status.code(), Some(2));
            assert_eq!(report["verified"], 0);
            assert_eq!(report["attention"][0]["reason"], "partial_history_changed");
            assert!(!fixture
                .cli("uia-intent", &[path, "E2", "1"])
                .status
                .success());
        } else {
            assert!(result.status.success());
            assert_eq!(report["verified"], 1);
            let grant = fixture.cli("uia-intent", &[path, "E2", "1"]);
            assert!(grant.status.success(), "{grant:?}");
        }
    }
}

#[test]
#[ignore = "requires LENSWEFT_BASELINE_UIA_BIN built from fa71d33"]
fn baseline_binary_cannot_verify_truncated_partial_history() {
    use serde_json::{json, Value};

    let baseline = std::env::var_os("LENSWEFT_BASELINE_UIA_BIN").expect("baseline executable");
    for migrate in [false, true] {
        let fixture = Fixture::new();
        let register_store = |name: &str, employee: &str| {
            let store = fixture.0.join(name);
            fs::create_dir(&store).unwrap();
            fs::write(store.join("store.id"), "0123456789abcdef0123456789abcdef").unwrap();
            fs::write(store.join("lensweft-qa.lock"), "").unwrap();
            let records = store.join("lensweft-qa-records.jsonl");
            fs::write(&records, "").unwrap();
            let grant = Command::new(&baseline)
                .arg("uia-intent")
                .arg(&fixture.0)
                .arg(&store)
                .args([employee, "1"])
                .output()
                .unwrap();
            assert!(grant.status.success(), "{grant:?}");
            let receipt = String::from_utf8(grant.stdout).unwrap();
            let row = json!({"EmployeeId":employee,"Amount":"1","Receipt":receipt.trim()});
            (store, records, format!("{row}\n"))
        };
        let (store, records, row) = register_store("store", "E1");
        let unrelated = migrate.then(|| {
            let (store, records, row) = register_store("unrelated", "E2");
            fs::write(records, row).unwrap();
            store
        });
        let intents = if unrelated.is_some() { 2 } else { 1 };
        let old_cli = |command: &str, path: &std::path::Path, expected: i32| -> Value {
            let output = Command::new(&baseline)
                .arg(command)
                .arg(&fixture.0)
                .arg(path)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(expected), "{output:?}");
            serde_json::from_slice(&output.stdout).unwrap()
        };
        // Negative control. The baseline independently verifies this receipt
        // against the same store before any partial observation.
        assert_eq!(old_cli("uia-evidence", &store, 0)["verified"], 0);
        fs::write(&records, &row).unwrap();
        assert_eq!(
            old_cli("uia-recover", &store, if migrate { 2 } else { 0 })["verified"],
            1
        );

        let torn = [row.as_bytes(), b"{\"EmployeeId\":\"\xe2\x82"].concat();
        fs::write(&records, &torn).unwrap();
        let path = store.to_str().unwrap();
        assert_eq!(fixture.cli("uia-recover", &[path]).status.code(), Some(2));
        assert_eq!(fs::read(&records).unwrap(), torn);

        let db = Connection::open(fixture.0.join("uia.sqlite3")).unwrap();
        if migrate {
            // Recreate the binding and schema produced by the earlier PR head.
            // The partial hash, intent ordinal, receipt and verification evidence stay intact.
            db.execute_batch(
                "DROP TRIGGER uia_partial_require_protected_binding;
                 UPDATE uia_save SET store_id=substr(store_id,length('partial:')+1) WHERE employee='E1';",
            )
            .unwrap();
            fs::write(&records, &row).unwrap();
            assert_eq!(old_cli("uia-evidence", &store, 0)["verified"], 1);
            assert_eq!(fixture.cli("uia-recover", &[path]).status.code(), Some(2));
        }

        fs::write(&records, &row).unwrap();
        let data_version = || -> i64 {
            db.query_row("PRAGMA data_version", [], |r| r.get(0))
                .unwrap()
        };
        let before = data_version();
        let evidence = old_cli("uia-evidence", &store, 0);
        assert_eq!(data_version(), before);
        assert_eq!(evidence["status"], "observed");
        if !migrate {
            assert_eq!(evidence["last_durable_intent"]["certainty"], "uncertain");
        }
        assert_eq!(evidence["verified"], 0);
        assert_eq!(evidence["attention_by_reason"]["wrong_store"], intents);
        let old_report = old_cli("uia-recover", &store, 2);
        assert_eq!(old_report["verified"], 0);
        assert_eq!(old_report["attention"][0]["reason"], "wrong_store");
        let old_admission = Command::new(&baseline)
            .arg("uia-intent")
            .arg(&fixture.0)
            .arg(&store)
            .args(["E3", "1"])
            .output()
            .unwrap();
        assert!(!old_admission.status.success(), "{old_admission:?}");
        assert!(old_admission.stdout.is_empty());
        let saved: (i64, String, Option<i64>, i64) = db
            .query_row(
                "SELECT rowid, certainty, last_verified_row, duplicate_seen
                 FROM uia_save WHERE employee='E1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(saved, (1, "uncertain".into(), Some(1), 0));
        let result = fixture.cli("uia-recover", &[path]);
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["attention"][0]["reason"], "partial_history_changed");
        assert_eq!(fs::read(&records).unwrap(), row.as_bytes());
        if let Some(unrelated) = unrelated {
            assert_eq!(old_cli("uia-evidence", &unrelated, 0)["verified"], 1);
        }
    }
}
