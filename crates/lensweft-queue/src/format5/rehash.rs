//! Round 5 (R5-2, R5-3): strict re-hash of the live segment files at an epoch start.
//!
//! Same contract as Round 4: every file the manifest lists as live and in the full set is read
//! in full and its SHA-256 compared with the manifest; the first mismatch (in directory order,
//! as before) refuses the epoch with `SegmentIntegrity`. No cache, no stamp, no skipped bytes.
//!
//! What changed is the schedule:
//! - files are taken in groups of `GROUP` files; the next group is announced to the kernel with
//!   `POSIX_FADV_WILLNEED` before the current one is hashed, so reads overlap hashing and reach
//!   the device as larger, queued requests instead of one readahead window at a time;
//! - each group is hashed with `mbsha::engine()`: `sha2` where the CPU has SHA-NI (streamed
//!   through one 1 MiB buffer, as before), else multi-buffer SHA-256 (AVX2 or SSE2) with each
//!   lane reading its file in `mbsha::CHUNK` pieces (memory stays bounded by lanes x chunk).
//!
//! `F4D_HASH_PREFETCH=0` turns the prefetch off (measurement only). With `F4D_HASH_PHASES=<csv>`
//! each call appends one row of the phase split.

use super::mbsha::{self, Source};
use super::DError;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

pub(crate) const GROUP: usize = 64;

pub(crate) struct Job {
    pub name: String,
    pub path: PathBuf,
    pub len: u64,
    pub sha: Vec<u8>,
}

/// Phase split of one strict re-hash (microseconds; CPU = this thread's CPU time).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RehashPhases {
    pub engine: String,
    pub files: usize,
    pub bytes: u64,
    pub groups: usize,
    pub prefetch_us: u128,
    /// open + read syscalls, wall clock and thread CPU; wall - CPU is time spent waiting
    /// (device, page-cache locks, preemption).
    pub read_wall_us: u128,
    pub read_cpu_us: u128,
    /// Everything else in the hashing loop: compression, padding, lane bookkeeping.
    pub hash_wall_us: u128,
    pub hash_cpu_us: u128,
    pub compare_us: u128,
    pub total_us: u128,
    /// Set when hashing ran inside the one-read epoch pipeline (`F4D_EPOCH_PIPE=1`).
    pub pipeline: bool,
}

#[cfg(target_os = "linux")]
fn willneed(path: &PathBuf) {
    use std::os::fd::AsRawFd;
    if let Ok(f) = fs::File::open(path) {
        // SAFETY: plain advisory call on an open descriptor; the result is only a hint.
        unsafe {
            libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_WILLNEED);
        }
    }
}
#[cfg(not(target_os = "linux"))]
fn willneed(_: &PathBuf) {}

/// One group: open, read and hash every file; adds its phase split to `ph`; returns the
/// index (within `g`) of the first mismatching file, if any.
fn hash_group(
    g: &[Job],
    engine: mbsha::Engine,
    ph: &mut RehashPhases,
) -> Result<Option<usize>, DError> {
    let (w, c, r) = (Instant::now(), mbsha::thread_cpu_ns(), mbsha::read_ns());
    let t_open = Instant::now();
    let mut srcs = Vec::with_capacity(g.len());
    for j in g.iter() {
        srcs.push(Source::File(fs::File::open(&j.path)?));
    }
    let open_us = t_open.elapsed().as_micros();
    let digests = mbsha::digest_sources(engine, srcs)?;
    let (wall, cpu) = (
        w.elapsed().as_nanos(),
        mbsha::thread_cpu_ns().saturating_sub(c),
    );
    let r2 = mbsha::read_ns();
    let (rw, rc) = (r2.0 - r.0, r2.1 - r.1);
    ph.read_wall_us += rw / 1000 + open_us;
    ph.read_cpu_us += rc / 1000;
    ph.hash_wall_us += wall.saturating_sub(rw) / 1000 - open_us.min(wall.saturating_sub(rw) / 1000);
    ph.hash_cpu_us += cpu.saturating_sub(rc) / 1000;
    let t = Instant::now();
    let mut bad = None;
    for (i, (j, d)) in g.iter().zip(&digests).enumerate() {
        if d.as_slice() != j.sha.as_slice() {
            bad = Some(i);
            break;
        }
        ph.files += 1;
        ph.bytes += j.len;
    }
    ph.compare_us += t.elapsed().as_micros();
    Ok(bad)
}

