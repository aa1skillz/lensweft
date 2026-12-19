//! Round 8, D30 (lab switch `F4D_KEY_ARCHIVE=1` at creation, default off): the
//! sealed batch-key archive.
//!
//! Without it every carried key of every batch ever admitted stays in the active
//! store (`d_batch_key`), so the active file grows with the historical record count.
//! With it, the keys of a batch move at rotation into a separate SQLite file next to
//! the active store (`keys.archive.sqlite`, table `k_batch_key`). The active store then
//! holds only active and spooled keys plus one fixed-size row (`d_key_archive`).
//!
//! Exact global lookups read one temp view `k_all` = active keys UNION ALL archived
//! keys up to the committed high-water mark. Point lookups by submission ID and by
//! business scope use the primary key / unique index of both files (no filters, no
//! probabilistic structures).
//!
//! Atomicity across the two files (SQLite gives none across attached WAL files) comes
//! from an ordered protocol inside the rotation's IMMEDIATE transaction on the active
//! store:
//!   1. archive transaction: drop orphans above the active high-water mark, insert the
//!      new segment's keys, advance the archive's own meta; COMMIT with
//!      synchronous=FULL (durable before step 2 can commit);
//!   2. active transaction: delete the same keys (allowed only during a rotation in an
//!      archive store; an AFTER DELETE trigger counts them), advance `hw` to the
//!      segment sequence; COMMIT.
//!
//! A crash after 1 and before 2 leaves archive rows above `hw`: every reader filters
//! them out (`segment_seq <= hw`) and the next rotation deletes them. The reverse
//! order can never be observed, because step 2 commits only after step 1 is durable.
//!
//! The active connection attaches the archive read-only (`ka`): BEGIN IMMEDIATE on
//! the active store then takes only a read snapshot of the archive, so the archive
//! writer in step 1 never waits for it, and every statement opens `main` before `ka`
//! (the high-water mark is read first, so a snapshot can never see a committed `hw`
//! without the archive rows below it).
//!
//! The archive file is made by the first rotation (built under a temporary name and
//! renamed into place), so a store without history carries no archive file; until
//! then a missing file is legal only with nothing archived (`hw = 0`, `n = 0`).
//!
//! Integrity: the archive file is bound to the store by a random `store_id` kept in
//! both files; its meta (`hw`, `n`) must agree with the active store's on every
//! decision (`incomplete`); a rolled-back archive (`hw` below the active one) or a
//! deleted key fails closed. Row content is covered by the per-segment key commitment
//! in the hash-chained manifest, rechecked at every epoch start (`KEY_AUDIT`,
//! `verify_commitments`, per-segment `verify_binding`).

use super::*;

pub const ARCHIVE_FILE: &str = "keys.archive.sqlite";

pub fn archive_path(dir: &Path) -> PathBuf {
    dir.join(ARCHIVE_FILE)
}

/// Create-time switch.
pub fn archive_env() -> bool {
    super::profile::var("F4D_KEY_ARCHIVE").as_deref() == Ok("1")
}

/// Extra active-store schema of an archive store (installed after `D_SCHEMA`).
pub(crate) const D_ARCHIVE: &str = "
CREATE TABLE d_key_archive (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    store_id BLOB NOT NULL CHECK (length(store_id) = 16),
    hw INTEGER NOT NULL CHECK (hw >= 0),
    n INTEGER NOT NULL CHECK (n >= 0),
    max_hi INTEGER NOT NULL CHECK (max_hi >= 0)
) STRICT;
CREATE TRIGGER d_key_archive_fixed BEFORE UPDATE ON d_key_archive
WHEN NEW.store_id<>OLD.store_id OR NEW.hw<OLD.hw OR NEW.n<OLD.n OR NEW.max_hi<OLD.max_hi OR d_rotation()<>1
BEGIN SELECT RAISE(ABORT, 'key archive meta is monotonic and moves only in a rotation'); END;
CREATE TRIGGER d_key_archive_keep BEFORE DELETE ON d_key_archive
BEGIN SELECT RAISE(ABORT, 'key archive meta retained'); END;
DROP TRIGGER d_key_keep;
CREATE TRIGGER d_key_keep BEFORE DELETE ON d_batch_key
WHEN NOT (OLD.state = 'sealed' AND d_rotation() = 1)
BEGIN SELECT RAISE(ABORT, 'carried key retained'); END;
CREATE TRIGGER d_key_moved AFTER DELETE ON d_batch_key
BEGIN UPDATE d_key_archive SET n = n + 1, max_hi = max(max_hi, OLD.item_hi) WHERE id = 1; END;
";

