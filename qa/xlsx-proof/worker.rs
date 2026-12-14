//! Linux QA only. Re-exec this exact test image, once per admitted Ledger.
//! This separates parser lifetime, not OS privileges. No user input, path,
//! real grant, workflow, mutable output slot or other pack member is sent.
use super::{resource, Pack, Permit, Reject, Request, Snapshot};
use crate::snapshot::{decode_worker, MEMBER_BYTES};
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
pub(super) static SLOT: Mutex<()> = Mutex::new(());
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

// Single child, no queue. Reaping is bounded separately from the action.
// An unconfirmed exit permanently quarantines this process-local slot.
struct Running {
    child: Child,
    slot: Option<MutexGuard<'static, ()>>,
}

impl Running {
    fn launch(mode: Mode, slot: MutexGuard<'static, ()>) -> Result<(Self, UnixStream), Reject> {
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
                child,
                slot: Some(slot),
            },
            host,
        ))
    }

    fn finish(&mut self) -> Result<ExitStatus, Reject> {
        let slot = self.slot.take().ok_or(Reject::Cleanup)?;
        let end = Instant::now() + DRAIN;
        if let Ok(Some(status)) = self.child.try_wait() {
            return Ok(status);
        }
        // Do not assume kill succeeded or infer cleanup from a closed socket.
        let _ = self.child.kill();
        loop {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Ok(status);
            }
            if Instant::now() >= end {
                std::mem::forget(slot);
                return Err(Reject::Cleanup);
            }
            thread::sleep(POLL);
        }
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
            match self.child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(received),
                Ok(None) => thread::sleep(POLL),
                _ => return Err(Reject::Worker),
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.slot.is_some() {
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
    permit.admit(request)?;
    crate::selection::revalidate(request)?;
    let slot = SLOT.try_lock().map_err(|_| Reject::Busy)?;
    let bytes = pack.acquire(request, permit)?;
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
