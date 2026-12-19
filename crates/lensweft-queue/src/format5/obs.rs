//! Round 9 (D23, EXPERIMENTAL): admission target observation without an
//! O(target records) read on every admission.
//!
//! Admission must compare the target ledger it observes *before* the queue writer
//! with the expected ledger the queue carries. v1 (`observe`) reads every target
//! record on every admission, which is about 1 s at 1M records on the 4-CPU lab
//! host. This module adds lab modes, selected by `F4D_OBS`:
//!
//! * `full` (default): v1, unchanged.
//! * `par`: the same exact full read, with row decoding and per-bucket hashing
//!   spread over threads. Same root bit for bit; still O(N), measured as the floor
//!   of any exact full observation.
//! * `inc`: an exact incremental observation. The coordinator process keeps, per
//!   target, the per-bucket SHA-256 states of the last observation. By default
//!   they live in process memory only. With `F4D_OBS_CACHE=<dir>` and
//!   `F4D_OBS_KEY=<key file>` both set (lab only, see `Persist`), the states are
//!   also saved between processes, each file tagged with HMAC-SHA256 under a key
//!   derived from a key kept outside the queue directory; a file whose tag,
//!   target identity or slice width does not match is ignored (full read). An
//!   older authentic file is an earlier true state and is only extended when
//!   the journal counters below agree with it. The next
//!   observation reads only records with an id above the covered high-water mark,
//!   extends the bucket states and produces the same `ledger_root` the full read
//!   would, provided the target changed only by appends since. That proviso is
//!   checked, inside the same read transaction, against a lab-installed target
//!   journal (`install_target_journal`: a meta row with an insert counter and a
//!   foreign-change counter maintained by triggers), the target's
//!   `PRAGMA schema_version`, its file identity, and one rotating re-hashed id
//!   range ("slice") per observation. Anything unexpected falls back to the full
//!   read, which also rebuilds the cache, so a fallback can only cost time.
//! * `check`: `inc` and `full` both, and the observation is refused (admission
//!   holds) if they ever differ. Oracle and test mode.
//!
//! A target without the journal tables is always read in full.
//!
//! Guarantee boundary (documented in TRUST_MODEL_R9): `inc` is exact against any
//! change made through SQLite with the journal triggers in place, including
//! UPDATE, DELETE, REPLACE and out-of-order inserts. A writer that bypasses the
//! triggers (triggers disabled per connection, `writable_schema`, raw page
//! edits) and also restores `schema_version` and the counters is detected only
//! when the rotating slice covers the changed rows (at most `slices` observations
//! of that target) or when the process restarts (first observation is full).
//! With the persisted cache on, a restart does not force a full read, so that
//! writer is detected only by the rotating slice; a full read happens on a cold
//! or rejected cache, a journal mismatch, or `check` mode.

use super::{bucket_ref, ledger_root};
use lensweft_journal::file_identity;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use sha2::digest::generic_array::GenericArray;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// How admission observes the target ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObsMode {
    Full,
    Par,
    Inc,
    Check,
}

impl ObsMode {
    /// Lab switch `F4D_OBS=full|par|inc|check`; anything else is `full`.
    pub fn from_env() -> Self {
        match super::profile::var("F4D_OBS").as_deref() {
            Ok("par") => Self::Par,
            Ok("inc") => Self::Inc,
            Ok("check") => Self::Check,
            _ => Self::Full,
        }
    }
}

// ------------------------------------------------------------ resumable SHA-256

const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// SHA-256 whose state can be kept between observations and extended later;
/// `finish` is byte-for-byte `Sha256::digest` of everything fed (tested).
#[derive(Clone)]
pub struct Resumable {
    state: [u32; 8],
    buf: [u8; 64],
    fill: usize,
    len: u64,
}

impl Default for Resumable {
    fn default() -> Self {
        Self::new()
    }
}