/// Schema of the archive file.
const K_SCHEMA: &str = "
CREATE TABLE k_batch_key (
    queue_id TEXT PRIMARY KEY NOT NULL,
    target_file_id TEXT NOT NULL,
    process_id TEXT NOT NULL,
    intent_id TEXT NOT NULL,
    period_id TEXT NOT NULL,
    source_sha256 BLOB NOT NULL CHECK (length(source_sha256) = 32),
    request_sha256 BLOB NOT NULL CHECK (length(request_sha256) = 32),
    item_count INTEGER NOT NULL CHECK (item_count BETWEEN 1 AND 1000),
    item_lo INTEGER NOT NULL CHECK (item_lo >= 1),
    item_hi INTEGER NOT NULL CHECK (item_hi = item_lo + item_count - 1),
    segment_seq INTEGER NOT NULL CHECK (segment_seq >= 1),
    ledger_count INTEGER NOT NULL,
    ledger_sha256 BLOB NOT NULL CHECK (length(ledger_sha256) = 32),
    UNIQUE (target_file_id, process_id, intent_id, period_id)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX k_batch_key_lo ON k_batch_key(item_lo);
CREATE INDEX k_batch_key_seg ON k_batch_key(segment_seq, item_lo);
CREATE INDEX k_batch_key_target ON k_batch_key(target_file_id);
CREATE TABLE k_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    store_id BLOB NOT NULL CHECK (length(store_id) = 16),
    hw INTEGER NOT NULL,
    n INTEGER NOT NULL,
    max_hi INTEGER NOT NULL
) STRICT;
CREATE TRIGGER k_batch_key_fixed BEFORE UPDATE ON k_batch_key
BEGIN SELECT RAISE(ABORT, 'archived key is immutable'); END;
CREATE TRIGGER k_meta_keep BEFORE DELETE ON k_meta
BEGIN SELECT RAISE(ABORT, 'archive meta retained'); END;
PRAGMA application_id = 1280788022;
PRAGMA user_version = 1;
";

/// The union of active and archived keys, archived ones up to the committed mark.
pub(crate) const K_VIEW: &str = "
CREATE TEMP VIEW IF NOT EXISTS k_all AS
 SELECT queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,
        item_count,item_lo,item_hi,state,segment_seq,ledger_count,ledger_sha256 FROM main.d_batch_key
 UNION ALL
 SELECT queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,
        item_count,item_lo,item_hi,'sealed',segment_seq,ledger_count,ledger_sha256 FROM ka.k_batch_key
 WHERE segment_seq <= (SELECT hw FROM main.d_key_archive WHERE id = 1)";

/// Per-decision consistency of the two files (cheap: one meta row each and an index
/// range over orphans above the mark, normally empty). Appended to `incomplete`.
pub(crate) const K_DECISION_AUDIT: &str = "
         UNION ALL SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM ka.k_meta WHERE id=1)
         UNION ALL SELECT 1 FROM main.d_key_archive m, ka.k_meta a
         WHERE a.store_id<>m.store_id OR a.hw<m.hw
            OR a.n - (SELECT count(*) FROM ka.k_batch_key WHERE segment_seq > m.hw) <> m.n
         UNION ALL SELECT 1 FROM d_state p, main.d_key_archive m WHERE p.next_item_id <= m.max_hi";

