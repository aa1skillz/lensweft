//! The app's side: starts the worker, listens, and always ends it.
use crate::{engine::WORKER, Cell, Data, Problem, Report, Said, Script};
use crate::{MAX_CODE_BYTES, MAX_DATA_BYTES, MAX_TIME, MAX_WHOLE};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    time::{Duration, Instant},
};

/// For the worker to say itself which limit it reached.
const GRACE: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(20);

/// Starts the program that calls `worker_if_asked`.
pub struct Runner {
    program: PathBuf,
}

/// Ends the worker on every way out.
struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Runner {
    pub fn new(program: PathBuf) -> Self {
        Self { program }
    }

    /// The app is its own worker.
    pub fn this_program() -> std::io::Result<Self> {
        std::env::current_exe().map(Self::new)
    }

    /// Runs one script to its end, its limit, or until `stop` says so. The worker
    /// has ended when this returns. Not for the thread that draws.
    pub fn run(&self, script: &Script, stop: impl Fn() -> bool) -> Report {
        let (mut logs, mut logs_cut) = (Vec::new(), false);
        let outcome = self.talk(script, stop, &mut logs, &mut logs_cut);
        Report {
            logs,
            logs_cut,
            outcome,
        }
    }

    fn talk(
        &self,
        script: &Script,
        stop: impl Fn() -> bool,
        logs: &mut Vec<String>,
        logs_cut: &mut bool,
    ) -> Result<Vec<Data>, Problem> {
        check(script)?;
        let mut message = serde_json::to_vec(script).map_err(|_| Problem::Broken)?;
        if message.len() > MAX_DATA_BYTES {
            return Err(Problem::TooMuchData);
        }
        message.push(b'\n');
        // Windows itself needs this one to load parts of the system.
        let kept = std::env::var_os("SystemRoot").map(|root| ("SystemRoot", root));
        let mut command = Command::new(&self.program);
        command
            .arg(WORKER)
            .env_clear()
            .envs(kept)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        if stop() {
            return Err(Problem::Stopped);
        }
        let child = command.spawn().map_err(|_| Problem::CannotStart)?;
        let mut worker = Ended(child);
        let end = Instant::now() + script.time.min(MAX_TIME) + GRACE;
        let pipes = (worker.0.stdin.take(), worker.0.stdout.take());
        let (Some(mut input), Some(output)) = pipes else {
            return Err(Problem::Broken);
        };
        // Its end closes the input, and the worker ends itself on that.
        let (_hold, held) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let written = input.write_all(&message).and_then(|()| input.flush());
            if written.is_ok() {
                let _ = held.recv();
            }
        });
        let (send, said) = mpsc::sync_channel(16);
        std::thread::spawn(move || {
            // JSON writes some characters longer than they are.
            let mut output = BufReader::new(output.take(8 * MAX_DATA_BYTES as u64));
            let mut line = Vec::new();
            while matches!(output.read_until(b'\n', &mut line), Ok(1..)) {
                let Ok(one) = serde_json::from_slice::<Said>(&line) else {
                    return;
                };
                if send.send(one).is_err() {
                    return;
                }
                line.clear();
            }
        });
        loop {
            if stop() {
                return Err(Problem::Stopped);
            }
            if Instant::now() >= end {
                return Err(Problem::TimeLimit);
            }
            match said.recv_timeout(POLL) {
                Ok(Said::Log(line)) => logs.push(line),
                Ok(Said::LogsCut) => *logs_cut = true,
                Ok(Said::End(outcome)) => return outcome,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Problem::Broken),
            }
        }
    }
}

pub(crate) fn check(script: &Script) -> Result<(), Problem> {
    if script.code.len() > MAX_CODE_BYTES {
        return Err(Problem::TooMuchCode);
    }
    let exact = |number: &i64| (-MAX_WHOLE..=MAX_WHOLE).contains(number);
    for (name, data) in &script.inputs {
        let fits = match data {
            Data::Whole(number) => exact(number),
            Data::Table(table) => table.rows.iter().flatten().all(|cell| match cell {
                Cell::Whole(number) => exact(number),
                _ => true,
            }),
            _ => true,
        };
        if !fits {
            return Err(Problem::InexactNumber(name.clone()));
        }
    }
    Ok(())
}
