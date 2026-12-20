//! Round 9 (D23): admission target observation without a full read per admission.
//!
//! `inc` must return the v1 root bit for bit after any change made through SQLite
//! with the journal triggers in place, must fall back (never accept a stale root)
//! on identity, schema, counter and slice evidence, and its one documented window
//! (a writer that bypasses the triggers and restores the schema cookie) must close
//! within the slice rotation. `check` mode runs every admission through both.

use lensweft_journal::file_identity;
use lensweft_queue::format5::obs::{
    install_target_journal, observe_par, ObsMode, Observer, Persist,
};
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::config::DbConfig;
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

fn target(dir: &Path) -> (PathBuf, String) {
    let p = dir.join("target.sqlite");
    let id = make_target(&p);
    install_target_journal(&Connection::open(&p).unwrap()).unwrap();
    (p, id)
}

fn op_for(rng: &mut Rng) -> Option<String> {
    match rng.below(6) {
        0 => None,
        1 => Some("not json".into()),
        2 => Some(r#"["\u0041x","e"]"#.into()), // escaped: owned parse path
        k => Some(format!(r#"["Q{}","E{}"]"#, k, rng.below(1000))),
    }
}

fn append(t: &Connection, rng: &mut Rng, id: Option<i64>) {
    t.execute(
        "INSERT INTO records(id,business_key,payload,receipt,operation_id) VALUES(?1,?2,?3,?4,?5)",
        params![
            id,
            format!("k{}", rng.below(1 << 20)),
            format!("[\"p\",{}]", rng.below(1 << 30)),
            format!("r{}", rng.next_u64()),
            op_for(rng)
        ],
    )
    .unwrap();
}

fn max_id(t: &Connection) -> i64 {
    t.query_row("SELECT COALESCE(max(id),0) FROM records", [], |r| r.get(0))
        .unwrap()
}

fn assert_same(o: &Observer, p: &Path, id: &str, when: &str) {
    let full = observe(p, id);
    assert!(full.is_some(), "{when}");
    assert_eq!(o.observe(p, id), full, "inc {when}");
    assert_eq!(observe_par(p, id), full, "par {when}");
}

#[test]
fn inc_equals_full_through_random_target_changes() {
    for seed in 1..=6u64 {
        let tmp = tempfile::tempdir().unwrap();
        let (p, id) = target(tmp.path());
        let t = Connection::open(&p).unwrap();
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let o = Observer::with_width(ObsMode::Inc, 8);
        assert_same(&o, &p, &id, "empty");
        for step in 0..400 {
            let m = max_id(&t);
            let what = match rng.below(20) {
                0 if m > 0 => {
                    let r = 1 + rng.below(m as u64) as i64;
                    t.execute("UPDATE records SET payload=payload||'x' WHERE id=?1", [r])
                        .unwrap();
                    "update"
                }
                1 if m > 0 => {
                    let r = 1 + rng.below(m as u64) as i64;
                    t.execute("DELETE FROM records WHERE id=?1", [r]).unwrap();
                    "delete"
                }
                2 if m > 0 => {
                    // REPLACE of the newest record (no id above the high-water mark).
                    t.execute(
                        "INSERT OR REPLACE INTO records(id,business_key,payload,receipt,operation_id) VALUES(?1,'rk','[]','rr',NULL)",
                        [m],
                    )
                    .unwrap();
                    "replace-max"
                }
                3 if m > 2 => {
                    let r = 1 + rng.below(m as u64 - 1) as i64;
                    t.execute(
                        "INSERT OR REPLACE INTO records(id,business_key,payload,receipt,operation_id) VALUES(?1,'rk','[]','rr','[\"Q3\",\"E1\"]')",
                        [r],
                    )
                    .unwrap();
                    "replace-mid"
                }
                4 => {
                    let gap = m + 1 + rng.below(30) as i64;
                    append(&t, &mut rng, Some(gap));
                    "append-gap"
                }
                5 if m > 3 => {
                    // Fill a hole below the high-water mark if one exists.
                    let hole: Option<i64> = t
                        .query_row(
                            "SELECT a.id+1 FROM records a WHERE a.id+1<(SELECT max(id) FROM records)
                             AND NOT EXISTS(SELECT 1 FROM records b WHERE b.id=a.id+1) LIMIT 1",
                            [],
                            |r| r.get(0),
                        )
                        .ok();
                    match hole {
                        Some(h) => append(&t, &mut rng, Some(h)),
                        None => append(&t, &mut rng, None),
                    }
                    "fill-hole"
                }
                6 => {
                    for _ in 0..1 + rng.below(40) {
                        append(&t, &mut rng, None);
                    }
                    "append-many"
                }
                _ => {
                    append(&t, &mut rng, None);
                    "append"
                }
            };
            assert_same(&o, &p, &id, &format!("seed {seed} step {step} {what}"));
        }
        assert!(o.stats.inc.load(Ordering::Relaxed) > 100, "seed {seed}");
    }
}

/// A trigger-bypassing writer that also restores the schema cookie is the one
/// change the counters cannot see; the rotating slice must find it in at most
/// `slices` observations, and until then the stale root is the documented window.
#[test]
fn trigger_bypass_closes_within_slice_rotation() {
    let tmp = tempfile::tempdir().unwrap();
    let (p, id) = target(tmp.path());
    let t = Connection::open(&p).unwrap();
    let mut rng = Rng(7);
    for _ in 0..200 {
        append(&t, &mut rng, None);
    }
    let width = 16;
    let slices = 200usize.div_ceil(width);
    let o = Observer::with_width(ObsMode::Inc, width as i64);
    assert_same(&o, &p, &id, "warm");
    let mut windows = Vec::new();
    for victim in [1i64, 77, 150, 200] {
        // Per-connection trigger switch: no counter moves, no schema change.
        t.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)
            .unwrap();
        t.execute(
            "UPDATE records SET payload=payload||'tamper' WHERE id=?1",
            [victim],
        )
        .unwrap();
        t.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, true)
            .unwrap();
        let full = observe(&p, &id);
        let mut stale = 0;
        while o.observe(&p, &id) != full {
            stale += 1;
            assert!(stale <= slices, "victim {victim} not found within {slices}");
        }
        windows.push(stale);
        assert_eq!(o.observe(&p, &id), full, "stays exact after detection");
    }
    assert!(o.stats.fallback_slice.load(Ordering::Relaxed) >= 4);
    // Drop, change and recreate a trigger: the schema cookie moves, caught at once.
    t.execute_batch(
        "DROP TRIGGER lw_obs_upd; UPDATE records SET payload='dropped' WHERE id=5;
         CREATE TRIGGER lw_obs_upd AFTER UPDATE ON records BEGIN
           UPDATE lw_obs_meta SET foreign_changes=foreign_changes+1 WHERE id=1; END;",
    )
    .unwrap();
    assert_same(&o, &p, &id, "drop/recreate trigger");
    // Same, but the schema cookie restored too: back to the slice window.
    let v: i64 = t
        .query_row("PRAGMA schema_version", [], |r| r.get(0))
        .unwrap();
    t.execute_batch(
        "DROP TRIGGER lw_obs_upd; UPDATE records SET payload='dropped2' WHERE id=9;
         CREATE TRIGGER lw_obs_upd AFTER UPDATE ON records BEGIN
           UPDATE lw_obs_meta SET foreign_changes=foreign_changes+1 WHERE id=1; END;",
    )
    .unwrap();
    t.pragma_update(None, "schema_version", v).unwrap();
    drop(t);
    let full = observe(&p, &id);
    let mut stale = 0;
    while o.observe(&p, &id) != full {
        stale += 1;
        assert!(stale <= slices);
    }
    windows.push(stale);
    println!("bypass windows (observations before detection): {windows:?}, slices {slices}");
}

#[test]
fn rollback_restore_and_replacement_fall_back() {
    let tmp = tempfile::tempdir().unwrap();
    let (p, id) = target(tmp.path());
    let t = Connection::open(&p).unwrap();
    let mut rng = Rng(11);
    for _ in 0..50 {
        append(&t, &mut rng, None);
    }
    let o = Observer::with_width(ObsMode::Inc, 8);
    assert_same(&o, &p, &id, "first");
    let backup = tmp.path().join("backup.sqlite");
    std::fs::copy(&p, &backup).unwrap();
    for _ in 0..30 {
        append(&t, &mut rng, None);
    }
    assert_same(&o, &p, &id, "after appends");
    drop(t);
    // Restore the older copy in place (same inode, so the same identity).
    std::fs::copy(&backup, &p).unwrap();
    assert_eq!(file_identity(&p).unwrap(), id);
    assert_same(&o, &p, &id, "rolled back in place");
    let before = o.stats.fallback_change.load(Ordering::Relaxed);
    // Older copy plus exactly as many new rows as were rolled back: counters match
    // the old cache only if the cache were older; here the cache is the rolled-back
    // state, so append 30 different rows and compare again.
    let t = Connection::open(&p).unwrap();
    for _ in 0..30 {
        append(&t, &mut rng, None);
    }
    assert_same(&o, &p, &id, "rolled back then appended");
    // Replace the file (new inode): both observations refuse the old identity.
    drop(t);
    let other = tmp.path().join("other.sqlite");
    std::fs::copy(&p, &other).unwrap();
    std::fs::rename(&other, &p).unwrap();
    assert_eq!(o.observe(&p, &id), None);
    assert_eq!(observe(&p, &id), None);
    assert!(o.stats.fallback_change.load(Ordering::Relaxed) >= before);
    // Journal removed: always the full read.
    let new_id = file_identity(&p).unwrap();
    let t = Connection::open(&p).unwrap();
    t.execute_batch("DROP TRIGGER lw_obs_ins; DROP TRIGGER lw_obs_upd; DROP TRIGGER lw_obs_del; DROP TABLE lw_obs_meta;")
        .unwrap();
    assert_same(&o, &p, &new_id, "no journal");
    assert!(o.stats.no_journal.load(Ordering::Relaxed) >= 1);
}

/// A restored older copy topped up to the same counter with other rows (the
/// counters alias) is caught by the newest-slice check on the next observation.
#[test]
fn counter_aliasing_is_caught_by_rows_or_slices() {
    let tmp = tempfile::tempdir().unwrap();
    let (p, id) = target(tmp.path());
    let t = Connection::open(&p).unwrap();
    let mut rng = Rng(23);
    for _ in 0..40 {
        append(&t, &mut rng, None);
    }
    let backup = tmp.path().join("b.sqlite");
    std::fs::copy(&p, &backup).unwrap();
    for _ in 0..10 {
        append(&t, &mut rng, None);
    }
    let o = Observer::with_width(ObsMode::Inc, 8);
    assert_same(&o, &p, &id, "cache at 50");
    drop(t);
    std::fs::copy(&backup, &p).unwrap(); // back to 40 rows, counter 40
    let t = Connection::open(&p).unwrap();
    for _ in 0..10 {
        append(&t, &mut rng, None); // 50 rows again, counter 50, other content
    }
    // The cache covers ids 1..50 already; rows 41..50 differ. No id above the mark,
    // counter equal: only a slice check can see it.
    // The newest slice is checked on every observation: caught at once.
    assert_same(&o, &p, &id, "restored and topped up");
    assert!(o.stats.fallback_slice.load(Ordering::Relaxed) >= 1);
}

/// Persisted caches: MAC-checked, bound to the target identity, extended from
/// wherever they were written (an older copy is only more delta rows), and any
/// tampered, foreign or wrongly keyed file is ignored (full read).
#[test]
fn persisted_cache_is_authenticated_and_only_ever_extended() {
    let tmp = tempfile::tempdir().unwrap();
    let (p, id) = target(tmp.path());
    let t = Connection::open(&p).unwrap();
    let mut rng = Rng(31);
    for _ in 0..100 {
        append(&t, &mut rng, None);
    }
    let cdir = tmp.path().join("obs-cache");
    let key = [9u8; 32];
    let observer =
        |k: &[u8]| Observer::with_width(ObsMode::Inc, 16).with_persist(Persist::new(&cdir, k));
    let file = || {
        std::fs::read_dir(&cdir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|e| e == "bin"))
            .unwrap()
    };
    {
        let o = observer(&key);
        assert_same(&o, &p, &id, "first");
        assert_eq!(o.stats.fallback_cold.load(Ordering::Relaxed), 1);
    } // dropped: saved
    let old = std::fs::read(file()).unwrap();
    for _ in 0..20 {
        append(&t, &mut rng, None);
    }
    {
        let o = observer(&key);
        assert_same(&o, &p, &id, "loaded, 20 new rows");
        assert_eq!(o.stats.loaded.load(Ordering::Relaxed), 1);
        assert_eq!(o.stats.fallback_cold.load(Ordering::Relaxed), 0);
        assert_eq!(o.stats.delta_rows.load(Ordering::Relaxed), 20);
    }
    // Replay of the older file: same checks as an old in-memory cache.
    std::fs::write(file(), &old).unwrap();
    {
        let o = observer(&key);
        assert_same(&o, &p, &id, "replayed older cache");
        assert_eq!(o.stats.loaded.load(Ordering::Relaxed), 1);
        assert_eq!(o.stats.delta_rows.load(Ordering::Relaxed), 20);
    }
    // Replayed older cache after the covered rows changed: the change is seen.
    std::fs::write(file(), &old).unwrap();
    t.execute("UPDATE records SET payload='changed' WHERE id=3", [])
        .unwrap();
    {
        let o = observer(&key);
        assert_same(&o, &p, &id, "replay after update");
        assert_eq!(o.stats.inc.load(Ordering::Relaxed), 0);
    }
    // Tampered byte, wrong key, foreign target's cache: rejected, full read.
    let mut bad = std::fs::read(file()).unwrap();
    let mid = bad.len() / 2;
    bad[mid] ^= 1;
    std::fs::write(file(), &bad).unwrap();
    {
        let o = observer(&key);
        assert_same(&o, &p, &id, "tampered");
        assert_eq!(o.stats.load_rejected.load(Ordering::Relaxed), 1);
        assert_eq!(o.stats.fallback_cold.load(Ordering::Relaxed), 1);
    }
    {
        let o = observer(&[8u8; 32]);
        assert_same(&o, &p, &id, "wrong key");
        assert_eq!(o.stats.load_rejected.load(Ordering::Relaxed), 1);
    }
    let other_dir = tmp.path().join("other");
    std::fs::create_dir_all(&other_dir).unwrap();
    let (p2, id2) = target(&other_dir);
    let t2 = Connection::open(&p2).unwrap();
    for _ in 0..100 {
        append(&t2, &mut rng, None);
    }
    {
        let o = observer(&key);
        assert_same(&o, &p2, &id2, "other target");
    }
    let mine = file_name_for(&cdir, &id);
    let theirs = file_name_for(&cdir, &id2);
    std::fs::copy(&theirs, &mine).unwrap();
    {
        let o = observer(&key);
        assert_same(&o, &p, &id, "foreign cache file");
        assert_eq!(o.stats.load_rejected.load(Ordering::Relaxed), 1);
    }
    assert!(
        Persist::new(&cdir, &[1u8; 31]).is_none(),
        "short key refused"
    );
}