/// Round 9 read-floor study (lab switch `F4D_KEY_AUDIT=v2`, default off): the same
/// archive-store epoch audit as `ksql(true, KEY_AUDIT) + K_EPOCH_AUDIT`, with the same
/// predicates over the same rows, planned differently. The archived keys up to the mark are
/// read once, sequentially (`+segment_seq` keeps the scan off the segment index, whose plan
/// fetched every row by primary key), into a materialized row set `a` with the four columns
/// the checks need; `KEY_AUDIT` reads `u` = active keys UNION ALL `a` (exactly the rows of
/// `k_all`); the count / max-item / orphan-segment checks read `a`; the two active-vs-archive
/// collision checks start from the active keys (about one segment of rows) and probe the
/// archive's primary key and scope index, instead of walking every archived key.
pub fn audit_v2_env() -> bool {
    super::profile::var("F4D_KEY_AUDIT").as_deref() == Ok("v2")
}

/// See [`audit_v2_env`]. `key_audit` is `KEY_AUDIT` (active-store text).
pub(crate) fn k_audit_v2(key_audit: &str) -> String {
    let u = key_audit
        .replace(" INDEXED BY d_batch_key_state", "")
        .replace(" INDEXED BY d_batch_key_sealed_target", "")
        .replace("d_batch_key", "u");
    format!(
        "
  SELECT 1 FROM (WITH a AS MATERIALIZED (
      SELECT segment_seq, item_lo, item_hi, item_count FROM ka.k_batch_key
       WHERE +segment_seq <= (SELECT hw FROM main.d_key_archive WHERE id = 1)),
    u AS (SELECT segment_seq, item_lo, item_hi, item_count, state FROM main.d_batch_key
          UNION ALL SELECT segment_seq, item_lo, item_hi, item_count, 'sealed' FROM a)
  {u}
  UNION ALL SELECT 1 FROM main.d_key_archive m
   WHERE m.n <> (SELECT count(*) FROM a)
      OR m.max_hi < COALESCE((SELECT max(item_hi) FROM a), 0)
  UNION ALL SELECT 1 FROM a WHERE NOT EXISTS
      (SELECT 1 FROM main.d_segment s WHERE s.seq=a.segment_seq AND s.kind='history'))
  UNION ALL SELECT 1 FROM main.d_batch_key k CROSS JOIN ka.k_batch_key a ON a.queue_id=k.queue_id
   WHERE a.segment_seq <= (SELECT hw FROM main.d_key_archive)
  UNION ALL SELECT 1 FROM main.d_batch_key k CROSS JOIN ka.k_batch_key a
      ON a.target_file_id=k.target_file_id AND a.process_id=k.process_id
     AND a.intent_id=k.intent_id AND a.period_id=k.period_id
   WHERE a.segment_seq <= (SELECT hw FROM main.d_key_archive)"
    )
}

/// Epoch-level audit of the archive (O(archived keys)). Appended to `KEY_AUDIT`.
pub(crate) const K_EPOCH_AUDIT: &str = "
  UNION ALL SELECT 1 FROM main.d_key_archive m
   WHERE m.n <> (SELECT count(*) FROM ka.k_batch_key WHERE segment_seq <= m.hw)
      OR m.max_hi < COALESCE((SELECT max(item_hi) FROM ka.k_batch_key WHERE segment_seq <= m.hw), 0)
  UNION ALL SELECT 1 FROM main.d_batch_key k JOIN ka.k_batch_key a USING(queue_id)
   WHERE a.segment_seq <= (SELECT hw FROM main.d_key_archive)
  UNION ALL SELECT 1 FROM main.d_batch_key k JOIN ka.k_batch_key a
      ON a.target_file_id=k.target_file_id AND a.process_id=k.process_id
     AND a.intent_id=k.intent_id AND a.period_id=k.period_id
   WHERE a.segment_seq <= (SELECT hw FROM main.d_key_archive)
  UNION ALL SELECT 1 FROM ka.k_batch_key a
   WHERE a.segment_seq <= (SELECT hw FROM main.d_key_archive)
     AND NOT EXISTS (SELECT 1 FROM main.d_segment s WHERE s.seq=a.segment_seq AND s.kind='history')";

