//! Round 6 (R6-A): schedules of the full relational reference audit.
//!
//! Every variant runs, for every history segment it is given, exactly the checks of
//! `audit_history_segment` in the same order: the verbatim Format 4 audit on the segment,
//! the header, the per-batch ledgers recomputed from the segment's own rows, every batch
//! against its carried key (all thirteen fields equal), and the batch count. Nothing is
//! cached across epochs and nothing is skipped; only how the carried keys are read and how
//! segments are spread over threads changes.
//!
//! * `v1`: the Round 5 code (one indexed point read of the active store per batch).
//! * `v2`: the sealed carried keys and segment batch counts are read once, inside the same
//!   epoch transaction, into memory, and compared field by field with SQL `=` semantics.
//! * `F4D_REL_THREADS=n`: segments are audited by up to `n` threads, each with its own
//!   read-only connection per segment; all segments below the first failure are audited,
//!   so the error returned is the one the serial loop would return (lowest sequence).
//! * `F4D_REL_MMAP=1`: segment connections read through mmap instead of the page cache copy.

use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelMode {
    V1,
    V2,
}

#[derive(Clone, Copy, Debug)]
pub struct RelConfig {
    pub mode: RelMode,
    pub threads: usize,
    pub mmap: bool,
}

impl RelConfig {
    pub fn from_env() -> Self {
        let mode = match super::profile::var("F4D_REL").ok().as_deref() {
            Some("v2") => RelMode::V2,
            _ => RelMode::V1,
        };
        let threads = super::profile::var("F4D_REL_THREADS")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|n: &usize| *n >= 1)
            .unwrap_or(1);
        let mmap = super::profile::var("F4D_REL_MMAP").ok().as_deref() == Some("1");
        Self {
            mode,
            threads,
            mmap,
        }
    }
}

/// Summed per-phase time (nanoseconds, over all threads) plus wall time of the audit.
#[derive(Debug, Default)]
pub struct RelPhases {
    pub load_ns: u64,
    pub open_ns: AtomicU64,
    pub f4_ns: AtomicU64,
    pub header_ns: AtomicU64,
    pub ledger_ns: AtomicU64,
    pub keys_ns: AtomicU64,
    pub segments: AtomicUsize,
    pub wall_ns: u64,
}

struct SealedKey {
    target: String,
    process: String,
    intent: String,
    period: String,
    source: Vec<u8>,
    request: Vec<u8>,
    item_count: i64,
    item_lo: i64,
    item_hi: i64,
    seq: Option<i64>,
    ledger_count: Option<i64>,
    ledger_sha: Option<Vec<u8>>,
}

struct Carried {
    keys: HashMap<String, SealedKey>,
    counts: HashMap<i64, i64>,
}

fn load_carried(active: &Connection) -> rusqlite::Result<Carried> {
    let mut keys = HashMap::new();
    let mut stmt = active.prepare(&super::karch::kq(
        active,
        "SELECT queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,
                item_count,item_lo,item_hi,segment_seq,ledger_count,ledger_sha256
           FROM d_batch_key INDEXED BY d_batch_key_state WHERE state='sealed'",
    )?)?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        keys.insert(
            r.get::<_, String>(0)?,
            SealedKey {
                target: r.get(1)?,
                process: r.get(2)?,
                intent: r.get(3)?,
                period: r.get(4)?,
                source: r.get(5)?,
                request: r.get(6)?,
                item_count: r.get(7)?,
                item_lo: r.get(8)?,
                item_hi: r.get(9)?,
                seq: r.get(10)?,
                ledger_count: r.get(11)?,
                ledger_sha: r.get(12)?,
            },
        );
    }
    let mut counts = HashMap::new();
    let mut stmt = active.prepare("SELECT seq,batch_count FROM d_segment")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        counts.insert(r.get::<_, i64>(0)?, r.get::<_, i64>(1)?);
    }
    Ok(Carried { keys, counts })
}

fn open_seg(path: &Path, mmap: bool) -> Result<Connection, DError> {
    let db = open_segment(path)?;
    if mmap {
        db.pragma_update(None, "mmap_size", 1_i64 << 30)?;
    }
    Ok(db)
}

