//! Round 4 (R4-1) per-operation attribution, Linux only, lab switch `F4D_TRACE=<file>`.
//!
//! Around each timed call the bench reads, outside the timed window:
//! - `/proc/thread-self/schedstat`: time on CPU and time waiting on a run queue (ns);
//! - `/proc/thread-self/status`: voluntary and involuntary context switches;
//! - `/proc/thread-self/io`: bytes read from and written to storage;
//! - the store's `-shm` wal-index header: `mxFrame` (offset 16), `salt-1` (32) and
//!   `nBackfill` (96), which show whether a WAL checkpoint copied frames during the call.
//!
//! So a slow call can be split into CPU, run-queue wait (another task had the core) and
//! the rest (blocked: I/O, fsync, locks), and tagged with any checkpoint it performed.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Default)]
pub struct Snap {
    run_ns: u64,
    wait_ns: u64,
    vcs: u64,
    nvcs: u64,
    rd: u64,
    wr: u64,
    frames: u32,
    salt: u32,
    backfill: u32,
    cpu: i64,
    steal: u64,
    psi_some: u64,
    psi_full: u64,
    dirty_kb: u64,
    writeback_kb: u64,
    dev_wr: u64,
    dev_wsect: u64,
    dev_inflight: u64,
    dev_wtime: u64,
}

fn enabled() -> Option<PathBuf> {
    std::env::var_os("F4D_TRACE").map(PathBuf::from)
}

fn field(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn shm_path(active: &Path) -> PathBuf {
    let mut s = active.as_os_str().to_owned();
    s.push("-shm");
    PathBuf::from(s)
}

/// Snapshot of this thread and of the store's wal-index (zeros where unavailable).
pub fn snap(active: &Path) -> Snap {
    if enabled().is_none() {
        return Snap::default();
    }
    let mut s = Snap::default();
    if let Ok(t) = fs::read_to_string("/proc/thread-self/schedstat") {
        let mut it = t.split_whitespace().map(|v| v.parse::<u64>().unwrap_or(0));
        s.run_ns = it.next().unwrap_or(0);
        s.wait_ns = it.next().unwrap_or(0);
    }
    if let Ok(t) = fs::read_to_string("/proc/thread-self/status") {
        s.vcs = field(&t, "voluntary_ctxt_switches:");
        s.nvcs = field(&t, "nonvoluntary_ctxt_switches:");
    }
    if let Ok(t) = fs::read_to_string("/proc/thread-self/io") {
        s.rd = field(&t, "read_bytes:");
        s.wr = field(&t, "write_bytes:");
    }
    // Core the thread runs on (field 39 of stat) and that core's steal time (USER_HZ ticks,
    // 10 ms each): time the hypervisor ran something else on this virtual CPU.
    if let Ok(t) = fs::read_to_string("/proc/thread-self/stat") {
        if let Some(rest) = t.rsplit(')').next() {
            s.cpu = rest
                .split_whitespace()
                .nth(36)
                .and_then(|v| v.parse().ok())
                .unwrap_or(-1);
        }
    }
    if let Ok(t) = fs::read_to_string("/proc/stat") {
        let key = format!("cpu{} ", s.cpu);
        if let Some(l) = t.lines().find(|l| l.starts_with(&key)) {
            s.steal = l
                .split_whitespace()
                .nth(8)
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    // Pressure stall information for I/O (system wide, microseconds): `some` is time in
    // which at least one task waited on I/O, `full` time in which all non-idle tasks did.
    if let Ok(t) = fs::read_to_string("/proc/pressure/io") {
        let total = |key: &str| {
            t.lines()
                .find(|l| l.starts_with(key))
                .and_then(|l| l.rsplit("total=").next())
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0)
        };
        s.psi_some = total("some");
        s.psi_full = total("full");
    }
    // Page cache waiting to be written, and the store's block device (vda): writes
    // completed, sectors written, requests in flight and time spent writing (ms).
    if let Ok(t) = fs::read_to_string("/proc/meminfo") {
        s.dirty_kb = field(&t, "Dirty:");
        s.writeback_kb = field(&t, "Writeback:");
    }
    if let Ok(t) = fs::read_to_string("/proc/diskstats") {
        if let Some(l) = t
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>())
            .find(|f| f.len() > 11 && f[2] == "vda")
        {
            let n = |i: usize| l[i].parse().unwrap_or(0);
            s.dev_wr = n(7);
            s.dev_wsect = n(9);
            s.dev_wtime = n(10);
            s.dev_inflight = n(11);
        }
    }
    if let Ok(b) = fs::read(shm_path(active)) {
        if b.len() >= 100 {
            let u = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            s.frames = u(16);
            s.salt = u(32);
            s.backfill = u(96);
        }
    }
    s
}

/// Append one line: tag,op,wall_us,cpu_us,wait_us,other_us,vcs,nvcs,read_kb,write_kb,
/// frames_before,frames_after,backfill_before,backfill_after,salt_changed,ckpt,cpu,steal_ticks,
/// psi_io_some_us,psi_io_full_us,dirty_kb_before,writeback_kb_before,dev_writes,dev_write_kb,
/// dev_inflight_before,dev_write_ms
pub fn rec(tag: &str, op: &str, before: Snap, wall: Duration, active: &Path) {
    let Some(path) = enabled() else { return };
    let a = snap(active);
    let wall_us = wall.as_micros() as i128;
    let cpu = (a.run_ns.saturating_sub(before.run_ns) / 1000) as i128;
    let wait = (a.wait_ns.saturating_sub(before.wait_ns) / 1000) as i128;
    let salt_changed = a.salt != before.salt;
    let ckpt = (!salt_changed && a.backfill > before.backfill) || (salt_changed && a.backfill > 0);
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("F4D_TRACE file");
    writeln!(
        f,
        "{tag},{op},{wall_us},{cpu},{wait},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
        wall_us - cpu - wait,
        a.vcs.saturating_sub(before.vcs),
        a.nvcs.saturating_sub(before.nvcs),
        a.rd.saturating_sub(before.rd) / 1024,
        a.wr.saturating_sub(before.wr) / 1024,
        before.frames,
        a.frames,
        before.backfill,
        a.backfill,
        u8::from(salt_changed),
        u8::from(ckpt),
        a.cpu,
        if a.cpu == before.cpu {
            a.steal.saturating_sub(before.steal) as i64
        } else {
            -1
        },
        a.psi_some.saturating_sub(before.psi_some),
        a.psi_full.saturating_sub(before.psi_full),
        before.dirty_kb,
        before.writeback_kb,
        a.dev_wr.saturating_sub(before.dev_wr),
        a.dev_wsect.saturating_sub(before.dev_wsect) / 2,
        before.dev_inflight,
        a.dev_wtime.saturating_sub(before.dev_wtime)
    )
    .expect("trace write");
}
