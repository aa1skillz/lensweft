//! Linux QA only. Re-exec this exact test image, once per admitted Ledger.
//! This separates parser lifetime, not OS privileges. No user input, path,
//! real grant, workflow, mutable output slot or other pack member is sent.
use super::{resource, Pack, Permit, Reject, Request, Snapshot};
use crate::snapshot::{decode_worker, MEMBER_BYTES};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

const ENV: &str = "LENSWEFT_O1_QA_CHILD";
const POLL: Duration = Duration::from_millis(2);
const DRAIN: Duration = Duration::from_secs(1);
const PULSE: u8 = b'.';
const MAX_PULSES: usize = 128;
const MAX_IN: usize = 4 + 8 + 2 + 32 + 5 + MEMBER_BYTES;
const MAX_OUT: usize = 4 + 8 + 32 + 4096;
static SLOT: Mutex<Slot> = Mutex::new(Slot::Available);
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug)]
pub(super) enum Mode {
    Read,
    Stall,
    Crash,
    ExitAfterReply,
    WrongJob,
    WrongWorkbook,
    WrongCells,
    Truncated,
    Oversize,
}

#[derive(Default)]
pub(super) struct Report {
    pub started: bool,
    pub progress: bool,
    pub reaped: Option<ExitStatus>,
}

// A dedicated socket carries one frame in each direction, terminated by
// write shutdown/EOF. The sequence is local to this process, not a grant.
fn request_frame(job: [u8; 8], request: Request<'_>, bytes: &[u8]) -> Vec<u8> {
    let name = request.source.member.as_bytes();
    let span = request.range.unwrap_or_default().as_bytes();
    let lengths = [name.len() as u8, span.len() as u8];
    [b"LWQ1".as_slice(), &job, &lengths, name, span, bytes].concat()
}

fn answer(frame: &[u8], mode: &str, mut writer: impl Write) -> Result<(), Reject> {
    if frame.len() > MAX_IN {
        return Err(Reject::Limit);
    }
    let (header, rest) = frame.split_at_checked(14).ok_or(Reject::Worker)?;
    if &header[..4] != b"LWQ1" || header[12] > 32 || header[13] > 5 {
        return Err(Reject::Worker);
    }
    let (name, rest) = rest
        .split_at_checked(header[12] as usize)
        .ok_or(Reject::Worker)?;
    let (span, bytes) = rest
        .split_at_checked(header[13] as usize)
        .ok_or(Reject::Worker)?;
    let name = std::str::from_utf8(name).map_err(|_| Reject::Workbook)?;
    let span = std::str::from_utf8(span).map_err(|_| Reject::InvalidRange)?;
    let request = crate::selection::select(name, "Ledger", (!span.is_empty()).then_some(span))?;

    // Progress depends on a live socket. Authority and the sole original
    // deadline stay in the parent even when the decoder does not cooperate.
    let mut pairs = decode_worker(bytes, request, || {
        writer.write_all(&[PULSE]).map_err(|_| Reject::Worker)?;
        match mode {
            "stall" => {
                // Fault injection, not a benchmark of a Calamine call.
                thread::sleep(Duration::from_secs(3));
                Err(Reject::Worker)
            }
            "read" | "job" | "workbook" | "cells" | "truncated" | "oversize" | "late-exit" => {
                Ok(())
            }
            _ => Err(Reject::Worker),
        }
    })?;
    if mode == "cells" {
        pairs[1][0].push('!');
    }
    let mut response = [
        b"LWA1".as_slice(),
        &header[4..12],
        &resource(request.source, request.range),
    ]
    .concat();
    if mode == "job" {
        response[4] ^= 1;
    }
    if mode == "workbook" {
        response[12] ^= 1;
    }
    serde_json::to_writer(&mut response, &pairs).map_err(|_| Reject::Worker)?;
    if response.len() > MAX_OUT {
        return Err(Reject::Limit);
    }
    if mode == "truncated" {
        response.pop();
    }
    if mode == "oversize" {
        response.resize(MAX_OUT + MAX_PULSES + 1, 0);
    }
    writer.write_all(&response).map_err(|_| Reject::Worker)
}

