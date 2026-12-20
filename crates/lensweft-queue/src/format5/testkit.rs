//! Shared fixtures for the oracle, safety tests and the benchmark binary.

use super::*;
use crate::{enable_batch_admission, initialize, initialize_employee_target};

pub const REV: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub const PROF: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// Serializes tests that read or change the process environment. The lab switches are
/// process environment variables, and libtest runs the tests of one binary on several
/// threads, so every test in a file that sets an `F4D_*` variable holds this lock.
pub fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ENV.lock().unwrap_or_else(|e| e.into_inner())
}

/// Employee target with operation_id column, journal_mode DELETE (as Dot's probe).
pub fn make_target(path: &Path) -> String {
    make_target_with(path, std::env::var("F4D_OBS_JOURNAL").as_deref() == Ok("1"))
}

/// As `make_target`, with the lab target journal chosen explicitly (tests that
/// compare journal and no-journal runs must not inherit the suite profile).
pub fn make_target_with(path: &Path, journal: bool) -> String {
    let t = initialize_employee_target(path).expect("target");
    t.execute_batch(
        "PRAGMA journal_mode=delete; ALTER TABLE records ADD COLUMN operation_id TEXT;",
    )
    .expect("target columns");
    // Round 9 (D23): F4D_OBS_JOURNAL=1 runs every suite with the lab target journal,
    // so F4D_OBS=check cross-checks the incremental observation on every admission.
    if journal {
        super::obs::install_target_journal(&t).expect("target journal");
    }
    file_identity(path).expect("identity")
}

/// Production Format 4 queue (the oracle and the baseline).
pub fn make_format4(path: &Path) -> Connection {
    let mut q = Connection::open(path).expect("queue");
    initialize(&q).expect("initialize");
    enable_batch_admission(&mut q).expect("enable");
    q
}

pub struct OwnedBatch {
    pub queue: String,
    pub target_id: String,
    pub process: String,
    pub intent: String,
    pub period: String,
    pub source: [u8; 32],
    pub rows: Vec<(String, String, String, String)>,
}

impl OwnedBatch {
    pub fn new(
        queue: &str,
        target_id: &str,
        period: &str,
        rows: Vec<(String, String, String, String)>,
    ) -> Self {
        Self {
            queue: queue.into(),
            target_id: target_id.into(),
            process: "synthetic".into(),
            intent: "new".into(),
            period: period.into(),
            source: [7; 32],
            rows,
        }
    }
    pub fn with<R>(&self, f: impl FnOnce(&Batch<'_>) -> R) -> R {
        let binding = Binding {
            queue_id: &self.queue,
            workflow_id: "employee:v1",
            revision_hash: REV,
            profile_hash: PROF,
        };
        let rows: Vec<Employee<'_>> = self
            .rows
            .iter()
            .map(|r| Employee {
                id: &r.0,
                name: &r.1,
                start_month: &r.2,
                amount: &r.3,
            })
            .collect();
        let batch = Batch {
            binding: &binding,
            target_file_id: &self.target_id,
            process_id: &self.process,
            intent_id: &self.intent,
            period_id: &self.period,
            source_sha256: self.source,
            rows: &rows,
        };
        f(&batch)
    }
}

pub fn rows(prefix: &str, n: usize, amount: &str) -> Vec<(String, String, String, String)> {
    (1..=n)
        .map(|i| {
            (
                format!("{prefix}{i:08}"),
                "Synthetic".to_string(),
                "01/2026".to_string(),
                amount.to_string(),
            )
        })
        .collect()
}

/// Deterministic xorshift64*.
pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
}

/// Round 8 (D30) harness: a raw connection to the active store of `dir`. For an
/// archive store the key archive is attached read-write as `ka` and `k_all` defined,
/// so tamper tooling can reach archived keys (the product attaches it read-only).
pub fn raw_store(dir: &Path) -> Connection {
    let db = Connection::open(active_path(dir)).unwrap();
    if super::karch::on(&db).unwrap() && !super::karch::archive_path(dir).exists() {
        // R8 lazy file: no history yet, the product's empty stand-in.
        super::karch::attach(&db, dir).unwrap();
    } else if super::karch::on(&db).unwrap() {
        db.execute(
            "ATTACH DATABASE ?1 AS ka",
            [super::karch::archive_path(dir).display().to_string()],
        )
        .unwrap();
        db.execute_batch(super::karch::K_VIEW).unwrap();
    }
    db
}

/// Round 8 (D30) harness: copy the key archive (and its WAL, if any) of `from` into
/// `to` when the store has one. Test copies of a store must carry it, or the copy
/// fails closed with "key archive missing".
pub fn copy_archive(from: &Path, to: &Path) {
    let a = super::karch::archive_path(from);
    if !a.exists() {
        return;
    }
    let b = super::karch::archive_path(to);
    std::fs::copy(&a, &b).unwrap();
    let mut x = a.into_os_string();
    x.push("-wal");
    let mut y = b.into_os_string();
    y.push("-wal");
    if std::path::Path::new(&x).exists() {
        std::fs::copy(&x, &y).unwrap();
    }
}