fn file_name_for(dir: &Path, id: &str) -> PathBuf {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(id.as_bytes());
    let name: String = h[..12].iter().map(|b| format!("{b:02x}")).collect();
    dir.join(format!("obs-{name}.bin"))
}

// ---------------------------------------------------------------- admission

struct Lab {
    _tmp: tempfile::TempDir,
    target: (PathBuf, String),
    db: Connection,
    c: DCoordinator,
}

fn lab(mode: ObsMode, journal: bool) -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("target.sqlite");
    let id = make_target_with(&p, journal);
    let dir = tmp.path().join("queue");
    create_with(&dir, "lab", 1000, CreateOptions::from_env()).unwrap();
    let mut db = open(&dir).unwrap();
    let (mut c, _) = DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).unwrap();
    c.set_observer(Observer::with_width(mode, 4));
    Lab {
        _tmp: tmp,
        target: (p, id),
        db,
        c,
    }
}

impl Lab {
    fn admit(&mut self, q: &str, n: usize) -> BatchOutcome {
        let (path, id) = self.target.clone();
        let b = OwnedBatch::new(q, &id, q, rows(&format!("{q}-"), n, "1.00"));
        b.with(|b| self.c.admit_batch(&mut self.db, &path, b))
            .unwrap()
    }
    fn finish(&mut self, q: &str, items: usize) {
        let path = self.target.0.clone();
        for _ in 0..items {
            let claim = self
                .c
                .claim_next(&mut self.db, q, "w", 600_000)
                .unwrap()
                .expect("claimable");
            self.c
                .prepare_employee_save(&mut self.db, &claim.lease, &path)
                .unwrap()
                .dispatch(&self.c, &mut self.db, &path)
                .unwrap();
            assert!(matches!(
                self.c
                    .verify_employee_save(&mut self.db, &claim.lease, &path)
                    .unwrap(),
                SaveOutcome::Verified { .. }
            ));
        }
    }
}

