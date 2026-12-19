//! Round 3, R3-1 (E2): crash-safe backup and quarantined restore of a whole D store
//! (active store plus every live segment), and the anchor's restore authorization.
//!
//! Backup reads one consistent snapshot of the active store with VACUUM INTO (a short
//! read transaction; under WAL it does not block writers, under DELETE it blocks commits
//! for the copy only), then copies the live segments that snapshot's manifest lists and
//! checks each copy against the manifest hash. History segments are immutable and never
//! deleted; a spool listed by the snapshot may be promoted and deleted meanwhile, in which
//! case the attempt restarts (bounded). The result is staged under a private name and
//! published by one directory rename, so a crash leaves either nothing or a complete,
//! self-describing backup.
//!
//! Restore follows the Format 4 contract (`crate::restore`): a standalone
//! rollback-journal snapshot (header bytes 18-19 = [1,1], no -journal/-wal/-shm), full
//! validation before anything is published, the permanent dispatch barrier
//! `employee_queue_restore_quarantine_v1` and a fresh epoch committed in the staged copy,
//! and create-new publication. In addition every segment is checked against the backup
//! manifest and the whole store passes `verify_history_full` (full relational).
//!
//! An external anchor refuses a restored (older) store until the anchor's own trust
//! domain records a restore authorization for exactly that state; the authorization is
//! honoured only for a store that carries the restore barrier, and the next epoch start
//! replaces it with an ordinary anchor.

use super::*;

pub const BACKUP_MANIFEST: &str = "BACKUP.json";
const BACKUP_FORMAT: &str = "lensweft-f4d-backup-v1";
const ATTEMPTS: u32 = 3;

/// Test-only crash points (the process stops right after the named step).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupFault {
    None,
    AfterSnapshot,
    AfterSegments,
    BeforePublish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreFault {
    None,
    AfterStage,
    AfterQuarantine,
}

#[derive(Debug, Default, Clone)]
pub struct BackupReport {
    pub attempts: u32,
    pub snapshot_us: u128,
    pub segments_us: u128,
    pub verify_us: u128,
    pub total_us: u128,
    pub segments: usize,
    pub bytes: u64,
    /// Manifest length and head captured by the backup.
    pub through: i64,
    pub head: String,
    pub epoch_counter: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupState {
    pub logical_queue: String,
    pub epoch_counter: i64,
    pub segments: i64,
    pub head: String,
    pub journal: String,
}

impl BackupState {
    pub fn anchor_state(&self) -> AnchorState {
        AnchorState {
            logical_queue: self.logical_queue.clone(),
            epoch_counter: self.epoch_counter,
            segments: self.segments,
            head: self.head.clone(),
        }
    }
}

fn staging_for(dest: &Path, tag: &str) -> Result<PathBuf, DError> {
    let name = dest
        .file_name()
        .ok_or_else(|| DError::Backup("destination has no name".into()))?
        .to_string_lossy()
        .to_string();
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent.join(format!(".{name}.{tag}-{}", std::process::id())))
}

/// Remove staging directories that a crashed backup or restore left beside `dest`.
pub fn clean_staging(dest: &Path) -> Result<usize, DError> {
    let name = dest
        .file_name()
        .ok_or_else(|| DError::Backup("destination has no name".into()))?
        .to_string_lossy()
        .to_string();
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut n = 0;
    for e in fs::read_dir(parent)? {
        let e = e?;
        let f = e.file_name().to_string_lossy().to_string();
        if f.starts_with(&format!(".{name}.backup-staging-"))
            || f.starts_with(&format!(".{name}.restore-staging-"))
        {
            fs::remove_dir_all(e.path())?;
            n += 1;
        }
    }
    Ok(n)
}

fn header_bytes(path: &Path) -> Result<[u8; 2], DError> {
    use std::io::Read;
    let mut h = [0u8; 100];
    fs::File::open(path)?.read_exact(&mut h)?;
    if &h[..16] != b"SQLite format 3\0" {
        return Err(DError::Backup("not an SQLite database".into()));
    }
    Ok([h[18], h[19]])
}

/// Round 8 (D30): SHA-256 of a backup's key archive, if it has one.
fn archive_digest(dir: &Path) -> Result<Option<String>, DError> {
    let p = super::karch::archive_path(dir);
    if !p.exists() {
        return Ok(None);
    }
    require_no_sidecars(&p)?;
    Ok(Some(hex(&sha256_file(&p)?)))
}

fn require_no_sidecars(path: &Path) -> Result<(), DError> {
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut s = path.as_os_str().to_owned();
        s.push(suffix);
        if fs::symlink_metadata(&s).is_ok() {
            return Err(DError::Backup(format!(
                "{} has a {suffix} sidecar",
                path.display()
            )));
        }
    }
    Ok(())
}