#[test]
fn entry() {
    // Default test run checks frame refusals; only the exact child invocation
    // consumes its dedicated socket. stdout belongs to the Rust test harness.
    let Ok(mode) = std::env::var(ENV) else {
        assert_eq!(answer(&[], "read", io::sink()), Err(Reject::Worker));
        assert_eq!(
            answer(&[0; MAX_IN + 1], "read", io::sink()),
            Err(Reject::Limit)
        );
        let req = crate::selection::select("b02-normal-invoices", "Ledger", None).unwrap();
        let altered = request_frame([0; 8], req, b"not the pinned workbook");
        assert_eq!(answer(&altered, "read", io::sink()), Err(Reject::Stale));
        return;
    };
    let mut input = Vec::new();
    if io::stdin()
        .lock()
        .take(MAX_IN as u64 + 1)
        .read_to_end(&mut input)
        .is_err()
        || answer(&input, &mode, io::stderr().lock()).is_err()
        || mode == "late-exit"
    {
        std::process::exit(42);
    }
}

// The host accepts only a complete response from its own job, after clean
// child exit. An echo of expected IDs or a matching row count is insufficient.
fn verify<'a>(
    response: &[u8],
    job: [u8; 8],
    request: Request<'_>,
    permit: Permit<'a>,
) -> Result<Snapshot<'a>, Reject> {
    let pulses = response.iter().take_while(|&&b| b == PULSE).count();
    if !(1..=MAX_PULSES).contains(&pulses) {
        return Err(Reject::Worker);
    }
    let frame = &response[pulses..];
    if frame.len() > MAX_OUT {
        return Err(Reject::Limit);
    }
    let (header, payload) = frame.split_at_checked(44).ok_or(Reject::Worker)?;
    if &header[..4] != b"LWA1"
        || header[4..12] != job
        || header[12..] != resource(request.source, request.range)
    {
        return Err(Reject::Stale);
    }
    let pairs: Vec<[String; 2]> = serde_json::from_slice(payload).map_err(|_| Reject::Worker)?;
    if serde_json::to_vec(&pairs).map_err(|_| Reject::Worker)? != payload {
        return Err(Reject::Worker);
    }
    Snapshot::verified_reply(permit, request, pairs)
}

// One slot per test process. A missed drain deadline retires it permanently.
// Retain the exact Child, not a numeric PID: a later observation can reap it
// without waiting, retrying a signal, or authorizing a replacement.
enum Slot {
    Available,
    Quarantined(Child),
    Retired(ExitStatus),
}

// Only admission can mint a reservation. Holding the mutex alone does not
// imply that the preceding child was accounted for.
pub(super) struct Reservation<'a> {
    slot: MutexGuard<'a, Slot>,
}

pub(super) fn reserve() -> Result<Reservation<'static>, Reject> {
    Slot::claim(&SLOT)
}

impl Slot {
    fn claim(slot: &Mutex<Self>) -> Result<Reservation<'_>, Reject> {
        let mut guard = slot.try_lock().map_err(|_| Reject::Busy)?;
        if !matches!(*guard, Self::Available) {
            guard.observe_late_exit();
            return Err(Reject::Cleanup);
        }
        Ok(Reservation { slot: guard })
    }

    fn observe_late_exit(&mut self) -> Option<ExitStatus> {
        match self {
            Self::Available => None,
            Self::Retired(status) => Some(*status),
            Self::Quarantined(child) => {
                let status = child.try_wait().ok()??;
                *self = Self::Retired(status);
                Some(status)
            }
        }
    }
}

struct Running<'a> {
    child: Option<Child>,
    slot: MutexGuard<'a, Slot>,
}

