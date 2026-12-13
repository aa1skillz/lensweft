// Durable one-use native dispatch grants (ADR G2-FOUNDATION A and C).
use rusqlite::Connection;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{self, Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_lensweft-journal");
const REFUSED: Option<i32> = Some(3);

struct Lab {
    root: PathBuf,
    store: PathBuf,
}

impl Lab {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("lensweft-grant-{}-{id}", process::id()));
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create fixture directory: {err}"),
            }
        };
        let store = root.join("store");
        fs::create_dir(&store).unwrap();
        fs::write(store.join("store.id"), "0123456789abcdef0123456789abcdef").unwrap();
        fs::write(store.join("lensweft-qa.lock"), "").unwrap();
        fs::write(store.join("lensweft-qa-records.jsonl"), "").unwrap();
        Self { root, store }
    }

    fn command(&self, command: &str, extra: &[&str]) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.arg(command).arg(&self.root).args(extra);
        cmd
    }

    fn cli(&self, command: &str, extra: &[&str]) -> Output {
        self.command(command, extra).output().unwrap()
    }

    fn spawn(&self, command: &str, extra: &[&str]) -> Child {
        self.command(command, extra)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn store(&self) -> &str {
        self.store.to_str().unwrap()
    }

    fn intent(&self, employee: &str, amount: &str) -> String {
        let output = self.cli(
            "uia-intent",
            &[self.store(), employee, amount, "--durable-grant"],
        );
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn redeem(&self, receipt: &str, employee: &str, amount: &str) -> Option<i32> {
        self.cli("uia-redeem", &[receipt, employee, amount])
            .status
            .code()
    }

    fn recover(&self) -> (Option<i32>, serde_json::Value) {
        let output = self.cli("uia-recover", &[self.store()]);
        let report = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), report)
    }

    fn recover_absent(&self) {
        let (code, report) = self.recover();
        assert_eq!(code, Some(2), "{report}");
        assert_eq!(report["attention"][0]["reason"], "absent", "{report}");
    }

    fn retry(&self, employee: &str) -> Output {
        self.cli(
            "uia-retry",
            &[self.store(), employee, "cris", "operator saw no save"],
        )
    }

    fn successor(&self, employee: &str) -> String {
        let output = self.retry(employee);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn refused(&self, employee: &str, reason: &str) {
        let output = self.retry(employee);
        assert_eq!(output.status.code(), REFUSED, "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.ends_with(&format!("retry refused: {reason}\n")),
            "{stderr}"
        );
    }

    fn append_row(&self, employee: &str, amount: &str, receipt: &str) {
        use std::io::Write;
        let row = serde_json::json!({"EmployeeId": employee, "Amount": amount, "Receipt": receipt});
        let mut log = fs::OpenOptions::new()
            .append(true)
            .open(self.store.join("lensweft-qa-records.jsonl"))
            .unwrap();
        writeln!(log, "{row}").unwrap();
    }

    fn journal(&self) -> Connection {
        Connection::open(self.root.join("uia.sqlite3")).unwrap()
    }

    fn grants(&self) -> Vec<(i64, bool, bool)> {
        let db = self.journal();
        let mut query = db
            .prepare(
                "SELECT generation, redeemed_at IS NOT NULL, fenced_at IS NOT NULL
                 FROM uia_grant ORDER BY generation",
            )
            .unwrap();
        query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn redeem_spends_the_grant_once_and_only_for_its_own_request() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "10.00");
    assert_eq!(lab.grants(), [(1, false, false)]);
    assert_eq!(lab.redeem(&receipt, "E1", "10.0"), REFUSED);
    assert_eq!(lab.redeem(&receipt, "E2", "10.00"), REFUSED);
    assert_eq!(lab.redeem("00", "E1", "10.00"), REFUSED);
    assert_eq!(lab.grants(), [(1, false, false)]);
    assert_eq!(lab.redeem(&receipt, "E1", "10.00"), Some(0));
    assert_eq!(lab.grants(), [(1, true, false)]);
    assert_eq!(lab.redeem(&receipt, "E1", "10.00"), REFUSED);

    // The worker reports nothing back; recovery verifies the row as before.
    lab.append_row("E1", "10.00", &receipt);
    let (code, report) = lab.recover();
    assert_eq!(
        (code, &report["verified"]),
        (Some(0), &1.into()),
        "{report}"
    );
    lab.refused("E1", "grant_redeemed");
}