/// Round 6 (R6-C): `F4D_HASH_THREADS=n` hashes groups on up to `n` threads. Every file is
/// still read in full and compared; the error returned is the one of the first mismatching
/// file in directory order, exactly as the serial loop (all lower groups are completed).
fn hash_threads() -> usize {
    super::profile::var("F4D_HASH_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|n: &usize| *n >= 1)
        .unwrap_or(1)
}

pub(crate) fn verify(jobs: &[Job]) -> Result<RehashPhases, DError> {
    let t0 = Instant::now();
    let engine = mbsha::engine();
    let prefetch = super::profile::var("F4D_HASH_PREFETCH").map_or(true, |v| v != "0");
    let mut ph = RehashPhases {
        engine: engine.name().into(),
        ..Default::default()
    };
    let threads = hash_threads();
    let group = if threads > 1 {
        (jobs.len() / (threads * 2)).clamp(8, GROUP)
    } else {
        GROUP
    };
    let groups: Vec<&[Job]> = jobs.chunks(group).collect();
    ph.groups = groups.len();
    let announce = |g: &[Job], ph: &mut RehashPhases| {
        if prefetch {
            let t = Instant::now();
            g.iter().for_each(|j| willneed(&j.path));
            ph.prefetch_us += t.elapsed().as_micros();
        }
    };
    let mismatch = |gi: usize, i: usize| {
        DError::SegmentIntegrity(format!("{}: content changed", groups[gi][i].name))
    };
    if threads <= 1 || groups.len() <= 1 {
        if let Some(g) = groups.first() {
            announce(g, &mut ph);
        }
        for (gi, g) in groups.iter().enumerate() {
            if let Some(n) = groups.get(gi + 1) {
                announce(n, &mut ph);
            }
            if let Some(i) = hash_group(g, engine, &mut ph)? {
                return Err(mismatch(gi, i));
            }
        }
    } else {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Mutex;
        let threads = threads.min(groups.len());
        for g in groups.iter().take(threads) {
            announce(g, &mut ph);
        }
        let next = AtomicUsize::new(0);
        let stop = AtomicUsize::new(usize::MAX);
        // (group, file) of the lowest failure: a mismatch or an I/O error.
        let first: Mutex<Option<(usize, usize, DError)>> = Mutex::new(None);
        let parts: Mutex<Vec<RehashPhases>> = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    let mut mine = RehashPhases::default();
                    loop {
                        let gi = next.fetch_add(1, Ordering::Relaxed);
                        if gi >= groups.len() || gi > stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Some(n) = groups.get(gi + threads) {
                            announce(n, &mut mine);
                        }
                        let fail = match hash_group(groups[gi], engine, &mut mine) {
                            Ok(None) => None,
                            Ok(Some(i)) => Some((i, mismatch(gi, i))),
                            Err(e) => Some((0, e)),
                        };
                        if let Some((i, e)) = fail {
                            stop.fetch_min(gi, Ordering::Relaxed);
                            let mut f = first.lock().expect("rehash lock");
                            if f.as_ref().is_none_or(|(g0, i0, _)| (gi, i) < (*g0, *i0)) {
                                *f = Some((gi, i, e));
                            }
                        }
                    }
                    parts.lock().expect("rehash lock").push(mine);
                });
            }
        });
        for p in parts.into_inner().expect("rehash lock") {
            ph.files += p.files;
            ph.bytes += p.bytes;
            ph.prefetch_us += p.prefetch_us;
            ph.read_wall_us += p.read_wall_us;
            ph.read_cpu_us += p.read_cpu_us;
            ph.hash_wall_us += p.hash_wall_us;
            ph.hash_cpu_us += p.hash_cpu_us;
            ph.compare_us += p.compare_us;
        }
        if let Some((_, _, e)) = first.into_inner().expect("rehash lock") {
            return Err(e);
        }
    }
    ph.total_us = t0.elapsed().as_micros();
    if let Ok(p) = super::profile::var("F4D_HASH_PHASES") {
        use std::io::Write;
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(
                f,
                "{},{},{},{},{},{},{},{},{},{},{}",
                ph.engine,
                ph.files,
                ph.bytes,
                ph.groups,
                ph.prefetch_us,
                ph.read_wall_us,
                ph.read_cpu_us,
                ph.hash_wall_us,
                ph.hash_cpu_us,
                ph.compare_us,
                ph.total_us
            );
        }
    }
    Ok(ph)
}