/// Whether this active store was created with the archive (catalog-guarded).
pub fn on(db: &Connection) -> rusqlite::Result<bool> {
    db.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name='d_key_archive')",
    )?
    .query_row([], |r| r.get(0))
}

/// Rewrite a carried-key read for an archive store: every `d_batch_key` reference
/// reads `k_all` (the plan hints name active-only indexes and are dropped).
pub fn ksql(archive: bool, sql: &str) -> std::borrow::Cow<'_, str> {
    if !archive {
        return std::borrow::Cow::Borrowed(sql);
    }
    std::borrow::Cow::Owned(
        sql.replace(" INDEXED BY d_batch_key_state", "")
            .replace(" INDEXED BY d_batch_key_sealed_target", "")
            .replace("d_batch_key", "k_all"),
    )
}

/// `ksql` with the mode read from the connection. Outside a transaction it first
/// swaps a stale stand-in for the archive file (R8 lazy file), so a connection that
/// was open before the first rotation, including the rotating connection itself,
/// reads the archive afterwards. A swap that cannot run now (a statement still open)
/// is skipped: the stand-in's guard then refuses the read, it never answers it.
pub fn kq<'a>(db: &Connection, sql: &'a str) -> rusqlite::Result<std::borrow::Cow<'a, str>> {
    let archive = on(db)?;
    if archive && db.is_autocommit() {
        let _ = refresh(db);
    }
    Ok(ksql(archive, sql))
}

/// Install the archive's active-side schema at creation (inside the create
/// transaction). R8: the archive file itself is created by the first rotation.
pub(crate) fn install_active(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(D_ARCHIVE)?;
    db.execute(
        "INSERT INTO d_key_archive (id, store_id, hw, n, max_hi) VALUES (1, randomblob(16), 0, 0, 0)",
        [],
    )?;
    Ok(())
}

pub(crate) fn create_file(dir: &Path, store_id: &[u8]) -> Result<(), DError> {
    let path = archive_path(dir);
    if path.exists() {
        return Err(DError::SegmentIntegrity(
            "key archive already exists".into(),
        ));
    }
    // Built under a temporary name and renamed into place, so the archive name only
    // ever shows a complete, synced archive (a crash leaves at most a stale `.new`).
    let tmp = dir.join(format!("{ARCHIVE_FILE}.new"));
    for s in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{s}", tmp.display()));
    }
    {
        let k = Connection::open(&tmp)?;
        k.pragma_update(None, "synchronous", "FULL")?;
        let mode: String = k.query_row("PRAGMA journal_mode=wal", [], |r| r.get(0))?;
        if mode != "wal" {
            return Err(DError::SegmentIntegrity("key archive needs WAL".into()));
        }
        let tx = Transaction::new_unchecked(&k, TransactionBehavior::Immediate)?;
        tx.execute_batch(K_SCHEMA)?;
        tx.execute(
            "INSERT INTO k_meta (id, store_id, hw, n, max_hi) VALUES (1, ?1, 0, 0, 0)",
            [store_id],
        )?;
        tx.commit()?;
        let _ = k.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        let _ = k.close();
    }
    fs::File::open(&tmp)?.sync_all()?;
    fs::rename(&tmp, &path)?;
    fsync_dir(dir)?;
    Ok(())
}