#[test]
fn legacy_intent_has_no_grant_and_never_retries() {
    let lab = Lab::new();
    let legacy = lab.cli("uia-intent", &[lab.store(), "E1", "1"]);
    assert!(legacy.status.success(), "{legacy:?}");
    let receipt = String::from_utf8(legacy.stdout).unwrap();
    assert_eq!(lab.redeem(receipt.trim(), "E1", "1"), REFUSED);
    lab.recover_absent();
    lab.refused("E1", "no_durable_grant");

    // A durable intent in the same journal leaves the legacy one ungranted.
    lab.intent("E2", "2");
    assert_eq!(lab.redeem(receipt.trim(), "E1", "1"), REFUSED);
    lab.recover();
    lab.refused("E1", "no_durable_grant");
    lab.refused("E9", "unknown_operation");

    let flag = lab.cli("uia-intent", &[lab.store(), "E3", "3", "--grant"]);
    assert_eq!(flag.status.code(), Some(1), "{flag:?}");
    let db = lab.journal();
    let e3: i64 = db
        .query_row(
            "SELECT count(*) FROM uia_save WHERE employee='E3'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(e3, 0);
}

#[test]
fn an_unredeemed_grant_with_fresh_absent_evidence_gets_one_successor() {
    let lab = Lab::new();
    let first = lab.intent("E1", "7");
    // Recovery has not classified the operation yet.
    lab.refused("E1", "requires_absent_reconciliation");
    lab.recover_absent();
    // Recovery fences the outstanding grant: a late worker cannot redeem it.
    assert_eq!(lab.redeem(&first, "E1", "7"), REFUSED);

    // The fixture still owns its store, so the target cannot be re-read.
    let lock = File::open(lab.store.join("lensweft-qa.lock")).unwrap();
    lock.try_lock().unwrap();
    lab.refused("E1", "target_unavailable");
    drop(lock);

    let second = lab.successor("E1");
    assert_ne!(first, second);
    assert_eq!(lab.grants(), [(1, false, true), (2, false, false)]);
    lab.refused("E1", "successor_exists");
    // The rebound intent still owns the employee: no fresh intent either.
    let fresh = lab.cli("uia-intent", &[lab.store(), "E1", "7", "--durable-grant"]);
    assert_eq!(fresh.status.code(), Some(1), "{fresh:?}");
    assert_eq!(lab.redeem(&first, "E1", "7"), REFUSED);
    assert_eq!(lab.redeem(&second, "E1", "7"), Some(0));
    assert_eq!(lab.grants(), [(1, false, true), (2, true, false)]);
    lab.append_row("E1", "7", &second);
    for _ in 0..2 {
        let (code, report) = lab.recover();
        assert_eq!(code, Some(0), "{report}");
        assert_eq!(report["verified"], 1);
        assert_eq!(report["attention"], serde_json::json!([]));
    }
    lab.refused("E1", "successor_exists");

    let db = lab.journal();
    let audit: (String, String, String, String, String, String) = db
        .query_row(
            "SELECT actor, prior_state, decision, prior_receipt, successor_receipt, reason
             FROM uia_resolution WHERE employee='E1' AND generation=1",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        audit,
        (
            "cris".into(),
            "uncertain:absent".into(),
            "retry_unspent".into(),
            first,
            second,
            "operator saw no save".into()
        )
    );
}

#[test]
fn a_redeemed_grant_never_authorizes_a_successor() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "1");
    assert_eq!(lab.redeem(&receipt, "E1", "1"), Some(0));
    // The worker may have mutated the form and lost its Save: unknown.
    lab.recover_absent();
    lab.refused("E1", "grant_redeemed");
    assert_eq!(lab.grants(), [(1, true, false)]);
}