fn ns(t: Instant) -> u64 {
    t.elapsed().as_nanos() as u64
}

/// Phases of the segment-local checks shared by both modes: open, F4 audit, header, ledgers.
fn segment_prefix(
    path: &Path,
    seq: i64,
    cfg: RelConfig,
    ph: &RelPhases,
) -> Result<(Connection, BTreeMap<String, (i64, [u8; 32])>), DError> {
    let t = Instant::now();
    let seg = open_seg(path, cfg.mmap)?;
    seg.execute_batch("BEGIN")?;
    ph.open_ns.fetch_add(ns(t), Ordering::Relaxed);
    let ledgers = segment_local(&seg, seq, ph)?;
    Ok((seg, ledgers))
}

/// F4 audit, header and ledgers of one opened segment.
fn segment_local(
    seg: &Connection,
    seq: i64,
    ph: &RelPhases,
) -> Result<BTreeMap<String, (i64, [u8; 32])>, DError> {
    let t = Instant::now();
    if seg.prepare(F4_AUDIT)?.exists([])? {
        return Err(DError::SegmentIntegrity(format!(
            "segment {seq}: relational audit failed"
        )));
    }
    ph.f4_ns.fetch_add(ns(t), Ordering::Relaxed);
    let t = Instant::now();
    let (hseq, kind): (i64, String) =
        seg.query_row("SELECT seq,kind FROM d_segment_header", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    if hseq != seq || kind != "history" {
        return Err(DError::SegmentIntegrity(format!(
            "segment {seq}: header mismatch"
        )));
    }
    ph.header_ns.fetch_add(ns(t), Ordering::Relaxed);
    let t = Instant::now();
    let ledgers = segment_ledgers(seg)?;
    ph.ledger_ns.fetch_add(ns(t), Ordering::Relaxed);
    Ok(ledgers)
}

const SEG_BATCHES: &str = "SELECT queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,
        (SELECT min(id) FROM employee_work_item_v1 i WHERE i.queue_id=b.queue_id),(SELECT max(id) FROM employee_work_item_v1 i WHERE i.queue_id=b.queue_id)
        FROM employee_batch_v1 b";

fn empty_digest() -> [u8; 32] {
    Sha256::new().finalize().into()
}

/// v2: the same audit with the carried keys compared in memory.
fn audit_v2(
    path: &Path,
    seq: i64,
    carried: &std::sync::OnceLock<Carried>,
    cfg: RelConfig,
    ph: &RelPhases,
) -> Result<(), DError> {
    let (seg, ledgers) = segment_prefix(path, seq, cfg, ph)?;
    // The carried keys are read on the epoch connection while the first segments are
    // audited locally; every comparison waits for the complete set.
    compare_keys(&seg, seq, &ledgers, carried.wait(), ph)
}

/// Every batch of the segment against its carried key, then the batch count.
fn compare_keys(
    seg: &Connection,
    seq: i64,
    ledgers: &BTreeMap<String, (i64, [u8; 32])>,
    c: &Carried,
    ph: &RelPhases,
) -> Result<(), DError> {
    let t = Instant::now();
    let empty = empty_digest();
    let mut stmt = seg.prepare(SEG_BATCHES)?;
    let mut rows = stmt.query([])?;
    let mut n = 0_i64;
    while let Some(row) = rows.next()? {
        n += 1;
        let txt = |i| -> rusqlite::Result<&str> { Ok(row.get_ref(i)?.as_str()?) };
        let blob = |i| -> rusqlite::Result<&[u8]> { Ok(row.get_ref(i)?.as_blob()?) };
        let q = txt(0)?;
        let (lc, ld) = ledgers.get(q).map_or((0, &empty), |(c, d)| (*c, d));
        // Same column types as the v1 parameters (`String`, `Vec<u8>`, `i64`); a NULL
        // min/max fails the type read in both versions.
        let target = txt(1)?;
        let process = txt(2)?;
        let intent = txt(3)?;
        let period = txt(4)?;
        let source = blob(5)?;
        let request = blob(6)?;
        let count: i64 = row.get(7)?;
        let lo: i64 = row.get(8)?;
        let hi: i64 = row.get(9)?;
        // SQL `=` on a NULL column is never true, so a NULL carried field is a mismatch.
        let ok = c.keys.get(q).is_some_and(|k| {
            k.seq == Some(seq)
                && k.target == target
                && k.process == process
                && k.intent == intent
                && k.period == period
                && k.source == source
                && k.request == request
                && k.item_count == count
                && k.item_lo == lo
                && k.item_hi == hi
                && k.ledger_count == Some(lc)
                && k.ledger_sha.as_deref() == Some(&ld[..])
        });
        if !ok {
            return Err(DError::SegmentIntegrity(format!(
                "segment {seq}: batch {q} disagrees with its carried key"
            )));
        }
    }
    let expected = *c
        .counts
        .get(&seq)
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    if n != expected {
        return Err(DError::SegmentIntegrity(format!(
            "segment {seq}: batch count"
        )));
    }
    ph.keys_ns.fetch_add(ns(t), Ordering::Relaxed);
    ph.segments.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// v1 with phase timing: identical statements to `audit_history_segment`.
fn audit_v1(
    path: &Path,
    seq: i64,
    active: &Connection,
    cfg: RelConfig,
    ph: &RelPhases,
) -> Result<(), DError> {
    let (seg, ledgers) = segment_prefix(path, seq, cfg, ph)?;
    let t = Instant::now();
    let mut stmt = seg.prepare(SEG_BATCHES)?;
    let mut rows = stmt.query([])?;
    let mut probe = active.prepare_cached(&super::karch::kq(
        active,
        "SELECT EXISTS(SELECT 1 FROM d_batch_key WHERE queue_id=?1 AND state='sealed' AND segment_seq=?2
           AND target_file_id=?3 AND process_id=?4 AND intent_id=?5 AND period_id=?6 AND source_sha256=?7
           AND request_sha256=?8 AND item_count=?9 AND item_lo=?10 AND item_hi=?11 AND ledger_count=?12 AND ledger_sha256=?13)",
    )?
    )?;
    let mut n = 0;
    while let Some(row) = rows.next()? {
        n += 1;
        let q: String = row.get(0)?;
        let (lc, ld) = ledgers.get(&q).cloned().unwrap_or((0, empty_digest()));
        let ok: bool = probe.query_row(
            params![
                q,
                seq,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Vec<u8>>(5)?,
                row.get::<_, Vec<u8>>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, i64>(9)?,
                lc,
                ld.to_vec()
            ],
            |r| r.get(0),
        )?;
        if !ok {
            return Err(DError::SegmentIntegrity(format!(
                "segment {seq}: batch {q} disagrees with its carried key"
            )));
        }
    }
    let expected: i64 = active.query_row(
        "SELECT batch_count FROM d_segment WHERE seq=?1",
        [seq],
        |r| r.get(0),
    )?;
    if n != expected {
        return Err(DError::SegmentIntegrity(format!(
            "segment {seq}: batch count"
        )));
    }
    ph.keys_ns.fetch_add(ns(t), Ordering::Relaxed);
    ph.segments.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// Audit `jobs` (path, seq), in ascending sequence order, under `cfg`. Returns the error the
/// serial loop would return: the failure of the lowest sequence.
pub fn audit_all(
    active: &Connection,
    jobs: &[(PathBuf, i64)],
    cfg: RelConfig,
) -> Result<RelPhases, DError> {
    let start = Instant::now();
    let mut ph = RelPhases::default();
    if cfg.mode == RelMode::V1 || jobs.is_empty() {
        // v1 reads the active store per batch, so it stays on the epoch connection.
        for (p, s) in jobs {
            audit_v1(p, *s, active, cfg, &ph)?;
        }
        ph.wall_ns = ns(start);
        return Ok(ph);
    }
    let threads = cfg.threads.min(jobs.len());
    let carried = std::sync::OnceLock::new();
    if threads <= 1 {
        let t = Instant::now();
        let _ = carried.set(load_carried(active)?);
        ph.load_ns = ns(t);
        for (p, s) in jobs {
            audit_v2(p, *s, &carried, cfg, &ph)?;
        }
        ph.wall_ns = ns(start);
        return Ok(ph);
    }
    let next = AtomicUsize::new(0);
    // Index into `jobs` of the lowest failure so far; jobs above it are skipped.
    let stop = AtomicI64::new(i64::MAX);
    let first: Mutex<Option<(usize, DError)>> = Mutex::new(None);
    let work = || loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        if i >= jobs.len() || (i as i64) > stop.load(Ordering::Relaxed) {
            break;
        }
        let (p, s) = &jobs[i];
        if let Err(e) = audit_v2(p, *s, &carried, cfg, &ph) {
            stop.fetch_min(i as i64, Ordering::Relaxed);
            let mut f = first.lock().expect("audit lock");
            if f.as_ref().is_none_or(|(j, _)| i < *j) {
                *f = Some((i, e));
            }
        }
    };
    let mut load_err = None;
    let mut load_ns = 0;
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(work);
        }
        // The epoch connection is not shared across threads: this thread reads the
        // carried keys, then joins the workers.
        let t = Instant::now();
        match load_carried(active) {
            Ok(c) => {
                let _ = carried.set(c);
                load_ns = ns(t);
                work();
            }
            Err(e) => {
                // Unblock waiting workers with an empty set (every compare fails), then
                // report the load error itself.
                stop.store(-1, Ordering::Relaxed);
                let _ = carried.set(Carried {
                    keys: HashMap::new(),
                    counts: HashMap::new(),
                });
                load_err = Some(e);
            }
        }
    });
    ph.load_ns = load_ns;
    ph.wall_ns = ns(start);
    if let Some(e) = load_err {
        return Err(e.into());
    }
    match first.into_inner().expect("audit lock") {
        Some((_, e)) => Err(e),
        None => Ok(ph),
    }
}