/// Attach the archive read-only and define `k_all` on a connection to the active
/// store of `dir`. Fails closed when the two files disagree on whether the store is
/// an archive store. No-op for a non-archive store without an archive file.
///
/// R8 (lazy file): the archive file is created by the first rotation that moves keys,
/// not at store creation, so a store without history carries no archive file (no
/// fixed 28 KB file and no 32 KB `-shm` while open). A missing file is legal only
/// while the active meta says nothing was ever archived (`hw = 0` and `n = 0`); then
/// an empty in-memory stand-in with the archive schema is attached as `ka`, and
/// `k_all` carries a guard that fails every read once the active mark moves (a stale
/// stand-in can never answer a lookup). `refresh` swaps the stand-in for the real file
/// once it exists. With `hw > 0` or `n > 0` a missing file fails closed as before.
pub fn attach(db: &Connection, dir: &Path) -> Result<(), DError> {
    let path = archive_path(dir);
    let want = on(db)?;
    if !want {
        if path.exists() {
            return Err(DError::SegmentIntegrity(
                "key archive present for a store created without one".into(),
            ));
        }
        return Ok(());
    }
    let attached: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_database_list WHERE name='ka')",
        [],
        |r| r.get(0),
    )?;
    if attached {
        db.execute_batch(K_VIEW)?;
        return Ok(());
    }
    if !path.exists() {
        let (store_id, hw, n): (Vec<u8>, i64, i64) = db.query_row(
            "SELECT store_id, hw, n FROM main.d_key_archive WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if hw != 0 || n != 0 {
            return Err(DError::SegmentIntegrity("key archive missing".into()));
        }
        return attach_standin(db, &store_id);
    }
    attach_file(db, &path)
}

fn attach_file(db: &Connection, path: &Path) -> Result<(), DError> {
    // A read-only connection attaches read-only by itself; a writer attaches
    // through a read-only URI (its BEGIN IMMEDIATE then only reads the archive).
    let name = if db.is_readonly(rusqlite::MAIN_DB)? {
        path.display().to_string()
    } else {
        format!("file:{}?mode=ro", path.display())
    };
    db.execute("ATTACH DATABASE ?1 AS ka", [name])?;
    let app: i64 = db.query_row("PRAGMA ka.application_id", [], |r| r.get(0))?;
    if app != 1_280_788_022 {
        return Err(DError::SegmentIntegrity(
            "key archive is not an archive".into(),
        ));
    }
    db.execute_batch(K_VIEW)?;
    Ok(())
}

/// The empty stand-in: the archive schema in memory, meta at zero, and a `k_all`
/// whose every read fails once the active mark is above zero.
fn attach_standin(db: &Connection, store_id: &[u8]) -> Result<(), DError> {
    db.create_scalar_function(
        "k_standin_guard",
        1,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        |c| {
            let hw: i64 = c.get(0)?;
            if hw != 0 {
                return Err(rusqlite::Error::UserFunctionError(
                    "key archive created by another connection; reopen or refresh".into(),
                ));
            }
            Ok(true)
        },
    )?;
    db.execute("ATTACH DATABASE ':memory:' AS ka", [])?;
    db.execute_batch(&standin_schema(K_SCHEMA))?;
    db.execute(
        "INSERT INTO ka.k_meta (id, store_id, hw, n, max_hi) VALUES (1, ?1, 0, 0, 0)",
        [store_id],
    )?;
    db.execute_batch(K_VIEW_STANDIN)?;
    Ok(())
}

fn standin_schema(schema: &str) -> String {
    schema
        .replace("CREATE TABLE ", "CREATE TABLE ka.")
        .replace("CREATE UNIQUE INDEX ", "CREATE UNIQUE INDEX ka.")
        .replace("CREATE INDEX ", "CREATE INDEX ka.")
        .replace("CREATE TRIGGER ", "CREATE TRIGGER ka.")
        .replace("PRAGMA application_id", "PRAGMA ka.application_id")
        .replace("PRAGMA user_version", "PRAGMA ka.user_version")
}