impl Resumable {
    pub fn new() -> Self {
        Self {
            state: H0,
            buf: [0; 64],
            fill: 0,
            len: 0,
        }
    }
    pub fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        if self.fill > 0 {
            let take = (64 - self.fill).min(data.len());
            self.buf[self.fill..self.fill + take].copy_from_slice(&data[..take]);
            self.fill += take;
            data = &data[take..];
            if self.fill < 64 {
                return;
            }
            sha2::compress256(&mut self.state, &[*GenericArray::from_slice(&self.buf)]);
            self.fill = 0;
        }
        let whole = data.len() / 64 * 64;
        if whole > 0 {
            let blocks: Vec<GenericArray<u8, _>> = data[..whole]
                .as_chunks::<64>()
                .0
                .iter()
                .map(|c| GenericArray::from(*c))
                .collect();
            sha2::compress256(&mut self.state, &blocks);
        }
        let rest = &data[whole..];
        self.buf[..rest.len()].copy_from_slice(rest);
        self.fill = rest.len();
    }
    /// Digest of everything fed so far; the state stays extendable.
    pub fn finish(&self) -> [u8; 32] {
        let mut state = self.state;
        let mut block = [0u8; 128];
        block[..self.fill].copy_from_slice(&self.buf[..self.fill]);
        block[self.fill] = 0x80;
        let total = if self.fill < 56 { 64 } else { 128 };
        block[total - 8..total].copy_from_slice(&(self.len * 8).to_be_bytes());
        let blocks: Vec<GenericArray<u8, _>> = block[..total]
            .as_chunks::<64>()
            .0
            .iter()
            .map(|c| GenericArray::from(*c))
            .collect();
        sha2::compress256(&mut state, &blocks);
        let mut out = [0u8; 32];
        for (o, w) in out.as_chunks_mut::<4>().0.iter_mut().zip(state) {
            *o = w.to_be_bytes();
        }
        out
    }
}

/// The bytes `LedgerBuilder::push` hashes for one record, appended to `out`.
fn encode_row(out: &mut Vec<u8>, id: i64, fields: [&str; 4]) {
    out.extend_from_slice(&id.to_be_bytes());
    for v in fields {
        out.extend_from_slice(&(v.len() as u64).to_be_bytes());
        out.extend_from_slice(v.as_bytes());
    }
}

/// Slice bytes: like `encode_row`, but a NULL operation id differs from "".
fn encode_slice_row(out: &mut Vec<u8>, id: i64, f: [&str; 3], op: Option<&str>) {
    encode_row(out, id, [f[0], f[1], f[2], op.unwrap_or("")]);
    out.push(u8::from(op.is_some()));
}

// ------------------------------------------------------------- target journal

/// Lab target extension that makes appends observable without a full read.
/// Pure SQL, so every SQLite writer of the target maintains it atomically with
/// its own change. Not a production schema change (Owner decision, see D23 in the
/// Round 9 decision register).
pub const TARGET_JOURNAL_SQL: &str = "
CREATE TABLE IF NOT EXISTS lw_obs_meta(
  id INTEGER PRIMARY KEY CHECK(id=1),
  inserts INTEGER NOT NULL,
  foreign_changes INTEGER NOT NULL);
INSERT OR IGNORE INTO lw_obs_meta(id,inserts,foreign_changes)
  VALUES(1,(SELECT count(*) FROM records),0);
CREATE TRIGGER IF NOT EXISTS lw_obs_ins AFTER INSERT ON records BEGIN
  UPDATE lw_obs_meta SET inserts=inserts+1,
    foreign_changes=foreign_changes+(NEW.id<(SELECT max(id) FROM records)) WHERE id=1;
END;
CREATE TRIGGER IF NOT EXISTS lw_obs_upd AFTER UPDATE ON records BEGIN
  UPDATE lw_obs_meta SET foreign_changes=foreign_changes+1 WHERE id=1;
END;
CREATE TRIGGER IF NOT EXISTS lw_obs_del AFTER DELETE ON records BEGIN
  UPDATE lw_obs_meta SET foreign_changes=foreign_changes+1 WHERE id=1;
END;";

pub fn install_target_journal(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(&format!("BEGIN IMMEDIATE;{TARGET_JOURNAL_SQL}COMMIT;"))
}

// ---------------------------------------------------------------------- cache

struct Bucket {
    count: i64,
    hash: Resumable,
    digest: [u8; 32],
}