/// Round 6 (R6-A): process-wide SQLite setting for parallel audits. With
/// `F4D_SQLITE_MEMSTATUS=0` the allocation statistics (one global mutex taken on every
/// allocation) are turned off before SQLite initialises. Changes no result, only contention.
/// Returns whether the setting was applied (it must run before the first connection).
pub fn tune_process() -> bool {
    if super::profile::var("F4D_SQLITE_MEMSTATUS").ok().as_deref() != Some("0") {
        return false;
    }
    // SAFETY: called once at process start, before any connection exists, as
    // sqlite3_config requires; the argument type matches SQLITE_CONFIG_MEMSTATUS (int).
    unsafe {
        rusqlite::ffi::sqlite3_config(rusqlite::ffi::SQLITE_CONFIG_MEMSTATUS, 0 as std::ffi::c_int)
            == rusqlite::ffi::SQLITE_OK
    }
}

/// Append one line of phase times when `F4D_REL_PHASES` names a file.
pub fn record(cfg: RelConfig, ph: &RelPhases) {
    let Ok(path) = super::profile::var("F4D_REL_PHASES") else {
        return;
    };
    let line = format!(
        "{:?},{},{},{},{},{},{},{},{},{},{}\n",
        cfg.mode,
        cfg.threads,
        cfg.mmap as u8,
        ph.segments.load(Ordering::Relaxed),
        ph.wall_ns / 1000,
        ph.load_ns / 1000,
        ph.open_ns.load(Ordering::Relaxed) / 1000,
        ph.f4_ns.load(Ordering::Relaxed) / 1000,
        ph.header_ns.load(Ordering::Relaxed) / 1000,
        ph.ledger_ns.load(Ordering::Relaxed) / 1000,
        ph.keys_ns.load(Ordering::Relaxed) / 1000,
    );
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

// ------------------------------------------------------------------ R6 pipeline

/// `F4D_EPOCH_PIPE=1`: run the full relational epoch as one read of each segment.
pub fn pipe_enabled() -> bool {
    super::profile::var("F4D_EPOCH_PIPE").ok().as_deref() == Some("1")
}

/// Per-thread outcome of the pipelined epoch, merged after the join.
#[derive(Default)]
struct PipeErrs {
    /// (index in directory order, error) of hash or read failures.
    hash: Option<(usize, DError)>,
    /// (sequence, error) of header failures.
    header: Option<(i64, DError)>,
    /// (sequence, error) of relational failures.
    rel: Option<(i64, DError)>,
}

/// Bytes the pipeline hashes: the stored frame of a compressed image, or the plain image.
enum Bytes<'a> {
    Stored(Vec<u8>),
    Image(rusqlite::serialize::Data<'a>),
}
impl Bytes<'_> {
    fn as_slice(&self) -> &[u8] {
        match self {
            Bytes::Stored(v) => v,
            Bytes::Image(d) => d,
        }
    }
}