#[test]
fn fresh_target_evidence_must_still_show_no_effect() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "1");
    lab.recover_absent();
    // A row appeared after the absent classification.
    lab.append_row("E1", "1", &receipt);
    lab.refused("E1", "target_row_present");

    let lab = Lab::new();
    lab.intent("E1", "1");
    lab.recover_absent();
    fs::write(
        lab.store.join("store.id"),
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    )
    .unwrap();
    lab.refused("E1", "wrong_store");

    let lab = Lab::new();
    lab.intent("E1", "1");
    lab.recover_absent();
    fs::write(
        lab.store.join("lensweft-qa-records.jsonl"),
        "{\"EmployeeId\":",
    )
    .unwrap();
    lab.refused("E1", "partial_target");
    // Recovery keeps the partial history and the binding stays protected.
    let (code, _) = lab.recover();
    assert_eq!(code, Some(2));
    fs::write(lab.store.join("lensweft-qa-records.jsonl"), "").unwrap();
    lab.recover();
    lab.refused("E1", "partial_history");
    assert_eq!(lab.grants(), [(1, false, false)]);
}

#[test]
fn a_late_first_generation_effect_after_retry_stays_in_attention() {
    let lab = Lab::new();
    let first = lab.intent("E1", "1");
    lab.recover_absent();
    let second = lab.successor("E1");
    lab.append_row("E1", "1", &first);
    let (code, report) = lab.recover();
    assert_eq!(code, Some(2), "{report}");
    assert_eq!(report["attention"][0]["reason"], "receipt_mismatch");
    // The successor cannot run either: its intent is no longer outstanding.
    assert_eq!(lab.redeem(&second, "E1", "1"), REFUSED);
    lab.append_row("E1", "1", &second);
    let (code, report) = lab.recover();
    assert_eq!(code, Some(2), "{report}");
    assert_eq!(report["attention"][0]["reason"], "duplicate_key");
}

#[test]
fn redeem_and_reconciliation_race_has_exactly_one_winner() {
    for _ in 0..25 {
        let lab = Lab::new();
        let receipt = lab.intent("E1", "1");
        let redeem = lab.spawn("uia-redeem", &[&receipt, "E1", "1"]);
        let recover = lab.spawn("uia-recover", &[lab.store()]);
        let redeemed = redeem.wait_with_output().unwrap();
        let recovered = recover.wait_with_output().unwrap();
        assert_eq!(recovered.status.code(), Some(2), "{recovered:?}");
        let retried = lab.retry("E1");
        let redeemed = match redeemed.status.code() {
            Some(0) => true,
            Some(3) => false,
            _ => panic!("{redeemed:?}"),
        };
        let successor = match retried.status.code() {
            Some(0) => true,
            Some(3) => false,
            _ => panic!("{retried:?}"),
        };
        assert!(redeemed != successor, "{redeemed} {retried:?}");
        assert_eq!(
            lab.grants().len(),
            if successor { 2 } else { 1 },
            "{:?}",
            lab.grants()
        );
    }
}

#[test]
fn concurrent_resolvers_authorize_one_successor() {
    for _ in 0..10 {
        let lab = Lab::new();
        lab.intent("E1", "1");
        lab.recover_absent();
        let resolvers: Vec<_> = (0..4)
            .map(|_| lab.spawn("uia-retry", &[lab.store(), "E1", "cris", "retry"]))
            .collect();
        let codes: Vec<_> = resolvers
            .into_iter()
            .map(|child| child.wait_with_output().unwrap().status.code())
            .collect();
        assert_eq!(
            codes.iter().filter(|c| **c == Some(0)).count(),
            1,
            "{codes:?}"
        );
        assert_eq!(
            codes.iter().filter(|c| **c == REFUSED).count(),
            3,
            "{codes:?}"
        );
        assert_eq!(lab.grants(), [(1, false, true), (2, false, false)]);
    }
}