/// Round 8 (D30) harness: run a carried-key tamper on both the active keys and, for
/// an archive store opened with `raw_store`, the archived keys. `sql` names
/// `d_batch_key` and uses only columns both tables have. `triggers` are the active
/// triggers to lift (as `forge::unlocked`); the archive's immutability trigger is
/// lifted and restored byte for byte. Returns the total row count changed.
pub fn tamper_keys(
    db: &Connection,
    triggers: &[&str],
    sql: &str,
    p: &[&dyn rusqlite::ToSql],
) -> usize {
    let mut n = forge::unlocked(db, triggers, |db| db.execute(sql, p).unwrap());
    if super::karch::on(db).unwrap() {
        let trig: String = db
            .query_row(
                "SELECT sql FROM ka.sqlite_schema WHERE type='trigger' AND name='k_batch_key_fixed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        db.execute_batch("DROP TRIGGER ka.k_batch_key_fixed")
            .unwrap();
        n += db
            .execute(&sql.replace("d_batch_key", "ka.k_batch_key"), p)
            .unwrap();
        db.execute_batch(&trig.replacen("CREATE TRIGGER ", "CREATE TRIGGER ka.", 1))
            .unwrap();
    }
    n
}

/// Round 2 (R2-A) tamper tooling. Models an attacker with write access to the queue
/// directory who knows every public algorithm but holds no attestation key, and who
/// restores the exact catalog (triggers) after each edit so the store still opens.
pub mod forge {
    use super::*;
    use sha2::Digest;

    /// Drop the named triggers, run `f`, then recreate them byte for byte.
    pub fn unlocked<R>(db: &Connection, triggers: &[&str], f: impl FnOnce(&Connection) -> R) -> R {
        let mut saved = Vec::new();
        for t in triggers {
            let sql: String = db
                .query_row(
                    "SELECT sql FROM sqlite_schema WHERE type='trigger' AND name=?1",
                    [t],
                    |r| r.get(0),
                )
                .expect("trigger");
            db.execute_batch(&format!("DROP TRIGGER {t}"))
                .expect("drop");
            saved.push(sql);
        }
        let out = f(db);
        for sql in saved {
            db.execute_batch(&sql).expect("restore trigger");
        }
        out
    }

    /// Recompute prev_head/head for the whole manifest with the public chain algorithm.
    pub fn rechain(db: &Connection) {
        let logical = logical_queue(db).unwrap();
        unlocked(db, &["d_segment_fixed"], |db| {
            let mut prev = vec![0u8; 32];
            for r in manifest(db).unwrap() {
                let head = chain_head_row(&logical, &prev, &r);
                db.execute(
                    "UPDATE d_segment SET prev_head=?2, head=?3 WHERE seq=?1",
                    params![r.seq, prev, head.to_vec()],
                )
                .unwrap();
                prev = head.to_vec();
            }
        });
    }

    /// Set a manifest row's commitment to what its current carried keys hash to.
    pub fn recommit(db: &Connection, seq: i64) -> [u8; 32] {
        let logical = logical_queue(db).unwrap();
        let kind: String = db
            .query_row("SELECT kind FROM d_segment WHERE seq=?1", [seq], |r| {
                r.get(0)
            })
            .unwrap();
        let mut keys = carried_keys(db, seq).unwrap();
        let c = keys_commitment(&logical, seq, &kind, &mut keys);
        unlocked(db, &["d_segment_fixed"], |db| {
            db.execute(
                "UPDATE d_segment SET keys_sha256=?2 WHERE seq=?1",
                params![seq, c.to_vec()],
            )
            .unwrap();
        });
        c
    }

    /// Rewrite one segment file: apply `edit` to a copy, set its header commitment to
    /// `header_keys`, then rename it to its new content name and update the manifest's
    /// sha/bytes (the caller re-chains).
    pub fn rewrite_segment(
        dir: &Path,
        db: &Connection,
        seq: i64,
        edit: impl FnOnce(&Connection),
        header_keys: impl FnOnce(&Connection, &Connection) -> Vec<u8>,
    ) {
        let row = manifest(db)
            .unwrap()
            .into_iter()
            .find(|r| r.seq == seq)
            .unwrap();
        let old = segment_dir(dir).join(segment_name(&row.kind, seq, &row.sha));
        let tmp = segment_dir(dir).join("forge.work");
        // R7: a compressed image is forged as an attacker who knows the format would:
        // decode, edit the SQLite image, encode again.
        let compressed = super::sealimg::file_is_compressed(&old).unwrap();
        if compressed {
            let image = super::sealimg::decode(&fs::read(&old).unwrap()).unwrap();
            fs::write(&tmp, image).unwrap();
        } else {
            fs::copy(&old, &tmp).unwrap();
        }
        {
            let seg = Connection::open(&tmp).unwrap();
            edit(&seg);
            let keys = header_keys(&seg, db);
            seg.execute("UPDATE d_segment_header SET keys_sha256=?1", [keys])
                .unwrap();
        }
        if compressed {
            let level = super::sealimg::level().unwrap_or(3);
            let stored = super::sealimg::encode(&fs::read(&tmp).unwrap(), level).unwrap();
            fs::write(&tmp, stored).unwrap();
        }
        let sha = sha256_file(&tmp).unwrap();
        let bytes = fs::metadata(&tmp).unwrap().len() as i64;
        fs::remove_file(&old).unwrap();
        fs::rename(
            &tmp,
            segment_dir(dir).join(segment_name(&row.kind, seq, &sha)),
        )
        .unwrap();
        unlocked(db, &["d_segment_fixed"], |db| {
            db.execute(
                "UPDATE d_segment SET file_sha256=?2, bytes=?3 WHERE seq=?1",
                params![seq, sha.to_vec(), bytes],
            )
            .unwrap();
        });
    }

    /// Replace a segment file and re-catalogue it under its own content name.
    pub fn recatalogue(dir: &Path, db: &Connection, seq: i64, bytes_from: &Path) {
        let row = manifest(db)
            .unwrap()
            .into_iter()
            .find(|r| r.seq == seq)
            .unwrap();
        let old = segment_dir(dir).join(segment_name(&row.kind, seq, &row.sha));
        fs::remove_file(&old).unwrap();
        let sha = sha256_file(bytes_from).unwrap();
        let bytes = fs::metadata(bytes_from).unwrap().len() as i64;
        fs::copy(
            bytes_from,
            segment_dir(dir).join(segment_name(&row.kind, seq, &sha)),
        )
        .unwrap();
        unlocked(db, &["d_segment_fixed"], |db| {
            db.execute(
                "UPDATE d_segment SET file_sha256=?2, bytes=?3 WHERE seq=?1",
                params![seq, sha.to_vec(), bytes],
            )
            .unwrap();
        });
    }

    /// Rebuild every per-target sealed-ledger summary from the carried keys, as an
    /// attacker who knows the format would after editing carried digests.
    /// Round 3: a no-op on a store created without the opt-in A9 table.
    pub fn resummarize(db: &Connection) {
        if super::ledger_table(db).unwrap() != Some(true) {
            return;
        }
        unlocked(
            db,
            &["d_target_ledger_keep", "d_target_ledger_forward"],
            |db| {
                db.execute("DELETE FROM d_target_ledger", []).unwrap();
                let rows: Vec<(String, String, i64, Vec<u8>, i64)> = db
                .prepare(&super::karch::kq(db, "SELECT target_file_id,queue_id,ledger_count,ledger_sha256,segment_seq FROM d_batch_key WHERE state='sealed' AND ledger_count>0 ORDER BY target_file_id,queue_id").unwrap())
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect();
                let mut by: std::collections::BTreeMap<String, (i64, i64, i64, Vec<u8>)> =
                    Default::default();
                for (t, q, n, d, seq) in rows {
                    let e = by.entry(t).or_default();
                    e.0 += 1;
                    e.1 += n;
                    e.2 = e.2.max(seq);
                    super::pack_entry(&mut e.3, &q, n, &d.try_into().unwrap());
                }
                for (t, (b, i, seq, p)) in by {
                    let sha: [u8; 32] = sha2::Sha256::digest(&p).into();
                    db.execute(
                        "INSERT INTO d_target_ledger VALUES (?1,?2,?3,?4,?5,?6)",
                        rusqlite::params![t, b, i, seq, p, sha.to_vec()],
                    )
                    .unwrap();
                }
            },
        );
    }
}

/// Crash-injection child (the lab's `f4d crash`), run in a re-executed test binary: start
/// an epoch on `dir` and stop the process at `fault`. Exits 3 if the fault point was not
/// reached.
pub fn crash_at(dir: &Path, fault: &str) -> ! {
    let mut db = open(dir).unwrap();
    let (c, _) = DCoordinator::start_epoch(dir, &mut db, EpochCheck::HashOnly, None).unwrap();
    match fault {
        "rotate-before-commit" => {
            let _ = c.rotate(&mut db, i64::MAX, Fault::BeforeCommit);
        }
        "rotate-after-archive-commit" => {
            let _ = c.rotate(&mut db, i64::MAX, Fault::AfterArchiveCommit);
        }
        "promote-before-commit" => {
            INJECT.with(|i| i.set(Fault::PromoteBeforeCommit));
            let _ = c.promote(&mut db);
        }
        other => panic!("unknown fault {other}"),
    }
    std::process::exit(3);
}

/// Parent side: re-run the current test binary on its `format5_crash_child` test only,
/// with the directory and fault in the environment, and return its exit status.
pub fn run_crash_child(dir: &Path, fault: &str) -> std::process::ExitStatus {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "format5_crash_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("F4D_CRASH_DIR", dir)
        .env("F4D_CRASH_FAULT", fault)
        .status()
        .unwrap()
}

/// Child side: a test named `format5_crash_child` calls this; it does nothing unless
/// `run_crash_child` started the process.
pub fn crash_child_entry() {
    if let (Some(dir), Ok(fault)) = (
        std::env::var_os("F4D_CRASH_DIR"),
        std::env::var("F4D_CRASH_FAULT"),
    ) {
        crash_at(Path::new(&dir), &fault);
    }
}