/// `k_all` over a stand-in: the active keys only, guarded on the active mark. The
/// guard is a materialized one-row CTE on the outer side of a CROSS JOIN, so SQLite
/// evaluates it before any key row, also for lookups that match no active row.
const K_VIEW_STANDIN: &str = "
CREATE TEMP VIEW IF NOT EXISTS k_all AS
 WITH g(ok) AS MATERIALIZED (SELECT k_standin_guard((SELECT hw FROM main.d_key_archive WHERE id = 1)))
 SELECT d.queue_id,d.target_file_id,d.process_id,d.intent_id,d.period_id,d.source_sha256,
        d.request_sha256,d.item_count,d.item_lo,d.item_hi,d.state,d.segment_seq,d.ledger_count,
        d.ledger_sha256 FROM g CROSS JOIN main.d_batch_key AS d WHERE g.ok";

/// Whether `ka` on this connection is the in-memory stand-in.
fn is_standin(db: &Connection) -> rusqlite::Result<bool> {
    db.prepare_cached("SELECT file FROM pragma_database_list WHERE name='ka'")?
        .query_row([], |r| r.get::<_, String>(0))
        .map(|f| f.is_empty())
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(false),
            e => Err(e),
        })
}

/// Swap a stand-in for the real archive once its file exists (outside a transaction;
/// a no-op otherwise). Called before every decision transaction, so a connection
/// opened before the first rotation reads the archive after it; a stale stand-in that
/// is not refreshed fails every lookup and every decision audit, never answers.
pub fn refresh(db: &Connection) -> Result<(), DError> {
    if !db.is_autocommit() || !is_standin(db)? {
        return Ok(());
    }
    let Some(dir) = db
        .path()
        .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
    else {
        return Ok(());
    };
    let path = archive_path(&dir);
    if !path.exists() {
        return Ok(());
    }
    db.flush_prepared_statement_cache();
    db.execute_batch("DROP VIEW IF EXISTS temp.k_all; DETACH DATABASE ka;")?;
    attach_file(db, &path)
}