#[test]
fn grant_history_and_audit_cannot_be_rewritten() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "1");
    assert_eq!(lab.redeem(&receipt, "E1", "1"), Some(0));
    let db = lab.journal();
    for sql in [
        "UPDATE uia_grant SET redeemed_at=NULL",
        "UPDATE uia_grant SET fenced_at='x'",
        "UPDATE uia_grant SET amount='2'",
        "UPDATE uia_grant SET generation=2",
        "DELETE FROM uia_grant",
    ] {
        assert!(db.execute(sql, []).is_err(), "{sql}");
    }
    drop(db);

    let lab = Lab::new();
    lab.intent("E1", "1");
    lab.recover_absent();
    lab.successor("E1");
    let db = lab.journal();
    for sql in [
        "UPDATE uia_grant SET fenced_at=NULL WHERE generation=1",
        "UPDATE uia_resolution SET actor='someone else'",
        "DELETE FROM uia_resolution",
    ] {
        assert!(db.execute(sql, []).is_err(), "{sql}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_crash_around_the_successor_commit_never_yields_two_successors() {
    let fault = |lab: &Lab, point: &str| {
        let output = lab
            .command("uia-retry", &[lab.store(), "E1", "cris", "retry"])
            .env("LENSWEFT_UIA_FAULT", point)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(57), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
    };
    let lab = Lab::new();
    let first = lab.intent("E1", "1");
    lab.recover_absent();
    fault(&lab, "retry-before-commit");
    assert_eq!(lab.grants(), [(1, false, false)]);
    let second = lab.successor("E1");
    assert_ne!(first, second);

    let lab = Lab::new();
    lab.intent("E1", "1");
    lab.recover_absent();
    fault(&lab, "retry-after-commit");
    assert_eq!(lab.grants(), [(1, false, true), (2, false, false)]);
    lab.refused("E1", "successor_exists");
    let successor: String = lab
        .journal()
        .query_row(
            "SELECT receipt FROM uia_grant WHERE generation=2",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(lab.redeem(&successor, "E1", "1"), Some(0));

    let lab = Lab::new();
    let receipt = lab.intent("E1", "1");
    let crashed = lab
        .command("uia-redeem", &[&receipt, "E1", "1"])
        .env("LENSWEFT_UIA_FAULT", "redeem-before-commit")
        .output()
        .unwrap();
    assert_eq!(crashed.status.code(), Some(57), "{crashed:?}");
    assert_eq!(lab.grants(), [(1, false, false)]);
    assert_eq!(lab.redeem(&receipt, "E1", "1"), Some(0));
}

// Copy every file of the journal (main database and any WAL sidecars) as a
// backup tool would, into a new file in `to`.
fn copy_journal(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if name.starts_with("uia.sqlite3") {
            fs::copy(&path, to.join(name)).unwrap();
        }
    }
}

#[test]
fn a_copied_journal_cannot_redeem_or_authorize_the_same_grant() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    let copy = lab.root.join("copy");
    copy_journal(&lab.root, &copy);
    let at = |command: &str, extra: &[&str]| {
        Command::new(BIN)
            .arg(command)
            .arg(&copy)
            .args(extra)
            .output()
            .unwrap()
    };

    // Each copy holds the same unredeemed generation-1 grant. Only the journal
    // the intent was committed in may spend it.
    let spent = at("uia-redeem", &[&receipt, "E1", "5"]);
    assert_eq!(spent.status.code(), REFUSED, "{spent:?}");
    assert_eq!(lab.redeem(&receipt, "E1", "5"), Some(0));

    // The copy is quarantined durably: no redeem, no successor, no new grant.
    let again = at("uia-redeem", &[&receipt, "E1", "5"]);
    assert_eq!(again.status.code(), REFUSED, "{again:?}");
    let retry = at("uia-retry", &[lab.store(), "E1", "cris", "copied journal"]);
    assert_eq!(retry.status.code(), REFUSED, "{retry:?}");
    assert!(
        String::from_utf8_lossy(&retry.stderr).ends_with("retry refused: journal_quarantined\n")
    );
    let fresh = at("uia-intent", &[lab.store(), "E2", "6", "--durable-grant"]);
    assert_eq!(fresh.status.code(), Some(1), "{fresh:?}");
    // Read-only recovery of the copy still works and reports the target.
    let report = at("uia-recover", &[lab.store()]);
    assert_eq!(report.status.code(), Some(2), "{report:?}");
}

#[test]
fn a_restored_journal_cannot_spend_or_retry_a_grant_it_lost_track_of() {
    // Rename keeps the backup's own file; delete-then-copy lets Unix reuse the
    // live journal's inode number for the restored bytes.
    for rename in [true, false] {
        let lab = Lab::new();
        let receipt = lab.intent("E1", "5");
        let backup = lab.root.join("backup");
        copy_journal(&lab.root, &backup);
        assert_eq!(lab.redeem(&receipt, "E1", "5"), Some(0));

        // Restore the pre-redeem backup in place of the live journal. The
        // restored bytes say the grant was never spent; it was.
        for entry in fs::read_dir(&lab.root).unwrap() {
            let path = entry.unwrap().path();
            if path
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("uia.sqlite3")
            {
                fs::remove_file(path).unwrap();
            }
        }
        for entry in fs::read_dir(&backup).unwrap() {
            let path = entry.unwrap().path();
            let to = lab.root.join(path.file_name().unwrap());
            if rename {
                fs::rename(&path, to).unwrap();
            } else {
                fs::copy(&path, to).unwrap();
            }
        }

        assert_eq!(lab.redeem(&receipt, "E1", "5"), REFUSED, "rename={rename}");
        lab.recover_absent();
        lab.refused("E1", "journal_quarantined");
        assert_eq!(lab.redeem(&receipt, "E1", "5"), REFUSED);
    }
}

