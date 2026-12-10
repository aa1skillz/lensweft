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
    assert!(stdout.contains("SQLite 3.51.3\n"));
    assert!(stdout.contains(
        "source_id=2026-03-13 10:38:09 737ae4a34738ffa0c3ff7f9bb18df914dd1cad163f28fd6b6e114a344fe6d618"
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