struct Cache {
    identity: String,
    schema_version: i64,
    inserts: i64,
    foreign: i64,
    /// Highest record id covered (0 for an empty target).
    hw: i64,
    /// Records covered.
    rows: i64,
    buckets: BTreeMap<String, Bucket>,
    /// One resumable digest per id range [k*width+1, (k+1)*width].
    slices: Vec<Resumable>,
    width: i64,
    next_slice: usize,
}

impl fmt::Debug for Cache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cache")
            .field("hw", &self.hw)
            .field("buckets", &self.buckets.len())
            .field("slices", &self.slices.len())
            .finish()
    }
}

/// Why an incremental observation was not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    NoJournal,
    Cold,
    Identity,
    Schema,
    Foreign,
    Counter,
    Slice,
}

/// Counters for the bench and the tests.
#[derive(Debug, Default)]
pub struct ObsStats {
    pub full: AtomicU64,
    pub inc: AtomicU64,
    pub fallback_cold: AtomicU64,
    pub fallback_change: AtomicU64,
    pub fallback_slice: AtomicU64,
    pub no_journal: AtomicU64,
    pub check_divergence: AtomicU64,
    pub loaded: AtomicU64,
    pub load_rejected: AtomicU64,
    pub delta_rows: AtomicU64,
    pub slice_rows: AtomicU64,
}

/// Per-coordinator observation state (process memory, plus the optional
/// authenticated `Persist` cache).
#[derive(Debug)]
pub struct Observer {
    pub mode: ObsMode,
    width: i64,
    caches: Mutex<HashMap<String, Cache>>,
    persist: Option<Persist>,
    pub stats: ObsStats,
}

/// Optional cache persistence between processes (see `Persist`).
pub struct Persist {
    pub dir: std::path::PathBuf,
    key: [u8; 32],
}

impl fmt::Debug for Persist {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Persist").field("dir", &self.dir).finish()
    }
}

impl Persist {
    /// `key` (at least 32 bytes) is kept outside the queue directory; the cache
    /// MAC key is derived from it with its own domain.
    pub fn new(dir: &Path, key: &[u8]) -> Option<Self> {
        (key.len() >= 32).then(|| Self {
            dir: dir.to_path_buf(),
            key: super::integrity::hmac_sha256(key, b"lensweft:f4d:obs-cache-key:v1"),
        })
    }
    /// Lab switches `F4D_OBS_CACHE=<dir>` and `F4D_OBS_KEY=<key file>`.
    pub fn from_env() -> Option<Self> {
        let dir = super::profile::var_os("F4D_OBS_CACHE")?;
        let key = std::fs::read(super::profile::var_os("F4D_OBS_KEY")?).ok()?;
        Self::new(Path::new(&dir), &key)
    }
    fn path(&self, id: &str) -> std::path::PathBuf {
        use sha2::{Digest, Sha256};
        let h = Sha256::digest(id.as_bytes());
        let name: String = h[..12].iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join(format!("obs-{name}.bin"))
    }
}

impl Default for Observer {
    fn default() -> Self {
        Self::new(ObsMode::from_env())
    }
}