#[test]
fn grants_without_a_bound_journal_identity_fail_closed() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    // Reproduce the schema an earlier build wrote: grants, no identity.
    lab.journal()
        .execute_batch(
            "DROP TRIGGER uia_journal_identity_permanent;
             DROP TRIGGER uia_journal_identity_fixed;
             DROP TRIGGER uia_journal_quarantine_permanent;
             DROP TRIGGER uia_journal_quarantine_fixed;
             DROP TABLE uia_journal_identity;
             DROP TABLE uia_journal_quarantine;",
        )
        .unwrap();
    assert_eq!(lab.redeem(&receipt, "E1", "5"), REFUSED);
    lab.recover_absent();
    lab.refused("E1", "journal_quarantined");
    // A later intent cannot bind an identity over grants minted before it.
    let fresh = lab.cli("uia-intent", &[lab.store(), "E2", "6", "--durable-grant"]);
    assert_eq!(fresh.status.code(), Some(1), "{fresh:?}");
    assert_eq!(lab.redeem(&receipt, "E1", "5"), REFUSED);
}

#[test]
fn journal_identity_and_quarantine_cannot_be_rewritten() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    let db = lab.journal();
    for statement in [
        "UPDATE uia_journal_identity SET file_id='other'",
        "DELETE FROM uia_journal_identity",
    ] {
        assert!(db.execute(statement, []).is_err(), "{statement}");
    }
    let copy = lab.root.join("copy");
    copy_journal(&lab.root, &copy);
    let spent = Command::new(BIN)
        .args(["uia-redeem".as_ref(), copy.as_os_str()])
        .args([receipt.as_str(), "E1", "5"])
        .output()
        .unwrap();
    assert_eq!(spent.status.code(), REFUSED, "{spent:?}");
    let quarantined = Connection::open(copy.join("uia.sqlite3")).unwrap();
    for statement in [
        "UPDATE uia_journal_quarantine SET observed_file_id='x'",
        "DELETE FROM uia_journal_quarantine",
    ] {
        assert!(quarantined.execute(statement, []).is_err(), "{statement}");
    }
}

// A build that predates the identity check (27ea3e9 and earlier) talks to the
// journal through plain SQLite. Simulate it: no lensweft functions registered.
#[test]
fn a_build_without_the_identity_check_cannot_write_grants_or_audit() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    let older = lab.journal();
    let refused = |sql: &str| {
        let err = older.execute_batch(sql).unwrap_err().to_string();
        assert!(err.contains("lensweft_journal_verified"), "{sql}: {err}");
    };
    refused(&format!(
        "UPDATE uia_grant SET redeemed_at='now' WHERE receipt='{receipt}'"
    ));
    refused("UPDATE uia_grant SET fenced_at='now' WHERE generation=1");
    refused(
        "INSERT INTO uia_grant(receipt, employee, generation, amount, store_id)
         SELECT 'R2', employee, 2, amount, store_id FROM uia_grant",
    );
    refused(
        "INSERT INTO uia_resolution(employee, generation, actor, prior_state, decision,
            prior_receipt, successor_receipt, evidence, reason)
         VALUES ('E1', 1, 'a', 'absent', 'retry_unspent', 'x', 'y', 'e', 'r')",
    );
    // Recovery and audit stay readable and the save ledger stays writable.
    older
        .execute("UPDATE uia_save SET reason=reason WHERE employee='E1'", [])
        .unwrap();
    assert_eq!(lab.grants(), [(1, false, false)]);
    drop(older);
    assert_eq!(lab.redeem(&receipt, "E1", "5"), Some(0));
}