impl<'a> Running<'a> {
    fn launch(
        mode: Mode,
        Reservation { slot }: Reservation<'a>,
    ) -> Result<(Self, UnixStream), Reject> {
        let (host, peer) = UnixStream::pair().map_err(|_| Reject::Worker)?;
        host.set_nonblocking(true).map_err(|_| Reject::Worker)?;
        let input: OwnedFd = peer.try_clone().map_err(|_| Reject::Worker)?.into();
        let output: OwnedFd = peer.into();
        let scenario = match mode {
            Mode::Read => "read",
            Mode::Stall => "stall",
            Mode::Crash => "crash",
            Mode::ExitAfterReply => "late-exit",
            Mode::WrongWorkbook => "workbook",
            Mode::Truncated => "truncated",
            Mode::WrongJob => "job",
            Mode::WrongCells => "cells",
            Mode::Oversize => "oversize",
        };
        let child = Command::new("/proc/self/exe")
            .args([
                "--exact",
                "handoff::worker::entry",
                "--nocapture",
                "--test-threads=1",
            ])
            .env_clear()
            .env(ENV, scenario)
            .current_dir("/")
            .stdin(Stdio::from(input))
            .stderr(Stdio::from(output))
            .stdout(Stdio::null())
            .spawn()
            .map_err(|_| Reject::Worker)?;
        Ok((
            Self {
                child: Some(child),
                slot,
            },
            host,
        ))
    }

    fn finish(&mut self) -> Result<ExitStatus, Reject> {
        self.drain(DRAIN)
    }

    fn drain(&mut self, budget: Duration) -> Result<ExitStatus, Reject> {
        let mut child = self.child.take().ok_or(Reject::Cleanup)?;
        let end = Instant::now() + budget;
        if let Ok(Some(status)) = child.try_wait() {
            return Ok(status);
        }
        // Do not assume kill succeeded or infer cleanup from a closed socket.
        let _ = child.kill();
        while Instant::now() < end {
            if let Ok(Some(status)) = child.try_wait() {
                return Ok(status);
            }
            thread::sleep(POLL);
        }
        *self.slot = Slot::Quarantined(child);
        Err(Reject::Cleanup)
    }

    fn exchange(
        &mut self,
        mut stream: UnixStream,
        mut input: &[u8],
        permit: &Permit<'_>,
        report: &mut Report,
        on_progress: impl Fn(),
    ) -> Result<Vec<u8>, Reject> {
        while !input.is_empty() {
            permit.check()?;
            match stream.write(input) {
                Ok(0) => return Err(Reject::Worker),
                Ok(n) => input = &input[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
                Err(_) => return Err(Reject::Worker),
            }
        }
        permit.check()?;
        stream
            .shutdown(Shutdown::Write)
            .map_err(|_| Reject::Worker)?;
        let mut received = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            permit.check()?;
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if received.len() + n > MAX_PULSES + MAX_OUT {
                        return Err(Reject::Limit);
                    }
                    if received.is_empty() && buf[0] == PULSE {
                        report.progress = true;
                        on_progress();
                    }
                    received.extend_from_slice(&buf[..n]);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
                Err(_) => return Err(Reject::Worker),
            }
        }
        loop {
            permit.check()?;
            match self.child.as_mut().ok_or(Reject::Cleanup)?.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(received),
                Ok(None) => thread::sleep(POLL),
                _ => return Err(Reject::Worker),
            }
        }
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if self.child.is_some() {
            let _ = self.finish();
        }
    }
}

pub(super) fn import<'a>(
    pack: &mut Pack,
    request: Request<'a>,
    permit: &Permit<'a>,
    mode: Mode,
    report: &mut Report,
    on_progress: impl Fn(),
) -> Result<Snapshot<'a>, Reject> {
    import_with(request, permit, mode, report, on_progress, || {
        pack.acquire(request, permit)
    })
}

// Both synthetic sources must pass the same scope, reservation, workbook
// identity and worker lifetime checks. The child never receives a file.
pub(super) fn import_with<'a>(
    request: Request<'a>,
    permit: &Permit<'a>,
    mode: Mode,
    report: &mut Report,
    on_progress: impl Fn(),
    acquire: impl FnOnce() -> Result<Vec<u8>, Reject>,
) -> Result<Snapshot<'a>, Reject> {
    permit.admit(request)?;
    crate::selection::revalidate(request)?;
    let slot = reserve()?;
    let bytes = acquire()?;
    permit.check()?;
    if bytes.len() > MEMBER_BYTES {
        return Err(Reject::Limit);
    }
    if format!("{:x}", Sha256::digest(&bytes)) != request.source.digest {
        return Err(Reject::Stale);
    }
    let job = NEXT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .map_err(|_| Reject::Limit)?
        .to_be_bytes();
    let input = request_frame(job, request, &bytes);
    permit.check()?;
    let (mut running, host) = Running::launch(mode, slot)?;
    report.started = true;
    let result = running.exchange(host, &input, permit, report, on_progress);
    report.reaped = Some(running.finish()?);
    permit.check()?;
    verify(&result?, job, request, *permit)
}