fn copy_synced(from: &Path, to: &Path) -> std::io::Result<u64> {
    let n = fs::copy(from, to)?;
    fs::File::open(to)?.sync_all()?;
    Ok(n)
}

/// Back up the store at `dir` into the new directory `dest`. `verify` adds a full
/// relational verification of the staged backup before it is published.
pub fn backup_store(
    dir: &Path,
    db: &Connection,
    dest: &Path,
    verify: bool,
    fault: BackupFault,
) -> Result<BackupReport, DError> {
    let start = Instant::now();
    if fs::symlink_metadata(dest).is_ok() {
        return Err(DError::Backup("destination exists".into()));
    }
    let journal: String = db.query_row("PRAGMA main.journal_mode", [], |r| r.get(0))?;
    let stage = staging_for(dest, "backup-staging")?;
    let _ = fs::remove_dir_all(&stage);
    let mut report = BackupReport::default();
    let (rows, logical, counter) = loop {
        report.attempts += 1;
        let _ = fs::remove_dir_all(&stage);
        fs::create_dir_all(segment_dir(&stage))?;
        let t = Instant::now();
        let copy = active_path(&stage);
        db.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
        report.snapshot_us += t.elapsed().as_micros();
        if header_bytes(&copy)? != [1, 1] {
            return Err(DError::Backup(
                "snapshot is not a rollback-journal database".into(),
            ));
        }
        // Round 8 (D30): the key archive, after the active snapshot (rows at or below
        // the snapshot's mark never change; later ones are orphans to the copy).
        if super::karch::on(db)? {
            super::karch::snapshot_into(dir, &super::karch::archive_path(&stage))?;
        }
        if fault == BackupFault::AfterSnapshot {
            return Err(DError::Backup("injected crash after snapshot".into()));
        }
        let snap = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let logical = logical_queue(&snap)?;
        let rows = verify_chain(&snap, &logical)?;
        let counter: i64 =
            snap.query_row("SELECT epoch_counter FROM d_state WHERE id=1", [], |r| {
                r.get(0)
            })?;
        drop(snap);
        let t = Instant::now();
        let mut vanished = false;
        report.segments = 0;
        report.bytes = 0;
        for r in rows.iter().filter(|r| !r.retired) {
            let name = segment_name(&r.kind, r.seq, &r.sha);
            let to = segment_dir(&stage).join(&name);
            match copy_synced(&segment_dir(dir).join(&name), &to) {
                Ok(n) => report.bytes += n,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && r.kind == "spool" => {
                    vanished = true;
                    break;
                }
                Err(e) => return Err(e.into()),
            }
            if sha256_file(&to)?.as_slice() != r.sha.as_slice() {
                return Err(DError::SegmentIntegrity(format!(
                    "{name}: content differs from the manifest during backup"
                )));
            }
            report.segments += 1;
        }
        report.segments_us += t.elapsed().as_micros();
        if !vanished {
            break (rows, logical, counter);
        }
        if report.attempts >= ATTEMPTS {
            return Err(DError::Backup(
                "spool promoted during every attempt; retry later".into(),
            ));
        }
    };
    if fault == BackupFault::AfterSegments {
        return Err(DError::Backup("injected crash after segments".into()));
    }
    if verify {
        let t = Instant::now();
        let snap =
            Connection::open_with_flags(active_path(&stage), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        configure(&snap)?;
        super::karch::attach(&snap, &stage)?;
        let r = verify_history_full(&stage, &snap)?;
        if !r.leftovers.is_empty() {
            return Err(DError::Backup(
                "unexpected files in the staged backup".into(),
            ));
        }
        report.verify_us = t.elapsed().as_micros();
    }
    report.through = rows.last().map_or(0, |r| r.seq);
    report.head = rows.last().map(|r| hex(&r.head)).unwrap_or_default();
    report.epoch_counter = counter;
    let files: Vec<serde_json::Value> = rows
        .iter()
        .filter(|r| !r.retired)
        .map(|r| {
            serde_json::json!({"name": segment_name(&r.kind, r.seq, &r.sha), "sha256": hex(&r.sha), "bytes": r.bytes})
        })
        .collect();
    let active = active_path(&stage);
    let manifest = serde_json::json!({
        "format": BACKUP_FORMAT,
        "logical_queue": logical,
        "epoch_counter": counter,
        "segments": rows.len(),
        "head": report.head,
        "journal": journal,
        "active_sha256": hex(&sha256_file(&active)?),
        "active_bytes": fs::metadata(&active)?.len(),
        "archive_sha256": archive_digest(&stage)?,
        "files": files,
    });
    let mpath = stage.join(BACKUP_MANIFEST);
    {
        let mut f = fs::File::create(&mpath)?;
        f.write_all(manifest.to_string().as_bytes())?;
        f.sync_all()?;
    }
    fs::File::open(&active)?.sync_all()?;
    fsync_dir(&segment_dir(&stage))?;
    fsync_dir(&stage)?;
    if fault == BackupFault::BeforePublish {
        return Err(DError::Backup("injected crash before publish".into()));
    }
    if fs::symlink_metadata(dest).is_ok() {
        return Err(DError::Backup("destination appeared during backup".into()));
    }
    fs::rename(&stage, dest)?;
    if let Some(p) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        fsync_dir(p)?;
    }
    report.total_us = start.elapsed().as_micros();
    Ok(report)
}