#[test]
#[ignore = "requires LENSWEFT_GRANT_BASELINE_BIN built from 27ea3e9"]
fn an_older_build_cannot_redeem_or_retry_in_a_bound_journal() {
    let baseline = std::env::var_os("LENSWEFT_GRANT_BASELINE_BIN").expect("baseline executable");
    let older = |lab: &Lab, command: &str, extra: &[&str]| {
        Command::new(&baseline)
            .arg(command)
            .arg(&lab.root)
            .args(extra)
            .output()
            .unwrap()
    };

    // A copy this build quarantined.
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    let copy = Lab::new();
    copy_journal(&lab.root, &copy.root);
    assert_eq!(copy.redeem(&receipt, "E1", "5"), REFUSED);
    let spent = older(&copy, "uia-redeem", &[&receipt, "E1", "5"]);
    assert!(!spent.status.success(), "{spent:?}");
    assert_eq!(lab.redeem(&receipt, "E1", "5"), Some(0));

    // A pre-redeem backup restored in place, before this build touched it.
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    let backup = lab.root.join("backup");
    copy_journal(&lab.root, &backup);
    assert_eq!(lab.redeem(&receipt, "E1", "5"), Some(0));
    for entry in fs::read_dir(&lab.root).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("uia.sqlite3")
        {
            fs::remove_file(path).unwrap();
        }
    }
    for entry in fs::read_dir(&backup).unwrap() {
        let path = entry.unwrap().path();
        fs::rename(&path, lab.root.join(path.file_name().unwrap())).unwrap();
    }
    let recovered = older(&lab, "uia-recover", &[lab.store()]);
    assert_eq!(recovered.status.code(), Some(2), "{recovered:?}");
    let spent = older(&lab, "uia-redeem", &[&receipt, "E1", "5"]);
    assert!(!spent.status.success(), "{spent:?}");
    let retried = older(
        &lab,
        "uia-retry",
        &[lab.store(), "E1", "cris", "operator saw no save"],
    );
    assert!(!retried.status.success(), "{retried:?}");
    assert_eq!(lab.grants(), [(1, false, false)]);
    let minted = older(
        &lab,
        "uia-intent",
        &[lab.store(), "E2", "5", "--durable-grant"],
    );
    assert!(!minted.status.success(), "{minted:?}");

    // A journal from the build before the guards, whose first access by this
    // build was a refused retry, rolled back to the older build.
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    strip_guards(&lab);
    assert_eq!(lab.retry("E1").status.code(), REFUSED);
    let spent = older(&lab, "uia-redeem", &[&receipt, "E1", "5"]);
    assert!(!spent.status.success(), "{spent:?}");
    let recovered = older(&lab, "uia-recover", &[lab.store()]);
    assert_eq!(recovered.status.code(), Some(2), "{recovered:?}");
    let retried = older(&lab, "uia-retry", &[lab.store(), "E1", "cris", "rollback"]);
    assert!(!retried.status.success(), "{retried:?}");
    assert_eq!(lab.grants(), [(1, false, false)]);
    assert_eq!(resolutions(&lab), 0);
}

#[test]
fn disabled_native_dispatch_refuses_grant_transitions_but_keeps_recovery() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    let disabled = |command: &str, extra: &[&str]| {
        lab.command(command, extra)
            .env("LENSWEFT_DISABLE_NATIVE_DISPATCH", "1")
            .output()
            .unwrap()
    };
    let minted = disabled("uia-intent", &[lab.store(), "E2", "5", "--durable-grant"]);
    assert!(!minted.status.success(), "{minted:?}");
    let spent = disabled("uia-redeem", &[&receipt, "E1", "5"]);
    assert_eq!(spent.status.code(), REFUSED, "{spent:?}");
    let recovered = disabled("uia-recover", &[lab.store()]);
    assert_eq!(recovered.status.code(), Some(2), "{recovered:?}");
    let retried = disabled(
        "uia-retry",
        &[lab.store(), "E1", "cris", "operator saw no save"],
    );
    assert_eq!(retried.status.code(), REFUSED, "{retried:?}");
    assert!(String::from_utf8(retried.stderr)
        .unwrap()
        .ends_with("retry refused: native_dispatch_disabled\n"));
    assert_eq!(lab.grants(), [(1, false, false)]);
    // Nothing was spent or fenced, so enabling dispatch again changes nothing.
    lab.recover_absent();
    lab.successor("E1");
}