#[cfg(test)]
mod cleanup_tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn expired_drain_retains_child_and_denies_reuse_even_after_reap() {
        // A local supervisor exercises permanent retirement without poisoning
        // other tests. Keep the host end open: no request, no normal EOF.
        let slot = Mutex::new(Slot::Available);
        let (mut running, _host) =
            Running::launch(Mode::Read, Slot::claim(&slot).unwrap()).unwrap();
        assert!(matches!(Slot::claim(&slot), Err(Reject::Busy)));
        let id = running.child.as_ref().unwrap().id();
        // Force the timeout path deterministically: no post-kill observation
        // budget. This does not simulate a kernel failure to deliver SIGKILL.
        assert_eq!(running.drain(Duration::ZERO), Err(Reject::Cleanup));
        assert!(running.child.is_none());
        drop(running);
        assert!(matches!(&*slot.try_lock().unwrap(), Slot::Quarantined(child) if child.id() == id));

        assert_eq!(late_exit(&slot).signal(), Some(9));
    }

    fn late_exit(slot: &Mutex<Slot>) -> ExitStatus {
        let until = Instant::now() + DRAIN;
        let status = loop {
            assert!(matches!(Slot::claim(slot), Err(Reject::Cleanup)));
            if let Slot::Retired(status) = *slot.try_lock().unwrap() {
                break status;
            }
            assert!(Instant::now() < until, "did not reap quarantined child");
            thread::sleep(POLL);
        };
        assert!(matches!(Slot::claim(slot), Err(Reject::Cleanup)));
        assert_eq!(slot.try_lock().unwrap().observe_late_exit(), Some(status));
        status
    }

    #[test]
    fn pending_child_stays_quarantined_without_a_second_signal() {
        let slot = Mutex::new(Slot::Available);
        let (mut running, host) = Running::launch(Mode::Read, Slot::claim(&slot).unwrap()).unwrap();
        // Model an unconfirmed kill: keep the child's input open until
        // two reservation attempts have observed it still waiting.
        *running.slot = Slot::Quarantined(running.child.take().unwrap());
        drop(running);
        for _ in 0..2 {
            assert!(matches!(Slot::claim(&slot), Err(Reject::Cleanup)));
            assert!(matches!(*slot.try_lock().unwrap(), Slot::Quarantined(_)));
        }
        drop(host);
        // The child rejects the empty request itself, rather than dying
        // from another kill attempt during a later observation.
        assert_eq!(late_exit(&slot).code(), Some(42));
    }

    #[test]
    fn clean_late_exit_cannot_restore_admission() {
        // Seed the post-timeout state with a harmless real child expected
        // to exit zero. No workbook or parser is needed to test this rule.
        let child = Command::new("/proc/self/exe")
            .arg("--help")
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let slot = Mutex::new(Slot::Quarantined(child));
        assert!(late_exit(&slot).success());
    }

    #[test]
    fn confirmed_drain_returns_slot_and_drop_also_cleans_up() {
        let slot = Mutex::new(Slot::Available);
        let (mut running, _host) =
            Running::launch(Mode::Read, Slot::claim(&slot).unwrap()).unwrap();
        assert_eq!(running.finish().unwrap().signal(), Some(9));
        assert_eq!(running.finish(), Err(Reject::Cleanup));
        drop(running);
        let (running, mut peer) = Running::launch(Mode::Read, Slot::claim(&slot).unwrap()).unwrap();
        drop(running);
        assert!(Slot::claim(&slot).is_ok());
        // Ordinary Drop must not merely release the mutex and leave the
        // child waiting for input. Check peer closure with a finite bound.
        peer.set_nonblocking(false).unwrap();
        peer.set_read_timeout(Some(DRAIN)).unwrap();
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    }
}