/// Step 1 and 2 of the transfer, inside the rotation's active write transaction,
/// after the new segment's keys were set to `sealed` and checked against the
/// manifest commitment. Returns the number of keys moved.
pub(crate) fn transfer(dir: &Path, tx: &Connection, seq: i64, fault: Fault) -> Result<i64, DError> {
    const COLS: &str = "queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,item_lo,item_hi,segment_seq,ledger_count,ledger_sha256";
    let (store_id, hw, n, max_hi): (Vec<u8>, i64, i64, i64) = tx.query_row(
        "SELECT store_id, hw, n, max_hi FROM main.d_key_archive WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    if seq <= hw {
        return Err(DError::SegmentIntegrity(
            "key archive mark is not below the new segment".into(),
        ));
    }
    let rows: Vec<Vec<Value>> = {
        let mut stmt = tx.prepare(&format!(
            "SELECT {COLS} FROM main.d_batch_key WHERE state='sealed' AND segment_seq=?1 ORDER BY item_lo"
        ))?;
        let r = stmt
            .query_map([seq], |r| (0..13).map(|i| r.get::<_, Value>(i)).collect())?
            .collect::<rusqlite::Result<Vec<Vec<Value>>>>()?;
        r
    };
    let moved = rows.len() as i64;
    let new_hi = rows
        .iter()
        .filter_map(|r| match r[9] {
            Value::Integer(v) => Some(v),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .max(max_hi);
    // R8: the first rotation creates the archive file (legal only with nothing archived).
    if !archive_path(dir).exists() {
        if hw != 0 || n != 0 {
            return Err(DError::SegmentIntegrity("key archive missing".into()));
        }
        create_file(dir, &store_id)?;
    }
    // Step 1: the archive, durable first.

    {
        let k = Connection::open_with_flags(archive_path(dir), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        k.busy_timeout(Duration::from_secs(5))?;
        k.pragma_update(None, "synchronous", "FULL")?;
        let mode: String = k.query_row("PRAGMA journal_mode=wal", [], |r| r.get(0))?;
        if mode != "wal" {
            return Err(DError::SegmentIntegrity("key archive needs WAL".into()));
        }
        let ktx = Transaction::new_unchecked(&k, TransactionBehavior::Immediate)?;
        let (a_id, a_hw, a_n): (Vec<u8>, i64, i64) =
            ktx.query_row("SELECT store_id, hw, n FROM k_meta WHERE id=1", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        if a_id != store_id {
            return Err(DError::SegmentIntegrity(
                "key archive belongs to another store".into(),
            ));
        }
        if a_hw < hw {
            return Err(DError::SegmentIntegrity("key archive rolled back".into()));
        }
        // Orphans of a transfer whose active half never committed.
        let orphans = ktx.execute("DELETE FROM k_batch_key WHERE segment_seq > ?1", [hw])? as i64;
        if a_n - orphans != n {
            return Err(DError::SegmentIntegrity(
                "key archive count disagrees".into(),
            ));
        }
        {
            let mut ins = ktx.prepare(&format!(
                "INSERT INTO k_batch_key ({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)"
            ))?;
            for r in &rows {
                ins.execute(rusqlite::params_from_iter(r.iter()))?;
            }
        }
        ktx.execute(
            "UPDATE k_meta SET hw=?1, n=?2, max_hi=?3 WHERE id=1",
            params![seq, n + moved, new_hi],
        )?;
        ktx.commit()?;
        if fault == Fault::AfterArchiveCommit {
            // Power loss after step 1: the active half never commits.
            std::process::abort();
        }
    }
    // Step 2: the active half, committed by the caller.
    let deleted = tx.execute(
        "DELETE FROM main.d_batch_key WHERE state='sealed' AND segment_seq=?1",
        [seq],
    )? as i64;
    tx.execute("UPDATE main.d_key_archive SET hw=?1 WHERE id=1", [seq])?;
    let (n2, hi2): (i64, i64) = tx.query_row(
        "SELECT n, max_hi FROM main.d_key_archive WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if deleted != moved || n2 != n + moved || hi2 != new_hi {
        return Err(DError::SegmentIntegrity(
            "key transfer count disagrees".into(),
        ));
    }
    Ok(moved)
}

/// After the rotation's active commit: fold the archive's log back into its file
/// (best effort, never waits; the active writer's own archive snapshot is gone by now).
pub(crate) fn checkpoint(dir: &Path) {
    if let Ok(k) = Connection::open_with_flags(archive_path(dir), OpenFlags::SQLITE_OPEN_READ_WRITE)
    {
        let _ = k.busy_timeout(Duration::ZERO);
        let _ = k.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
}

/// R8: controlled close of the archive (after the active store's own close). The active
/// connection attaches the archive read-only, and a read-only connection leaves the
/// archive's `-wal` and `-shm` behind; one read-write open and close here folds the log
/// back and removes both, as the active store's controlled close does for its own files.
/// Best effort, never waits: another open connection keeps them, as it should.
pub fn close_tidy(dir: &Path) {
    let path = archive_path(dir);
    if !path.exists() {
        return;
    }
    if let Ok(k) = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE) {
        let _ = k.busy_timeout(Duration::ZERO);
        let _ = k.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        let _ = k.close();
    }
}

/// Snapshot the archive for a backup (after the active snapshot: archived rows at or
/// below the snapshot's mark never change, rows above it are orphans to the copy).
pub(crate) fn snapshot_into(dir: &Path, to: &Path) -> Result<(), DError> {
    if !archive_path(dir).exists() {
        // Nothing archived yet (`attach` already refused a missing file with history).
        return Ok(());
    }
    let k = Connection::open_with_flags(archive_path(dir), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    k.busy_timeout(Duration::from_secs(5))?;
    k.execute("VACUUM INTO ?1", [to.display().to_string()])?;
    fs::File::open(to)?.sync_all()?;
    Ok(())
}