#[test]
fn recovery_reports_whether_the_journal_is_quarantined() {
    let lab = Lab::new();
    lab.intent("E1", "5");
    let (_, report) = lab.recover();
    assert_eq!(report["journal_quarantined"], false, "{report}");
    let copy = Lab::new();
    copy_journal(&lab.root, &copy.root);
    let (code, report) = copy.recover();
    assert_eq!(code, Some(2), "{report}");
    assert_eq!(report["journal_quarantined"], true, "{report}");
    // The quarantine was recorded, not just observed.
    copy.refused("E1", "journal_quarantined");
    let legacy = Lab::new();
    let output = legacy.cli("uia-intent", &[legacy.store(), "E1", "5"]);
    assert!(output.status.success(), "{output:?}");
    let (_, report) = legacy.recover();
    assert_eq!(report["journal_quarantined"], false, "{report}");
}

// The journal an earlier build (fed3483) wrote: bound identity, no guards
// against builds that cannot verify it.
fn strip_guards(lab: &Lab) {
    lab.journal()
        .execute_batch(
            "DROP TRIGGER uia_grant_insert_verified;
             DROP TRIGGER uia_grant_update_verified;
             DROP TRIGGER uia_resolution_insert_verified;",
        )
        .unwrap();
    assert_eq!(guards(lab), 0);
}

fn guards(lab: &Lab) -> i64 {
    lab.journal()
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type='trigger' AND name LIKE '%_verified'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

// What a build without the identity check would do in this journal.
fn older_build_refused(lab: &Lab, receipt: &str) {
    let older = lab.journal();
    for sql in [
        format!("UPDATE uia_grant SET redeemed_at='now' WHERE receipt='{receipt}'"),
        "UPDATE uia_grant SET fenced_at='now' WHERE generation=1".to_owned(),
        "INSERT INTO uia_grant(receipt, employee, generation, amount, store_id)
         SELECT 'R2', employee, 2, amount, store_id FROM uia_grant"
            .to_owned(),
        "INSERT INTO uia_resolution(employee, generation, actor, prior_state, decision,
            prior_receipt, successor_receipt, evidence, reason)
         VALUES ('E1', 1, 'a', 'absent', 'retry_unspent', 'x', 'y', 'e', 'r')"
            .to_owned(),
    ] {
        let err = older.execute_batch(&sql).unwrap_err().to_string();
        assert!(err.contains("lensweft_journal_verified"), "{sql}: {err}");
    }
}