/// Read and check a backup directory: manifest format, active-store hash, size and
/// rollback-journal header, no sidecars, exactly the listed segment files with their
/// hashes. Does not run the relational verification (`restore_store` does).
pub fn read_backup(backup: &Path) -> Result<BackupState, DError> {
    let text = fs::read_to_string(backup.join(BACKUP_MANIFEST))
        .map_err(|_| DError::Backup("no backup manifest".into()))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| DError::Backup("unreadable manifest".into()))?;
    if v["format"] != BACKUP_FORMAT {
        return Err(DError::Backup("unknown backup format".into()));
    }
    let active = active_path(backup);
    require_no_sidecars(&active)?;
    if header_bytes(&active)? != [1, 1] {
        return Err(DError::Backup(
            "active store is not a rollback-journal snapshot".into(),
        ));
    }
    if Some(fs::metadata(&active)?.len()) != v["active_bytes"].as_u64()
        || v["active_sha256"].as_str() != Some(hex(&sha256_file(&active)?).as_str())
    {
        return Err(DError::Backup(
            "active store differs from the backup manifest".into(),
        ));
    }
    if v["archive_sha256"].as_str().map(str::to_string) != archive_digest(backup)? {
        return Err(DError::Backup(
            "key archive differs from the backup manifest".into(),
        ));
    }
    let mut listed: BTreeMap<String, String> = BTreeMap::new();
    for f in v["files"].as_array().into_iter().flatten() {
        listed.insert(
            f["name"].as_str().unwrap_or_default().to_string(),
            f["sha256"].as_str().unwrap_or_default().to_string(),
        );
    }
    let mut seen = 0;
    for e in fs::read_dir(segment_dir(backup))? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        let Some(want) = listed.get(&name) else {
            return Err(DError::Backup(format!(
                "{name}: not in the backup manifest"
            )));
        };
        if hex(&sha256_file(&e.path())?) != *want {
            return Err(DError::Backup(format!("{name}: content changed")));
        }
        seen += 1;
    }
    if seen != listed.len() {
        return Err(DError::Backup("backup segment missing".into()));
    }
    for e in fs::read_dir(backup)? {
        let n = e?.file_name().to_string_lossy().to_string();
        if !matches!(
            n.as_str(),
            BACKUP_MANIFEST | "active.sqlite" | "segments" | super::karch::ARCHIVE_FILE
        ) {
            return Err(DError::Backup(format!(
                "{n}: unexpected file in the backup"
            )));
        }
    }
    Ok(BackupState {
        logical_queue: v["logical_queue"].as_str().unwrap_or_default().to_string(),
        epoch_counter: v["epoch_counter"].as_i64().unwrap_or(-1),
        segments: v["segments"].as_i64().unwrap_or(-1),
        head: v["head"].as_str().unwrap_or_default().to_string(),
        journal: v["journal"].as_str().unwrap_or("delete").to_string(),
    })
}

#[derive(Debug, Default, Clone)]
pub struct RestoreReport {
    pub check_us: u128,
    pub verify_us: u128,
    pub stage_us: u128,
    pub total_us: u128,
}