fn keep_low<K: Ord + Copy>(slot: &mut Option<(K, DError)>, k: K, e: DError) {
    if slot.as_ref().is_none_or(|(k0, _)| k < *k0) {
        *slot = Some((k, e));
    }
}

/// Read one file of known length into a read-only in-memory database. Returns `None` when
/// the file is shorter or longer than the length checked by the caller (content changed).
/// Round 7 (R7-A): a compressed sealed image is returned with its stored bytes, which are
/// what the manifest hashes; the database holds the image decoded from exactly those bytes.
type Loaded = (Connection, Option<Vec<u8>>, Option<DError>);

fn load_segment(path: &Path, len: u64) -> Result<Option<Loaded>, DError> {
    use std::io::Read;
    let mut f = fs::File::open(path)?;
    let mut head = [0u8; 4];
    let peek = len >= 4 && {
        f.read_exact(&mut head)?;
        sealimg::is_compressed(&head)
    };
    if peek {
        let mut stored = Vec::with_capacity(len as usize);
        stored.extend_from_slice(&head);
        f.take(len + 1 - 4).read_to_end(&mut stored)?;
        if stored.len() as u64 != len {
            return Ok(None);
        }
        // A frame that does not decode is reported where the serial order reports it: after
        // the digest check (a recatalogued frame passes it) and at the header binding,
        // which is where the serial path opens the image.
        return Ok(Some(match sealimg::decode(&stored) {
            Ok(img) => (sealimg::open_image(&img)?, Some(stored), None),
            Err(e) => (Connection::open_in_memory()?, Some(stored), Some(e)),
        }));
    }
    let mut f = fs::File::open(path)?;
    let mut db = Connection::open_in_memory()?;
    if db
        .deserialize_read_exact(rusqlite::MAIN_DB, &mut f, len as usize, true)
        .is_err()
    {
        return Ok(None);
    }
    let mut extra = [0u8; 1];
    if f.read(&mut extra)? != 0 {
        return Ok(None);
    }
    db.pragma_update(None, "query_only", true)?;
    Ok(Some((db, None, None)))
}