fn resolutions(lab: &Lab) -> i64 {
    lab.journal()
        .query_row("SELECT count(*) FROM uia_resolution", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn a_refused_first_access_still_installs_the_guards() {
    type Access = fn(&Lab, &str);
    let accesses: [(&str, Access); 6] = [
        ("retry before reconciliation", |lab, _| {
            let output = lab.retry("E1");
            assert_eq!(output.status.code(), REFUSED, "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("requires_absent_reconciliation")
            );
        }),
        ("retry of an unknown operation", |lab, _| {
            assert_eq!(lab.retry("E9").status.code(), REFUSED);
        }),
        ("redeem for another amount", |lab, receipt| {
            assert_eq!(lab.redeem(receipt, "E1", "999"), REFUSED);
        }),
        ("duplicate durable intent", |lab, _| {
            let output = lab.cli("uia-intent", &[lab.store(), "E1", "5", "--durable-grant"]);
            assert!(!output.status.success(), "{output:?}");
        }),
        ("duplicate legacy intent", |lab, _| {
            assert!(!lab
                .cli("uia-intent", &[lab.store(), "E1", "5"])
                .status
                .success());
        }),
        ("recovery", |lab, _| lab.recover_absent()),
    ];
    for (name, access) in accesses {
        let lab = Lab::new();
        let receipt = lab.intent("E1", "5");
        strip_guards(&lab);
        access(&lab, &receipt);
        assert_eq!(guards(&lab), 3, "{name}");
        // The guards committed alone: the refused operation changed nothing.
        assert_eq!(lab.grants(), [(1, false, false)], "{name}");
        assert_eq!(resolutions(&lab), 0, "{name}");
        older_build_refused(&lab, &receipt);
        // This build still recovers and authorizes the one successor.
        lab.recover_absent();
        lab.successor("E1");
        assert_eq!(
            lab.grants(),
            [(1, false, true), (2, false, false)],
            "{name}"
        );
    }
}

#[test]
fn a_crash_during_migration_leaves_the_journal_whole_and_retries_it() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    strip_guards(&lab);
    let first = lab
        .command("uia-redeem", &[&receipt, "E1", "5"])
        .env("LENSWEFT_UIA_FAULT", "migrate-before-commit")
        .output()
        .unwrap();
    if cfg!(debug_assertions) {
        assert_eq!(first.status.code(), Some(57), "{first:?}");
        assert_eq!(guards(&lab), 0);
        assert_eq!(lab.grants(), [(1, false, false)]);
        // The next access migrates and only then redeems.
        assert_eq!(lab.redeem(&receipt, "E1", "5"), Some(0));
    } else {
        // Release ignores the fault and redeems on the first access.
        assert_eq!(first.status.code(), Some(0), "{first:?}");
    }
    assert_eq!(guards(&lab), 3);
    assert_eq!(lab.grants(), [(1, true, false)]);
    assert_eq!(lab.redeem(&receipt, "E1", "5"), REFUSED);
    assert_eq!(guards(&lab), 3);
    assert_eq!(lab.grants(), [(1, true, false)]);
}

#[test]
fn concurrent_first_accesses_migrate_once_and_redeem_once() {
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    strip_guards(&lab);
    let racers: Vec<Child> = (0..6)
        .map(|i| match i % 3 {
            0 => lab.spawn("uia-redeem", &[&receipt, "E1", "5"]),
            1 => lab.spawn("uia-retry", &[lab.store(), "E1", "cris", "race"]),
            _ => lab.spawn("uia-recover", &[lab.store()]),
        })
        .collect();
    let codes: Vec<Option<i32>> = racers
        .into_iter()
        .map(|child| child.wait_with_output().unwrap().status.code())
        .collect();
    assert!(
        codes.iter().all(|code| matches!(code, Some(0 | 2 | 3))),
        "{codes:?}"
    );
    assert_eq!(guards(&lab), 3);
    // One redemption at most, never a successor for a redeemed grant.
    let grants = lab.grants();
    assert_eq!(grants.len(), 1 + resolutions(&lab) as usize, "{grants:?}");
    assert!(grants.iter().filter(|g| g.1).count() <= 1, "{grants:?}");
    older_build_refused(&lab, &receipt);
}

#[test]
fn migration_keeps_quarantine_audit_and_disabled_dispatch() {
    // A copy migrated by a refused retry stays quarantined, with its guards.
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    strip_guards(&lab);
    let copy = Lab::new();
    copy_journal(&lab.root, &copy.root);
    let output = copy.retry("E1");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("journal_quarantined"),
        "{output:?}"
    );
    assert_eq!(guards(&copy), 3);
    assert_eq!(copy.recover().1["journal_quarantined"], true);
    older_build_refused(&copy, &receipt);

    // Audit history written before the migration is kept and stays immutable.
    let lab = Lab::new();
    lab.intent("E1", "5");
    lab.recover_absent();
    lab.successor("E1");
    strip_guards(&lab);
    assert_eq!(lab.retry("E1").status.code(), REFUSED);
    assert_eq!(guards(&lab), 3);
    assert_eq!(resolutions(&lab), 1);
    assert_eq!(lab.grants(), [(1, false, true), (2, false, false)]);
    assert!(lab
        .journal()
        .execute("DELETE FROM uia_resolution", [])
        .is_err());

    // With native dispatch disabled, redeem and retry do not touch the
    // journal; recovery, which is still allowed, installs the guards.
    let lab = Lab::new();
    let receipt = lab.intent("E1", "5");
    strip_guards(&lab);
    let disabled = |command: &str, extra: &[&str]| {
        lab.command(command, extra)
            .env("LENSWEFT_DISABLE_NATIVE_DISPATCH", "1")
            .output()
            .unwrap()
    };
    assert_eq!(
        disabled("uia-redeem", &[&receipt, "E1", "5"]).status.code(),
        REFUSED
    );
    assert_eq!(guards(&lab), 0);
    assert_eq!(
        disabled("uia-recover", &[lab.store()]).status.code(),
        Some(2)
    );
    assert_eq!(guards(&lab), 3);
    assert_eq!(lab.grants(), [(1, false, false)]);
    older_build_refused(&lab, &receipt);
}