fn slice_width() -> i64 {
    super::profile::var("F4D_OBS_SLICE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|w: &i64| *w > 0)
        .unwrap_or(16_384)
}

impl Observer {
    pub fn new(mode: ObsMode) -> Self {
        Self::with_width(mode, slice_width())
    }
    pub fn with_width(mode: ObsMode, width: i64) -> Self {
        Self {
            mode,
            width,
            caches: Mutex::new(HashMap::new()),
            persist: if matches!(mode, ObsMode::Inc | ObsMode::Check) {
                Persist::from_env()
            } else {
                None
            },
            stats: ObsStats::default(),
        }
    }
    /// Set or clear cache persistence (tests and bench).
    pub fn with_persist(mut self, persist: Option<Persist>) -> Self {
        self.persist = persist;
        self
    }
    /// Write every cached target to the persistence directory (atomic replace).
    /// Called when the observer is dropped; a crash just leaves an older cache,
    /// which the next observation extends or rebuilds like any other.
    pub fn save(&self) -> std::io::Result<usize> {
        let Some(p) = &self.persist else {
            return Ok(0);
        };
        let caches = self.caches.lock().expect("observer");
        std::fs::create_dir_all(&p.dir)?;
        for (id, c) in caches.iter() {
            let body = encode_cache(c);
            let mac = super::integrity::hmac_sha256(&p.key, &body);
            let path = p.path(id);
            let tmp = path.with_extension("tmp");
            {
                use std::io::Write;
                let mut f = std::fs::File::create(&tmp)?;
                f.write_all(MAGIC)?;
                f.write_all(&body)?;
                f.write_all(&mac)?;
                f.sync_all()?;
            }
            std::fs::rename(&tmp, &path)?;
        }
        Ok(caches.len())
    }
    fn load(&self, id: &str) -> Option<Cache> {
        let p = self.persist.as_ref()?;
        let bytes = std::fs::read(p.path(id)).ok()?;
        let body = bytes.strip_prefix(MAGIC)?;
        if body.len() < 32 {
            self.stats.load_rejected.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let (body, mac) = body.split_at(body.len() - 32);
        let want = super::integrity::hmac_sha256(&p.key, body);
        if !ct_eq(mac, &want) {
            self.stats.load_rejected.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let c = decode_cache(body)?;
        if c.identity != id || c.width != self.width {
            self.stats.load_rejected.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        self.stats.loaded.fetch_add(1, Ordering::Relaxed);
        Some(c)
    }
    /// Forget every cached target (next observation of each is full).
    pub fn clear(&self) {
        self.caches.lock().expect("observer").clear();
    }

    /// The target ledger root, read before the queue writer; `None` when the
    /// target is not the bound file or cannot be read (admission then holds).
    pub fn observe(&self, target: &Path, id: &str) -> Option<[u8; 32]> {
        match self.mode {
            ObsMode::Full => {
                self.stats.full.fetch_add(1, Ordering::Relaxed);
                super::observe(target, id)
            }
            ObsMode::Par => {
                self.stats.full.fetch_add(1, Ordering::Relaxed);
                observe_par(target, id)
            }
            ObsMode::Inc => self.observe_inc(target, id),
            ObsMode::Check => {
                let inc = self.observe_inc(target, id);
                let full = super::observe(target, id);
                if inc != full {
                    self.stats.check_divergence.fetch_add(1, Ordering::Relaxed);
                    self.clear();
                    if let Some(p) = &self.persist {
                        let _ = std::fs::remove_file(p.path(id));
                    }
                    return None;
                }
                full
            }
        }
    }

    fn observe_inc(&self, target: &Path, id: &str) -> Option<[u8; 32]> {
        if file_identity(target).ok()? != id {
            return None;
        }
        let mut taken = self.caches.lock().expect("observer").remove(id);
        if taken.is_none() {
            taken = self.load(id);
        }
        let db = Connection::open_with_flags(target, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        let tx = db.unchecked_transaction().ok()?;
        let meta: Option<(i64, i64)> = match tx
            .query_row(
                "SELECT inserts, foreign_changes FROM lw_obs_meta WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        {
            Ok(m) => m,
            Err(rusqlite::Error::SqliteFailure(_, Some(m))) if m.contains("no such table") => None,
            Err(_) => return None,
        };
        let Some((inserts, foreign)) = meta else {
            self.stats.no_journal.fetch_add(1, Ordering::Relaxed);
            drop(tx);
            return super::observe(target, id);
        };
        let schema: i64 = tx
            .query_row("PRAGMA schema_version", [], |r| r.get(0))
            .ok()?;
        let reason = match &taken {
            None => Some(Fallback::Cold),
            Some(c) if c.identity != id => Some(Fallback::Identity),
            Some(c) if c.schema_version != schema => Some(Fallback::Schema),
            Some(c) if c.foreign != foreign => Some(Fallback::Foreign),
            Some(c) if c.inserts > inserts => Some(Fallback::Counter),
            Some(_) => None,
        };
        let cache = match (reason, taken) {
            (None, Some(mut c)) => match self.extend(&tx, &mut c, inserts) {
                Ok(()) => {
                    self.stats.inc.fetch_add(1, Ordering::Relaxed);
                    c
                }
                Err(f) => {
                    let counter = match f {
                        Fallback::Slice => &self.stats.fallback_slice,
                        _ => &self.stats.fallback_change,
                    };
                    counter.fetch_add(1, Ordering::Relaxed);
                    match self.rebuild(&tx, id, schema, inserts, foreign) {
                        Some(c) => c,
                        None => {
                            drop(tx);
                            return super::observe(target, id);
                        }
                    }
                }
            },
            (r, _) => {
                let counter = if r == Some(Fallback::Cold) {
                    &self.stats.fallback_cold
                } else {
                    &self.stats.fallback_change
                };
                counter.fetch_add(1, Ordering::Relaxed);
                match self.rebuild(&tx, id, schema, inserts, foreign) {
                    Some(c) => c,
                    None => {
                        drop(tx);
                        return super::observe(target, id);
                    }
                }
            }
        };
        drop(tx);
        let root = root_of(&cache);
        if file_identity(target).ok()? != id {
            return None;
        }
        self.caches
            .lock()
            .expect("observer")
            .insert(id.to_string(), cache);
        Some(root)
    }

    /// Full read inside the caller's transaction, building a fresh cache; `None`
    /// when the target cannot be cached (ids below 1, far-apart ids, bad columns),
    /// and the caller then reads it with the v1 full observation.
    fn rebuild(
        &self,
        tx: &Connection,
        id: &str,
        schema: i64,
        inserts: i64,
        foreign: i64,
    ) -> Option<Cache> {
        self.stats.full.fetch_add(1, Ordering::Relaxed);
        let mut c = Cache {
            identity: id.to_string(),
            schema_version: schema,
            inserts: 0,
            foreign,
            hw: 0,
            rows: 0,
            buckets: BTreeMap::new(),
            slices: Vec::new(),
            width: self.width,
            next_slice: 0,
        };
        let ok = apply_rows(tx, &mut c, i64::MIN, false).ok()?;
        if !ok {
            return None;
        }
        // A full read accepts the trigger's counter as it is now; later steps
        // check that it moves exactly with the appended rows.
        c.inserts = inserts;
        for b in c.buckets.values_mut() {
            b.digest = b.hash.finish();
        }
        Some(c)
    }

    /// Incremental step: delta rows, counter agreement, one slice re-hash.
    fn extend(&self, tx: &Connection, c: &mut Cache, inserts: i64) -> Result<(), Fallback> {
        let before = c.rows;
        let hw = c.hw;
        let ok = apply_rows(tx, c, hw, true).map_err(|_| Fallback::Counter)?;
        let delta = c.rows - before;
        if !ok || delta != inserts - c.inserts {
            return Err(Fallback::Counter);
        }
        self.stats
            .delta_rows
            .fetch_add(delta as u64, Ordering::Relaxed);
        c.inserts = inserts;
        // One rotating slice over the covered range, plus the newest slice (where a
        // restored older copy topped up to the same counter would differ first).
        if !c.slices.is_empty() {
            let k = c.next_slice % c.slices.len();
            c.next_slice = (k + 1) % c.slices.len();
            let tail = c.slices.len() - 1;
            for s in [k, tail] {
                if s == tail && k == tail {
                    break;
                }
                let (lo, hi) = (s as i64 * c.width + 1, (s as i64 + 1) * c.width);
                let (digest, rows) = slice_digest(tx, lo, hi).map_err(|_| Fallback::Slice)?;
                self.stats.slice_rows.fetch_add(rows, Ordering::Relaxed);
                if digest != c.slices[s].finish() {
                    return Err(Fallback::Slice);
                }
            }
        }
        Ok(())
    }
}

/// Read records with id > `after` in id order into the cache; `false` when the
/// rows cannot be cached (a column of the wrong type, an id below 1 or above the
/// slice limit); the caller then falls back to the v1 full read.
fn apply_rows(
    tx: &Connection,
    c: &mut Cache,
    after: i64,
    incremental: bool,
) -> rusqlite::Result<bool> {
    let mut stmt = tx.prepare_cached(
        "SELECT id,business_key,payload,receipt,operation_id FROM records WHERE id>?1 ORDER BY id",
    )?;
    let mut rows = stmt.query([after])?;
    let mut bytes = Vec::with_capacity(512);
    let mut touched: Vec<String> = Vec::new();
    while let Some(row) = rows.next()? {
        let rid: i64 = row.get(0)?;
        let (Ok(key), Ok(payload), Ok(receipt)) = (
            row.get_ref(1)?.as_str(),
            row.get_ref(2)?.as_str(),
            row.get_ref(3)?.as_str(),
        ) else {
            return Ok(false);
        };
        let Ok(op) = row.get_ref(4)?.as_str_or_null() else {
            return Ok(false);
        };
        if rid < 1 || rid <= c.hw || (rid - 1) / c.width >= MAX_SLICES {
            return Ok(false);
        }
        let bucket = bucket_ref(op);
        bytes.clear();
        encode_row(&mut bytes, rid, [key, payload, receipt, op.unwrap_or("")]);
        let b = match c.buckets.get_mut(bucket.as_ref()) {
            Some(b) => b,
            None => c
                .buckets
                .entry(bucket.to_string())
                .or_insert_with(|| Bucket {
                    count: 0,
                    hash: Resumable::new(),
                    digest: [0; 32],
                }),
        };
        b.count += 1;
        b.hash.update(&bytes);
        if incremental {
            touched.push(bucket.into_owned());
        }
        let k = ((rid - 1) / c.width) as usize;
        while c.slices.len() <= k {
            let mut r = Resumable::new();
            r.update(b"lensweft:f4d:obs-slice:v1");
            c.slices.push(r);
        }
        bytes.clear();
        encode_slice_row(&mut bytes, rid, [key, payload, receipt], op);
        c.slices[k].update(&bytes);
        c.hw = rid;
        c.rows += 1;
    }
    for t in touched {
        if let Some(b) = c.buckets.get_mut(&t) {
            b.digest = b.hash.finish();
        }
    }
    Ok(true)
}

/// Ids spread wider than this many slices are not cached (always read in full).
const MAX_SLICES: i64 = 1 << 16;

fn slice_digest(tx: &Connection, lo: i64, hi: i64) -> rusqlite::Result<([u8; 32], u64)> {
    let mut stmt = tx.prepare_cached(
        "SELECT id,business_key,payload,receipt,operation_id FROM records WHERE id BETWEEN ?1 AND ?2 ORDER BY id",
    )?;
    let mut rows = stmt.query([lo, hi])?;
    let mut r = Resumable::new();
    r.update(b"lensweft:f4d:obs-slice:v1");
    let mut bytes = Vec::with_capacity(512);
    let mut n = 0u64;
    while let Some(row) = rows.next()? {
        let op = row.get_ref(4)?.as_str_or_null()?;
        bytes.clear();
        encode_slice_row(
            &mut bytes,
            row.get(0)?,
            [
                row.get_ref(1)?.as_str()?,
                row.get_ref(2)?.as_str()?,
                row.get_ref(3)?.as_str()?,
            ],
            op,
        );
        r.update(&bytes);
        n += 1;
    }
    Ok((r.finish(), n))
}

/// `ledger_root` over the cached buckets without copying them (same bytes; the
/// map is already in bucket order). Tested against `ledger_root` in `r9_obs`.
fn root_of(c: &Cache) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"lensweft:f4d:ledger-root:v1");
    for (bucket, b) in &c.buckets {
        hash.update((bucket.len() as u64).to_be_bytes());
        hash.update(bucket.as_bytes());
        hash.update(b.count.to_be_bytes());
        hash.update(b.digest);
    }
    hash.finalize().into()
}

impl Drop for Observer {
    fn drop(&mut self) {
        let _ = self.save();
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ------------------------------------------------------------ cache encoding

const MAGIC: &[u8] = b"LWOBS\x01\x00\x00";

fn put_i64(out: &mut Vec<u8>, v: i64) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn put_bytes(out: &mut Vec<u8>, v: &[u8]) {
    out.extend_from_slice(&(v.len() as u64).to_be_bytes());
    out.extend_from_slice(v);
}
fn put_hash(out: &mut Vec<u8>, h: &Resumable) {
    for w in h.state {
        out.extend_from_slice(&w.to_be_bytes());
    }
    out.extend_from_slice(&h.len.to_be_bytes());
    out.push(h.fill as u8);
    out.extend_from_slice(&h.buf[..h.fill]);
}

fn encode_cache(c: &Cache) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + c.buckets.len() * 128);
    put_bytes(&mut out, c.identity.as_bytes());
    for v in [
        c.schema_version,
        c.inserts,
        c.foreign,
        c.hw,
        c.rows,
        c.width,
        c.next_slice as i64,
        c.slices.len() as i64,
    ] {
        put_i64(&mut out, v);
    }
    for s in &c.slices {
        put_hash(&mut out, s);
    }
    put_i64(&mut out, c.buckets.len() as i64);
    for (name, b) in &c.buckets {
        put_bytes(&mut out, name.as_bytes());
        put_i64(&mut out, b.count);
        out.extend_from_slice(&b.digest);
        put_hash(&mut out, &b.hash);
    }
    out
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        (self.0.len() >= n).then(|| {
            let (a, b) = self.0.split_at(n);
            self.0 = b;
            a
        })
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = usize::try_from(self.i64()?).ok()?;
        self.take(n)
    }
    fn hash(&mut self) -> Option<Resumable> {
        let mut state = [0u32; 8];
        for w in &mut state {
            *w = u32::from_be_bytes(self.take(4)?.try_into().ok()?);
        }
        let len = u64::from_be_bytes(self.take(8)?.try_into().ok()?);
        let fill = self.take(1)?[0] as usize;
        if fill >= 64 || len % 64 != fill as u64 {
            return None;
        }
        let mut buf = [0u8; 64];
        buf[..fill].copy_from_slice(self.take(fill)?);
        Some(Resumable {
            state,
            buf,
            fill,
            len,
        })
    }
}

fn decode_cache(body: &[u8]) -> Option<Cache> {
    let mut r = Reader(body);
    let identity = String::from_utf8(r.bytes()?.to_vec()).ok()?;
    let mut v = [0i64; 8];
    for x in &mut v {
        *x = r.i64()?;
    }
    let [schema_version, inserts, foreign, hw, rows, width, next_slice, nslices] = v;
    if width < 1 || !(0..=MAX_SLICES).contains(&nslices) || next_slice < 0 {
        return None;
    }
    let mut slices = Vec::with_capacity(nslices as usize);
    for _ in 0..nslices {
        slices.push(r.hash()?);
    }
    let nb = r.i64()?;
    let mut buckets = BTreeMap::new();
    for _ in 0..nb {
        let name = String::from_utf8(r.bytes()?.to_vec()).ok()?;
        let count = r.i64()?;
        let digest: [u8; 32] = r.take(32)?.try_into().ok()?;
        let hash = r.hash()?;
        if buckets
            .insert(
                name,
                Bucket {
                    count,
                    hash,
                    digest,
                },
            )
            .is_some()
        {
            return None;
        }
    }
    if !r.0.is_empty() {
        return None;
    }
    Some(Cache {
        identity,
        schema_version,
        inserts,
        foreign,
        hw,
        rows,
        buckets,
        slices,
        width,
        next_slice: next_slice as usize,
    })
}

// ----------------------------------------------------------- exact parallel

/// Exact full observation with decoding and hashing spread over threads (same
/// root as `super::observe`). One SQLite reader thread; `F4D_OBS_THREADS`
/// workers (default 4).
pub fn observe_par(target: &Path, id: &str) -> Option<[u8; 32]> {
    use std::sync::mpsc;
    if file_identity(target).ok()? != id {
        return None;
    }
    let workers: usize = super::profile::var("F4D_OBS_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|n: &usize| *n > 0)
        .unwrap_or(4);
    // A chunk is a run of consecutive rows, copied raw.
    type Raw = (i64, String, String, String, Option<String>);
    const CHUNK: usize = 4096;
    let db = Connection::open_with_flags(target, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let tx = db.unchecked_transaction().ok()?;
    // Phase 1: decode buckets and encode bytes per chunk, in parallel with reading.
    type Piece = BTreeMap<String, (i64, Vec<u8>)>;
    let result: Option<Vec<(usize, Piece)>> = std::thread::scope(|s| {
        let (out_tx, out_rx) = mpsc::channel::<(usize, Piece)>();
        let mut senders = Vec::new();
        for _ in 0..workers {
            let (wtx, wrx) = mpsc::sync_channel::<(usize, Vec<Raw>)>(4);
            senders.push(wtx);
            let out = out_tx.clone();
            s.spawn(move || {
                for (k, rows) in wrx {
                    let mut piece: Piece = BTreeMap::new();
                    for (rid, key, payload, receipt, op) in &rows {
                        let bucket = bucket_ref(op.as_deref());
                        let e = piece
                            .entry(bucket.into_owned())
                            .or_insert_with(|| (0, Vec::new()));
                        e.0 += 1;
                        encode_row(
                            &mut e.1,
                            *rid,
                            [key, payload, receipt, op.as_deref().unwrap_or("")],
                        );
                    }
                    if out.send((k, piece)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(out_tx);
        let read = (|| -> rusqlite::Result<()> {
            let mut stmt = tx.prepare(
                "SELECT id,business_key,payload,receipt,operation_id FROM records ORDER BY id",
            )?;
            let mut rows = stmt.query([])?;
            let mut chunk = Vec::with_capacity(CHUNK);
            let mut k = 0usize;
            while let Some(row) = rows.next()? {
                chunk.push((
                    row.get(0)?,
                    row.get_ref(1)?.as_str()?.to_owned(),
                    row.get_ref(2)?.as_str()?.to_owned(),
                    row.get_ref(3)?.as_str()?.to_owned(),
                    row.get_ref(4)?.as_str_or_null()?.map(str::to_owned),
                ));
                if chunk.len() == CHUNK {
                    let full = std::mem::replace(&mut chunk, Vec::with_capacity(CHUNK));
                    let _ = senders[k % workers].send((k, full));
                    k += 1;
                }
            }
            if !chunk.is_empty() {
                let _ = senders[k % workers].send((k, chunk));
            }
            Ok(())
        })();
        drop(senders);
        let pieces: Vec<(usize, Piece)> = out_rx.into_iter().collect();
        read.ok().map(|()| pieces)
    });
    let mut pieces = result?;
    drop(tx);
    pieces.sort_unstable_by_key(|p| p.0);
    // Phase 2: per bucket, hash its pieces in chunk order; buckets in parallel.
    let mut per: BTreeMap<String, (i64, Vec<Vec<u8>>)> = BTreeMap::new();
    for (_, piece) in pieces {
        for (bucket, (n, bytes)) in piece {
            let e = per.entry(bucket).or_insert_with(|| (0, Vec::new()));
            e.0 += n;
            e.1.push(bytes);
        }
    }
    let entries: Vec<(String, (i64, Vec<Vec<u8>>))> = per.into_iter().collect();
    let digests: Vec<[u8; 32]> = std::thread::scope(|s| {
        let per_thread = entries.len().div_ceil(workers).max(1);
        let handles: Vec<_> = entries
            .chunks(per_thread)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .map(|(_, (_, parts))| {
                            use sha2::{Digest, Sha256};
                            let mut h = Sha256::new();
                            for p in parts {
                                h.update(p);
                            }
                            h.finalize().into()
                        })
                        .collect::<Vec<[u8; 32]>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("hash worker"))
            .collect()
    });
    let map: BTreeMap<String, (i64, [u8; 32])> = entries
        .into_iter()
        .zip(digests)
        .map(|((k, (n, _)), d)| (k, (n, d)))
        .collect();
    let root = ledger_root(&map);
    (file_identity(target).ok()? == id).then_some(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn resumable_matches_sha256() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 31 % 251) as u8).collect();
        for cut in [0usize, 1, 55, 56, 63, 64, 65, 127, 128, 500, 1000] {
            for len in [0usize, 1, 55, 56, 64, 119, 120, 1000] {
                let len = len.min(data.len());
                let cut = cut.min(len);
                let mut r = Resumable::new();
                r.update(&data[..cut]);
                let mid = r.finish();
                assert_eq!(mid, <[u8; 32]>::from(Sha256::digest(&data[..cut])));
                r.update(&data[cut..len]);
                assert_eq!(
                    r.finish(),
                    <[u8; 32]>::from(Sha256::digest(&data[..len])),
                    "cut {cut} len {len}"
                );
            }
        }
    }
}