/// Restore `backup` into the new directory `dest`, offline. The published store carries
/// the permanent restore barrier and a fresh epoch, like Format 4's restore; with an
/// anchor it also needs `Anchor::authorize_restore` before it can start an epoch.
pub fn restore_store(
    backup: &Path,
    dest: &Path,
    fault: RestoreFault,
) -> Result<(BackupState, RestoreReport), DError> {
    let start = Instant::now();
    let mut report = RestoreReport::default();
    if fs::symlink_metadata(dest).is_ok() {
        return Err(DError::Backup("restore destination exists".into()));
    }
    let state = read_backup(backup)?;
    report.check_us = start.elapsed().as_micros();
    let t = Instant::now();
    {
        let db =
            Connection::open_with_flags(active_path(backup), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        configure(&db)?;
        super::karch::attach(&db, backup)?;
        if !supported(&db)? {
            return Err(DError::Backup("unsupported store schema".into()));
        }
        let ok: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(DError::Backup("integrity_check failed".into()));
        }
        let r = verify_history_full(backup, &db)?;
        if !r.leftovers.is_empty() {
            return Err(DError::Backup("unexpected files in the backup".into()));
        }
        let (counter, segs): (i64, i64) = db.query_row(
            "SELECT (SELECT epoch_counter FROM d_state WHERE id=1),(SELECT count(*) FROM d_segment)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if counter != state.epoch_counter || segs != state.segments {
            return Err(DError::Backup(
                "backup manifest disagrees with its store".into(),
            ));
        }
    }
    report.verify_us = t.elapsed().as_micros();
    let t = Instant::now();
    let stage = staging_for(dest, "restore-staging")?;
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(segment_dir(&stage))?;
    copy_synced(&active_path(backup), &active_path(&stage))?;
    if super::karch::archive_path(backup).exists() {
        copy_synced(
            &super::karch::archive_path(backup),
            &super::karch::archive_path(&stage),
        )?;
    }
    for e in fs::read_dir(segment_dir(backup))? {
        let e = e?;
        copy_synced(&e.path(), &segment_dir(&stage).join(e.file_name()))?;
    }
    if fault == RestoreFault::AfterStage {
        return Err(DError::Backup("injected crash after staging".into()));
    }
    {
        let mut db = open(&stage)?;
        let tx = write_tx(&mut db)?;
        tx.execute(
            "INSERT INTO employee_queue_restore_quarantine_v1(id) VALUES(1) ON CONFLICT(id) DO NOTHING",
            [],
        )?;
        tx.execute(
            "INSERT INTO employee_queue_coordinator_v1 (id, epoch) VALUES (1, lower(hex(randomblob(16))))
             ON CONFLICT(id) DO UPDATE SET epoch=excluded.epoch",
            [],
        )?;
        tx.commit()?;
        if state.journal == "wal" {
            let m: String = db.query_row("PRAGMA main.journal_mode=WAL", [], |r| r.get(0))?;
            if m != "wal" {
                return Err(DError::Backup("could not restore WAL mode".into()));
            }
        }
        db.close().map_err(|(_, e)| DError::from(e))?;
    }
    require_no_sidecars(&active_path(&stage))?;
    fsync_dir(&segment_dir(&stage))?;
    fsync_dir(&stage)?;
    if fault == RestoreFault::AfterQuarantine {
        return Err(DError::Backup("injected crash after quarantine".into()));
    }
    if fs::symlink_metadata(dest).is_ok() {
        return Err(DError::Backup("restore destination appeared".into()));
    }
    fs::rename(&stage, dest)?;
    if let Some(p) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        fsync_dir(p)?;
    }
    report.stage_us = t.elapsed().as_micros();
    report.total_us = start.elapsed().as_micros();
    Ok((state, report))
}

/// Rollback barrier for a live Format 5 store (ADR G2-FOUNDATION B.1): the Format 5
/// counterpart of `Coordinator::quarantine_restore`. The caller has stopped admission and
/// retired every emitter. This sets the permanent restore barrier and a fresh coordinator
/// epoch in one transaction, so admission, claims, dispatch and retry are refused across
/// restart while all history stays in place for reconciliation. No release API exists.
pub fn quarantine_restore(dir: &Path) -> Result<(), DError> {
    let mut db = open(dir)?;
    {
        let tx = write_tx(&mut db)?;
        tx.execute(
            "INSERT INTO employee_queue_restore_quarantine_v1(id) VALUES(1) ON CONFLICT(id) DO NOTHING",
            [],
        )?;
        tx.execute(
            "INSERT INTO employee_queue_coordinator_v1 (id, epoch) VALUES (1, lower(hex(randomblob(16))))
             ON CONFLICT(id) DO UPDATE SET epoch=excluded.epoch",
            [],
        )?;
        tx.commit()?;
    }
    close_store(db)?;
    Ok(())
}

/// True when the store carries the Format 4 restore barrier.
pub fn restore_quarantined(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM employee_queue_restore_quarantine_v1 WHERE id=1)",
        [],
        |r| r.get(0),
    )
}

impl Anchor {
    /// Owner action in the anchor's own trust domain: accept that the queue was restored
    /// to `state`. The next epoch start accepts that state only if the store carries the
    /// restore barrier, then writes an ordinary anchor over this record.
    pub fn authorize_restore(&self, state: &AnchorState) -> Result<(), DError> {
        self.write_record(state, true)
    }

    /// True when the anchor holds a restore authorization.
    pub fn restore_authorized(&self) -> Result<bool, DError> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Ok(false);
        };
        let v: serde_json::Value = serde_json::from_str(&text)
            .map_err(|_| DError::RollbackSuspected("anchor unreadable".into()))?;
        Ok(v["restore"].as_bool() == Some(true))
    }
}