/// The same admission script under full, inc and check gives the same outcomes,
/// and check never sees inc and full disagree.
#[test]
fn admission_outcomes_match_full_under_inc_and_check() {
    let script = |mode: ObsMode, journal: bool| -> (Vec<String>, u64, u64) {
        let mut l = lab(mode, journal);
        let mut out = Vec::new();
        let mut log = |o: BatchOutcome| out.push(format!("{o:?}").chars().take(14).collect());
        for k in 0..12 {
            let q = format!("B{k}");
            log(l.admit(&q, 3));
            l.finish(&q, 3);
            if k % 4 == 3 {
                l.c.rotate(&mut l.db, 1000, Fault::None).unwrap();
            }
        }
        let path = l.target.0.clone();
        let t = Connection::open(&path).unwrap();
        // Outside writes: attributed to a finished batch, unattributed, an edit.
        for (sql, undo) in [
            (
                "INSERT INTO records(business_key,payload,receipt,operation_id) VALUES('x','[]','r-x','[\"B1\",\"B1-00000001\"]')",
                "DELETE FROM records WHERE receipt='r-x'",
            ),
            (
                "INSERT INTO records(business_key,payload,receipt,operation_id) VALUES('y','[]','r-y',NULL)",
                "DELETE FROM records WHERE receipt='r-y'",
            ),
            (
                "UPDATE records SET payload=payload||' ' WHERE id=2",
                "UPDATE records SET payload=rtrim(payload) WHERE id=2",
            ),
        ] {
            t.execute(sql, []).unwrap();
            log(l.admit("Z", 1));
            t.execute(undo, []).unwrap();
        }
        log(l.admit("Z", 1));
        let s = &l.c.observer().stats;
        (
            out,
            s.inc.load(Ordering::Relaxed),
            s.check_divergence.load(Ordering::Relaxed),
        )
    };
    let (full, _, _) = script(ObsMode::Full, false);
    let (inc, inc_hits, _) = script(ObsMode::Inc, true);
    let (check, check_hits, div) = script(ObsMode::Check, true);
    let (nojournal, nj_hits, _) = script(ObsMode::Inc, false);
    assert_eq!(full, inc);
    assert_eq!(full, check);
    assert_eq!(full, nojournal);
    assert!(
        inc_hits >= 10 && check_hits >= 10,
        "{inc_hits} {check_hits}"
    );
    assert_eq!(nj_hits, 0);
    assert_eq!(div, 0);
    assert!(
        full.iter()
            .filter(|o| o.starts_with("HoldIncomplete"))
            .count()
            >= 3
    );
}