/// Round 6 (R6-A/C): the full relational epoch with every live segment read once.
///
/// Each worker reads a file into memory, hashes exactly those bytes, compares the digest
/// with the manifest and only then hands the same bytes to SQLite (read-only, in memory)
/// for the header binding and, for history, the relational audit: no check reads the file
/// a second time, so nothing can change between the hash and the audit. The epoch
/// connection meanwhile runs the store-wide checks (carried-key audit, commitments, target
/// ledgers) and reads the carried keys. Every check of the serial order runs; the error
/// returned is the first one that order would return (rehash, missing files, key audit,
/// commitments, headers, target ledgers, relational audit).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_pipe(
    db: &Connection,
    jobs: &[rehash::Job],
    expected: &BTreeMap<String, ManifestRow>,
    logical: &str,
    rows: &[ManifestRow],
    missing: Option<(usize, usize)>,
    report: &mut EpochReport,
) -> Result<(), DError> {
    let start = Instant::now();
    let cfg = RelConfig::from_env();
    let threads = cfg.threads.max(1);
    let engine = mbsha::engine();
    let group = if engine == mbsha::Engine::Sha2 { 1 } else { 8 };
    let groups: Vec<std::ops::Range<usize>> = (0..jobs.len())
        .step_by(group)
        .map(|s| s..(s + group).min(jobs.len()))
        .collect();
    let ph = RelPhases::default();
    let carried = std::sync::OnceLock::new();
    let next = AtomicUsize::new(0);
    let errs: Mutex<PipeErrs> = Mutex::new(PipeErrs::default());
    let hash_ns = AtomicU64::new(0);
    let read_ns = AtomicU64::new(0);
    let prefetch = super::profile::var("F4D_HASH_PREFETCH").map_or(true, |v| v != "0");
    #[cfg(target_os = "linux")]
    let willneed = |p: &Path| {
        use std::os::fd::AsRawFd;
        if let Ok(f) = fs::File::open(p) {
            // SAFETY: advisory call on an open descriptor.
            unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_WILLNEED) };
        }
    };
    #[cfg(not(target_os = "linux"))]
    let willneed = |_: &Path| {};
    if prefetch {
        for g in groups.iter().take(threads * 2) {
            jobs[g.clone()].iter().for_each(|j| willneed(&j.path));
        }
    }
    let work = || loop {
        let gi = next.fetch_add(1, Ordering::Relaxed);
        let Some(g) = groups.get(gi) else { break };
        if prefetch {
            if let Some(n) = groups.get(gi + threads * 2) {
                jobs[n.clone()].iter().for_each(|j| willneed(&j.path));
            }
        }
        // 1. read every file of the group into memory.
        let t = Instant::now();
        let mut conns: Vec<(usize, Connection)> = Vec::with_capacity(g.len());
        let mut stored: Vec<Option<Vec<u8>>> = Vec::with_capacity(g.len());
        let mut undecoded: Vec<Option<DError>> = Vec::with_capacity(g.len());
        for i in g.clone() {
            match load_segment(&jobs[i].path, jobs[i].len) {
                Ok(Some((c, raw, bad))) => {
                    conns.push((i, c));
                    stored.push(raw);
                    undecoded.push(bad);
                }
                Ok(None) => keep_low(
                    &mut errs.lock().expect("pipe lock").hash,
                    i,
                    DError::SegmentIntegrity(format!("{}: content changed", jobs[i].name)),
                ),
                Err(e) => keep_low(&mut errs.lock().expect("pipe lock").hash, i, e),
            }
        }
        read_ns.fetch_add(ns(t), Ordering::Relaxed);
        // 2. hash exactly the bytes SQLite holds.
        let t = Instant::now();
        let digests = {
            let mut datas = Vec::with_capacity(conns.len());
            let mut serr = None;
            for ((i, c), raw) in conns.iter_mut().zip(stored.iter_mut()) {
                if let Some(raw) = raw.take() {
                    datas.push(Bytes::Stored(raw));
                    continue;
                }
                match c.serialize(rusqlite::MAIN_DB) {
                    Ok(d) => datas.push(Bytes::Image(d)),
                    Err(e) => {
                        serr = Some((*i, e));
                        break;
                    }
                }
            }
            if let Some((i, e)) = serr {
                drop(datas);
                keep_low(&mut errs.lock().expect("pipe lock").hash, i, e.into());
                continue;
            }
            let slices: Vec<&[u8]> = datas.iter().map(Bytes::as_slice).collect();
            mbsha::digest_all(engine, &slices)
        };
        hash_ns.fetch_add(ns(t), Ordering::Relaxed);
        // 3. bind and audit the verified bytes.
        for (((i, seg), d), bad) in conns.iter().zip(&digests).zip(undecoded) {
            let job = &jobs[*i];
            if d.as_slice() != job.sha.as_slice() {
                keep_low(
                    &mut errs.lock().expect("pipe lock").hash,
                    *i,
                    DError::SegmentIntegrity(format!("{}: content changed", job.name)),
                );
                continue;
            }
            let row = &expected[&job.name];
            if let Some(e) = bad {
                keep_low(&mut errs.lock().expect("pipe lock").header, row.seq, e);
                continue;
            }
            if let Err(e) = check_header(seg, row, logical) {
                keep_low(&mut errs.lock().expect("pipe lock").header, row.seq, e);
                continue;
            }
            if row.kind != "history" {
                continue;
            }
            let r = seg
                .execute_batch("BEGIN")
                .map_err(DError::from)
                .and_then(|_| segment_local(seg, row.seq, &ph))
                .and_then(|l| compare_keys(seg, row.seq, &l, carried.wait(), &ph));
            if let Err(e) = r {
                keep_low(&mut errs.lock().expect("pipe lock").rel, row.seq, e);
            }
        }
    };
    let mut key_audit: Result<bool, DError> = Ok(false);
    let mut commit: Result<(), DError> = Ok(());
    let mut ledgers: Result<usize, DError> = Ok(0);
    let mut load_err = None;
    let (mut ka_us, mut bind_us, mut led_us, mut load_ns) = (0, 0, 0, 0);
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(work);
        }
        // Load the carried keys first: compare_keys on every worker waits for them; the
        // active-store checks below gate nothing, and errors are ranked at the end.
        let t = Instant::now();
        match load_carried(db) {
            Ok(c) => {
                let _ = carried.set(c);
            }
            Err(e) => {
                let _ = carried.set(Carried {
                    keys: HashMap::new(),
                    counts: HashMap::new(),
                });
                load_err = Some(e);
            }
        }
        load_ns = ns(t);
        let t = Instant::now();
        key_audit = super::key_audit_sql(db)
            .and_then(|sql| db.prepare(&sql)?.exists([]))
            .map_err(DError::from);
        ka_us = t.elapsed().as_micros();
        let t = Instant::now();
        commit = verify_commitments(db, rows, logical);
        bind_us = t.elapsed().as_micros();
        let t = Instant::now();
        ledgers = verify_target_ledgers(db);
        led_us = t.elapsed().as_micros();
        work();
    });
    let wall = start.elapsed().as_micros();
    report.verified += jobs.len();
    report.segment_bytes += jobs.iter().map(|j| j.len).sum::<u64>();
    report.rehash = RehashPhases {
        engine: engine.name().into(),
        pipeline: true,
        files: jobs.len(),
        bytes: report.segment_bytes,
        groups: groups.len(),
        read_wall_us: (read_ns.load(Ordering::Relaxed) / 1000) as u128,
        hash_wall_us: (hash_ns.load(Ordering::Relaxed) / 1000) as u128,
        total_us: wall,
        ..Default::default()
    };
    report.hash_us = wall;
    report.key_audit_us = ka_us;
    report.binding_us = bind_us;
    report.ledger_us = led_us;
    // Hashing and auditing overlap here: `hash_us` is the pipeline's wall time and
    // `relational_us` the audit's thread time (summed over threads), not a wall-clock share.
    report.relational_us = [&ph.f4_ns, &ph.header_ns, &ph.ledger_ns, &ph.keys_ns]
        .iter()
        .map(|a| a.load(Ordering::Relaxed) as u128)
        .sum::<u128>()
        / 1000;
    let mut ph = ph;
    ph.load_ns = load_ns;
    ph.wall_ns = (wall * 1000) as u64;
    record(
        RelConfig {
            mode: RelMode::V2,
            threads,
            mmap: false,
        },
        &ph,
    );
    // Serial order of `verify_segments_with`.
    let e = errs.into_inner().expect("pipe lock");
    if let Some((_, e)) = e.hash {
        return Err(e);
    }
    if let Some((live, seen)) = missing {
        return Err(DError::SegmentIntegrity(format!(
            "{} of {} segment files missing",
            live - seen,
            live
        )));
    }
    if key_audit? {
        return Err(DError::SegmentIntegrity(
            "carried keys disagree with the manifest".into(),
        ));
    }
    commit?;
    if let Some((_, e)) = e.header {
        return Err(e);
    }
    ledgers?;
    if let Some(e) = load_err {
        return Err(e.into());
    }
    if let Some((_, e)) = e.rel {
        return Err(e);
    }
    Ok(())
}
