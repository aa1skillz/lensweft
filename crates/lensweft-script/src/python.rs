//! External CPython runs with the user's rights. The caller must obtain consent
//! for the interpreter, environment, script and inputs before calling this.
//! A Job limits resources and process lifetime only. No outcome proves external
//! effects were rolled back or permits an automatic retry.
use crate::{Problem, Report, Script};
use std::path::PathBuf;

/// Total committed memory for the Windows Job including all children.
pub const MAX_JOB_BYTES: usize = 512 * 1024 * 1024;

/// The host could not verify termination. Reconcile independently.
/// A verified shutdown without a valid in-time reply returns Problem::Broken
/// so callers can retain the logs. It requires the same reconciliation.
#[derive(Debug, PartialEq, Eq)]
pub struct Uncertain;

#[derive(Debug, PartialEq, Eq)]
pub enum RunError {
    /// The launcher refused the interpreter before any code could run.
    Refused(StartupError),
    Uncertain,
}

impl From<Uncertain> for RunError {
    fn from(_: Uncertain) -> Self {
        Self::Uncertain
    }
}

pub struct Runner {
    program: PathBuf,
    version: Option<[u8; 3]>,
    #[cfg(windows)]
    pinned: Option<[u8; 24]>,
}

impl Runner {
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            version: None,
            #[cfg(windows)]
            pinned: None,
        }
    }

    /// The trusted host pins the executable. The worker must also match
    /// this CPython release before it compiles or executes the user's code.
    pub fn for_version(program: PathBuf, version: [u8; 3]) -> Self {
        Self {
            version: Some(version),
            ..Self::new(program)
        }
    }

    /// The host holds the file and ancestor handles for the entire run.
    #[cfg(windows)]
    pub fn with_file_id(mut self, id: [u8; 24]) -> Self {
        self.pinned = Some(id);
        self
    }

    /// Call off the UI thread. All logs and error fields are untrusted local data. Never send them to telemetry.
    pub fn run(&self, script: &Script, stop: impl Fn() -> bool) -> Result<Report, RunError> {
        #[cfg(any(windows, test))]
        if self.program.is_absolute() {
            return host::run(self, script, stop);
        }
        #[cfg(not(any(windows, test)))]
        let _ = (&self.program, self.version, script, stop);
        Ok(Report {
            logs: vec![],
            logs_cut: false,
            outcome: Err(Problem::CannotStart),
        })
    }
}

pub const VIRTUAL_ENV_EN: &str =
    "This Python belongs to a virtual environment. Choose the Python it was made from.";
pub const VIRTUAL_ENV_VI: &str =
    "Python này thuộc một môi trường ảo. Hãy chọn bản Python đã dùng để tạo môi trường đó.";

pub const SHORTCUT_EN: &str =
    "This is a shortcut to Python. Choose python.exe in the folder where Python is installed.";
pub const SHORTCUT_VI: &str =
    "Đây là lối tắt đến Python. Hãy chọn python.exe trong thư mục cài đặt Python.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupError {
    VirtualEnvironment,
    Shortcut,
    Unverified,
}

#[cfg(any(windows, test))]
fn check_venv(path: &std::path::Path) -> Result<(), StartupError> {
    #[cfg(windows)]
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use StartupError::{Unverified, VirtualEnvironment};

    let dir = path
        .parent()
        .filter(|_| path.is_absolute())
        .ok_or(Unverified)?;
    for folder in [Some(dir), dir.parent()].into_iter().flatten() {
        // Even an empty file, directory or dangling link at this name
        // disqualifies the installation.
        match std::fs::symlink_metadata(folder.join("pyvenv.cfg")) {
            Ok(_) => return Err(VirtualEnvironment),
            #[cfg(windows)]
            Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => continue,
            #[cfg(not(windows))]
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(Unverified),
        }
    }
    Ok(())
}

/// Check at selection and again on the bounded launcher thread. Never try to
/// predict which executable a redirector will choose by parsing its config.
#[cfg(any(windows, test))]
fn check_site(path: &std::path::Path) -> Result<(), StartupError> {
    check_venv(path)?;
    check_pth(path)
}

#[cfg(any(windows, test))]
fn check_pth(path: &std::path::Path) -> Result<(), StartupError> {
    use std::{
        fs,
        io::{self, Read},
        path::Path,
    };
    use StartupError::Unverified;

    fn config(path: &Path) -> io::Result<String> {
        let mut text = String::new();
        // Modules/getpath.c reads less than 32 KiB during startup.
        const MAX: usize = 32 * 1024;
        fs::File::open(path)?
            .take(MAX as u64)
            .read_to_string(&mut text)?;
        if text.len() >= MAX || text.contains('\0') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(text)
    }

    // CPython 3.12+ Modules/getpath.py, DETECT _pth FILE and SET pythonpath:
    // library, executable, real_executable (replace .dll/.exe with ._pth).
    // Check all candidate Python DLL names, including free-threaded builds,
    // without loading a DLL or trusting the version claimed by the caller.
    fn inspect(dir: &Path) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with("python") && name.ends_with("._pth") {
                let text = config(&entry.path())?;
                if text.lines().any(|line| {
                    let directive = line.split_once('#').map_or(line, |(code, _)| code);
                    // str.strip also recognizes the ASCII information separators.
                    directive
                        .trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
                        == "import site"
                }) {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
            }
        }
        Ok(())
    }

    let dir = path
        .parent()
        .filter(|_| path.is_absolute())
        .ok_or(Unverified)?;
    inspect(dir).map_err(|_| Unverified)
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::check_base;

#[cfg(any(windows, test))]
mod host {
    use super::*;
    use crate::{Cell, Data, Kind, MAX_DATA_BYTES, MAX_LOGS, MAX_LOG_CHARS, MAX_TIME, MAX_WHOLE};
    use std::{
        collections::HashSet,
        io::{self, Read, Write},
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc, Arc, Mutex,
        },
        thread,
        time::{Duration, Instant},
    };

    #[cfg(windows)]
    use super::windows::Process;
    pub(super) const WORKER: &str = include_str!("python_worker.py");
    pub(super) const POLL: Duration = Duration::from_millis(10);
    const CLEANUP: Duration = Duration::from_secs(2);

    fn distinct<'a>(mut names: impl Iterator<Item = &'a String>) -> bool {
        let mut seen = HashSet::new();
        names.all(|n| !n.trim().is_empty() && seen.insert(n))
    }

    fn day(s: &str) -> bool {
        if s.len() != 10
            || !s.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 4 | 7) {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
        {
            return false;
        }
        let y = s[..4].parse::<u32>().unwrap();
        let days = match &s[5..7] {
            "02" if y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400)) => 29,
            "02" => 28,
            "04" | "06" | "09" | "11" => 30,
            "01" | "03" | "05" | "07" | "08" | "10" | "12" => 31,
            _ => return false,
        };
        y > 0 && (1..=days).contains(&s[8..].parse::<u32>().unwrap())
    }

    // Check nested JSON without building a second tree. A duplicate key
    // would silently lose an input when CPython turns the object into a dict.
    struct Json;
    impl<'de> serde::Deserialize<'de> for Json {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(Json)
        }
    }
    impl<'de> serde::de::Visitor<'de> for Json {
        type Value = Self;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a JSON value")
        }
        fn visit_unit<E>(self) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
            while seq.next_element::<Json>()?.is_some() {}
            Ok(self)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
            let mut keys = HashSet::new();
            while let Some(key) = map.next_key::<String>()? {
                if !keys.insert(key) {
                    return Err(serde::de::Error::custom("duplicate key"));
                }
                map.next_value::<Json>()?;
            }
            Ok(self)
        }
    }

    fn validate(name: &str, value: &Data) -> Result<Kind, Problem> {
        let exact = |n: &i64| {
            if (-MAX_WHOLE..=MAX_WHOLE).contains(n) {
                Ok(())
            } else {
                Err(Problem::InexactNumber(name.into()))
            }
        };
        Ok(match value {
            Data::Text(_) => Kind::Text,
            Data::YesNo(_) => Kind::YesNo,
            Data::List(_) => Kind::List,
            Data::Whole(n) => {
                exact(n)?;
                Kind::Whole
            }
            Data::Date(s) if day(s) => Kind::Date,
            Data::Json(s) => {
                budget(s.as_bytes(), 128)?;
                if serde_json::from_str::<Json>(s).is_err() {
                    return Err(Problem::WrongKind(name.into()));
                }
                Kind::Json
            }
            Data::Table(t) => {
                if !distinct(t.columns.iter()) || t.columns.iter().any(|c| c.len() > 80) {
                    return Err(Problem::ColumnName(name.into()));
                }
                for row in &t.rows {
                    if row.len() != t.columns.len() {
                        return Err(Problem::WrongKind(name.into()));
                    }
                    for c in row {
                        if let Cell::Whole(n) = c {
                            exact(n)?
                        }
                    }
                }
                Kind::Table
            }
            _ => return Err(Problem::WrongKind(name.into())),
        })
    }

    struct Limited(Vec<u8>);
    impl Write for Limited {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if b.len() > MAX_DATA_BYTES - self.0.len() {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            self.0.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn request(script: &Script, version: Option<[u8; 3]>) -> Result<Vec<u8>, Problem> {
        crate::runner::check(script)?;
        let mut bytes = Limited(vec![]);
        serde_json::to_writer(&mut bytes, &(version, script)).map_err(|_| Problem::TooMuchData)?;
        if !distinct(script.inputs.iter().map(|x| &x.0))
            || !distinct(script.results.iter().map(|x| &x.0))
        {
            return Err(Problem::Broken);
        }
        for (name, value) in &script.inputs {
            validate(name, value)?;
        }
        Ok(bytes.0)
    }

    // The wire has shallow fixed containers. JSON payloads are quoted
    // strings here. Count every possible element before serde reserves any
    // Vec, including empty values and containers. Charge 128 bytes per
    // slot for Vec growth, tags and owned strings, plus the wire itself.
    pub(super) fn budget(bytes: &[u8], max_depth: usize) -> Result<(), Problem> {
        let mut left = (128 * 1024 * 1024usize)
            .checked_sub(bytes.len())
            .ok_or(Problem::TooMuchData)?;
        let mut depth = 0usize;
        let mut quoted = false;
        let mut escaped = false;
        for &byte in bytes {
            if quoted {
                if escaped {
                    escaped = false
                } else if byte == b'\\' {
                    escaped = true
                } else if byte == b'"' {
                    quoted = false
                }
                continue;
            }
            match byte {
                b'"' => quoted = true,
                b'[' | b'{' => {
                    depth += 1;
                    if depth > max_depth {
                        return Err(Problem::Broken);
                    }
                    left = left.checked_sub(128).ok_or(Problem::TooMuchData)?;
                }
                b',' => left = left.checked_sub(128).ok_or(Problem::TooMuchData)?,
                b']' | b'}' => depth = depth.checked_sub(1).ok_or(Problem::Broken)?,
                _ => (),
            }
        }
        if quoted || depth != 0 {
            return Err(Problem::Broken);
        }
        Ok(())
    }

    fn reply(script: &Script, bytes: &[u8]) -> Result<Vec<Data>, Problem> {
        budget(bytes, 8).map_err(|_| Problem::Broken)?;
        let answer: Result<Vec<(String, Data)>, Problem> =
            serde_json::from_slice(bytes).map_err(|_| Problem::Broken)?;
        // Require the exact compact shape, including object fields, even for
        // serde structs which also accept arrays and ignore extra fields.
        if serde_json::to_vec(&answer).map_err(|_| Problem::Broken)? != bytes {
            return Err(Problem::Broken);
        }
        let values = answer.map_err(|mut p| {
            // Even a direct wire reply may invent a position within the
            // source. Treat it only as a hint, never as evidence of execution.
            if let Problem::Syntax { line, .. } | Problem::Threw { line, .. } = &mut p {
                let code = script.code.replace("\r\n", "\n").replace('\r', "\n");
                *line = line.filter(|n| (1..=code.lines().count()).contains(&(*n as usize)));
            }
            let declared = |n: &str| script.results.iter().any(|(name, _)| name == n);
            match &p {
                Problem::Syntax { message, .. } if message == "SyntaxError" => p,
                Problem::Threw { message, .. }
                    if matches!(
                        message.as_str(),
                        "Exception"
                            | "ValueError"
                            | "TypeError"
                            | "KeyError"
                            | "IndexError"
                            | "NameError"
                            | "ZeroDivisionError"
                    ) =>
                {
                    p
                }
                Problem::WrongKind(n) | Problem::MissingResult(n) if declared(n) => p,
                Problem::CannotStart
                | Problem::NoResults
                | Problem::MemoryLimit
                | Problem::HalfCharacter
                | Problem::TooMuchData => p,
                _ => Problem::Broken,
            }
        })?;
        if values.len() != script.results.len() {
            return Err(Problem::Broken);
        }
        values
            .into_iter()
            .zip(&script.results)
            .map(|((name, v), (expected, kind))| {
                if name != *expected {
                    return Err(Problem::Broken);
                }
                if validate(&name, &v) != Ok(*kind) {
                    return Err(Problem::Broken);
                }
                Ok(v)
            })
            .collect()
    }

    enum Event {
        Written,
        Output(Vec<u8>),
        Logs(Logs),
        Failed,
    }

    // If the OS does not complete cancellation in time, retain ownership
    // and refuse another launch until all outstanding I/O has been reaped.
    static PENDING: Mutex<Vec<thread::JoinHandle<()>>> = Mutex::new(Vec::new());

    #[cfg(windows)]
    pub(super) fn retain(task: thread::JoinHandle<()>) -> Result<(), Uncertain> {
        PENDING.lock().map_err(|_| Uncertain)?.push(task);
        Ok(())
    }

    // Always issue the first cleanup request, even at an expired deadline.
    #[cfg(any(windows, test))]
    pub(super) fn supervise(
        end: Instant,
        mut terminate_and_verify: impl FnMut() -> Result<bool, Uncertain>,
    ) -> Result<(), Uncertain> {
        loop {
            if terminate_and_verify()? {
                return Ok(());
            }
            if Instant::now() >= end {
                return Err(Uncertain);
            }
            thread::sleep(POLL);
        }
    }

    #[cfg(windows)]
    use super::windows::signaled;

    #[cfg(not(windows))]
    fn signaled(task: &thread::JoinHandle<()>) -> bool {
        task.is_finished()
    }

    pub(super) struct Slot<'a>(&'a AtomicBool);

    impl Drop for Slot<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }

    pub(super) fn acquire<'a>(
        busy: &'a AtomicBool,
        deadline: Instant,
        stop: &impl Fn() -> bool,
    ) -> Result<Slot<'a>, Problem> {
        loop {
            let slot = (!busy.swap(true, Ordering::AcqRel)).then(|| Slot(busy));
            // Check again on the successful iteration, including after a
            // sleep. The guard releases the slot on every early return.
            if stop() {
                return Err(Problem::Stopped);
            }
            if Instant::now() >= deadline {
                return Err(Problem::TimeLimit);
            }
            if let Some(slot) = slot {
                return Ok(slot);
            }
            thread::sleep(POLL);
        }
    }

    pub(super) struct LaunchWindow {
        pub(super) deadline: Instant,
        pub(super) revoked: AtomicBool,
    }

    impl LaunchWindow {
        pub(super) fn open(&self) -> bool {
            !self.revoked.load(Ordering::Acquire) && Instant::now() < self.deadline
        }
    }

    pub(super) fn reap() -> Result<(), Uncertain> {
        let mut pending = PENDING.lock().map_err(|_| Uncertain)?;
        if pending.iter().any(|t| !signaled(t)) {
            #[cfg(windows)]
            for t in pending.iter() {
                super::windows::cancel(t)
            }
            return Err(Uncertain);
        }
        for task in std::mem::take(&mut *pending) {
            task.join().map_err(|_| Uncertain)?;
        }
        Ok(())
    }

    fn read(
        mut pipe: impl Read,
        budget: Arc<AtomicUsize>,
        logs: bool,
        cancelled: Arc<AtomicBool>,
    ) -> Event {
        let mut buf = [0; 16384];
        let mut bytes = Vec::new();
        let mut lines = Logs::default();
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Event::Failed;
            }
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if budget
                        .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                            left.checked_sub(n)
                        })
                        .is_err()
                    {
                        return Event::Failed;
                    }
                    if logs {
                        lines.append(&buf[..n])
                    } else {
                        bytes.extend_from_slice(&buf[..n]);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Event::Failed,
            }
        }
        if logs {
            if !lines.line.is_empty() {
                lines.flush(false)
            }
            Event::Logs(lines)
        } else {
            Event::Output(bytes)
        }
    }

    fn start_io(
        threads: &mut Vec<thread::JoinHandle<()>>,
        cancelled: Arc<AtomicBool>,
        input: impl Write + Send + 'static,
        output: impl Read + Send + 'static,
        logs: impl Read + Send + 'static,
        bytes: Vec<u8>,
    ) -> io::Result<mpsc::Receiver<Event>> {
        let (tx, rx) = mpsc::channel();
        let budget = Arc::new(AtomicUsize::new(MAX_DATA_BYTES));
        let out = tx.clone();
        let stop_output = cancelled.clone();
        let stop_logs = cancelled.clone();
        let available = budget.clone();
        threads.push(thread::Builder::new().spawn(move || {
            let _ = out.send(read(output, available, false, stop_output));
        })?);
        let err = tx.clone();
        threads.push(thread::Builder::new().spawn(move || {
            let _ = err.send(read(logs, budget, true, stop_logs));
        })?);
        threads.push(thread::Builder::new().spawn(move || {
            let mut pipe = input;
            let event = if bytes
                .chunks(16384)
                .all(|chunk| !cancelled.load(Ordering::Acquire) && pipe.write_all(chunk).is_ok())
            {
                Event::Written
            } else {
                Event::Failed
            };
            drop(pipe);
            let _ = tx.send(event);
        })?);
        Ok(rx)
    }

    // Drain all stderr against the shared wire limit, but retain only
    // one bounded undecoded line alongside the final display strings.
    #[derive(Default)]
    struct Logs {
        line: Vec<u8>,
        lines: Vec<String>,
        cut: bool,
    }

    impl Logs {
        fn append(&mut self, chunk: &[u8]) {
            for part in chunk.split_inclusive(|&b| b == b'\n') {
                if self.lines.len() == MAX_LOGS {
                    self.cut = true;
                    return;
                }
                let data = part.strip_suffix(b"\n").unwrap_or(part);
                // One extra byte for CR in a CRLF pair split between reads.
                let keep = data.len().min(4 * MAX_LOG_CHARS + 1 - self.line.len());
                self.line.extend_from_slice(&data[..keep]);
                self.cut |= keep < data.len();
                if data.len() != part.len() {
                    self.flush(true)
                }
            }
        }

        fn flush(&mut self, newline: bool) {
            if newline && self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            let text = String::from_utf8_lossy(&self.line);
            let mut chars = text.chars();
            self.lines
                .push(chars.by_ref().take(MAX_LOG_CHARS).collect());
            self.cut |= chars.next().is_some();
            self.line.clear();
        }
    }

    fn after_drain(
        stop: impl Fn() -> bool,
        expired: impl Fn() -> bool,
        validate: impl FnOnce() -> Result<Vec<Data>, Problem>,
    ) -> Result<Vec<Data>, Problem> {
        if stop() {
            return Err(Problem::Stopped);
        }
        if expired() {
            return Err(Problem::Broken);
        }
        let result = validate();
        if stop() {
            return Err(Problem::Stopped);
        }
        if expired() {
            return Err(Problem::Broken);
        }
        result
    }

    #[test]
    fn deadline_after_drain_skips_reply_validation() {
        assert_eq!(
            after_drain(|| false, || true, || panic!("already expired")),
            Err(Problem::Broken)
        );
    }

    #[test]
    fn deadline_during_validation_discards_success_and_error() {
        use std::cell::Cell;
        for wire in [br#"{"Ok":[]}"#.as_slice(), br#"{"Err":"NoResults"}"#] {
            let script = Script {
                code: "pass".into(),
                time: MAX_TIME,
                inputs: vec![],
                results: vec![],
            };
            let expired = Cell::new(false);
            let result = after_drain(
                || false,
                || expired.get(),
                || {
                    let checked = reply(&script, wire);
                    assert!(matches!(checked, Ok(_) | Err(Problem::NoResults)));
                    expired.set(true);
                    checked
                },
            );
            assert!(expired.get());
            assert_eq!(result, Err(Problem::Broken));
        }
    }

    pub(super) fn run(
        runner: &Runner,
        script: &Script,
        stop: impl Fn() -> bool,
    ) -> Result<Report, RunError> {
        let mut report = Report {
            logs: vec![],
            logs_cut: false,
            outcome: Err(Problem::Broken),
        };
        if stop() {
            report.outcome = Err(Problem::Stopped);
            return Ok(report);
        }
        reap()?;
        let deadline = Instant::now() + script.time.min(MAX_TIME);
        if Instant::now() >= deadline {
            report.outcome = Err(Problem::TimeLimit);
            return Ok(report);
        }
        let bytes = match request(script, runner.version) {
            Ok(b) => b,
            Err(e) => {
                report.outcome = Err(e);
                return Ok(report);
            }
        };
        if stop() {
            report.outcome = Err(Problem::Stopped);
            return Ok(report);
        }
        if Instant::now() >= deadline {
            report.outcome = Err(Problem::TimeLimit);
            return Ok(report);
        }
        #[cfg(windows)]
        let started = Process::launch(runner, deadline, &stop)?;
        #[cfg(not(windows))]
        let started = Process::start(&runner.program).map_err(|_| Problem::CannotStart);
        let (mut process, input, output, logs) = match started {
            Ok(p) => p,
            Err(e) => {
                report.outcome = Err(e);
                return Ok(report);
            }
        };
        let mut threads = Vec::new();
        let cancel_io = Arc::new(AtomicBool::new(false));
        let events = start_io(&mut threads, cancel_io.clone(), input, output, logs, bytes);
        let mut written = false;
        let mut answer = None;
        let mut logged = false;
        let mut failed = false;
        let mut accept = |event| match event {
            Event::Written => written = true,
            Event::Output(bytes) => answer = Some(bytes),
            Event::Logs(logs) => {
                report.logs = logs.lines;
                report.logs_cut = logs.cut;
                logged = true
            }
            Event::Failed => failed = true,
        };
        #[cfg(windows)]
        let resume = || process.resume();
        #[cfg(not(windows))]
        let resume = || true;
        let status = if stop() {
            Err(Problem::Stopped)
        } else if Instant::now() >= deadline {
            Err(Problem::TimeLimit)
        } else if events.is_err() || !resume() {
            Err(Problem::CannotStart)
        } else if let Ok(rx) = &events {
            loop {
                if stop() {
                    break Err(Problem::Stopped);
                }
                if Instant::now() >= deadline {
                    break Err(Problem::Broken);
                }
                match process.status() {
                    Ok(Some(true)) => break Ok(()),
                    Ok(Some(false)) | Err(_) => break Err(Problem::Broken),
                    Ok(None) => {}
                }
                match rx.recv_timeout(POLL) {
                    Ok(Event::Failed) => break Err(Problem::Broken),
                    Ok(event) => accept(event),
                    Err(mpsc::RecvTimeoutError::Disconnected) => thread::sleep(POLL),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        } else {
            Err(Problem::Broken)
        };
        // Never wait for EOF before terminating descendants that may hold pipes.
        let end = Instant::now() + CLEANUP;
        let cleanup = process.finish(end);
        // Give buffered data a chance to drain, then repeatedly interrupt
        // any outstanding synchronous operation (including a late entry).
        let drain = Instant::now() + Duration::from_millis(250);
        let mut cancelled = false;
        while threads.iter().any(|t| !signaled(t)) {
            if Instant::now() >= drain || cleanup.is_err() {
                cancelled = true;
                cancel_io.store(true, Ordering::Release);
                #[cfg(windows)]
                for t in &threads {
                    super::windows::cancel(t)
                }
            }
            if Instant::now() >= end + Duration::from_millis(500) {
                PENDING.lock().map_err(|_| Uncertain)?.extend(threads);
                return Err(RunError::Uncertain);
            }
            thread::sleep(Duration::from_millis(1));
        }
        for t in threads {
            t.join().map_err(|_| Uncertain)?;
        }
        cleanup?;
        if cancelled {
            return Err(RunError::Uncertain);
        }
        if let Ok(rx) = events {
            for event in rx.try_iter() {
                accept(event)
            }
        }
        report.outcome = status.and_then(|()| {
            // Past resume a transport error is never a script error. Only a
            // complete reply can report an ordinary limit such as TooMuchData.
            if failed || !written || !logged {
                return Err(Problem::Broken);
            }
            after_drain(
                &stop,
                || Instant::now() >= deadline,
                || reply(script, &answer.ok_or(Problem::Broken)?),
            )
        });
        Ok(report)
    }

    // Only synthetic protocol fixtures run without a Job.
    #[cfg(all(test, not(windows)))]
    struct Process(std::process::Child);
    #[cfg(all(test, not(windows)))]
    impl Process {
        fn start(
            path: &std::path::Path,
        ) -> io::Result<(
            Self,
            std::process::ChildStdin,
            std::process::ChildStdout,
            std::process::ChildStderr,
        )> {
            use std::process::{Command, Stdio};
            let mut p = Command::new(path)
                .env_clear()
                .args(["-I", "-S", "-X", "utf8", "-u", "-c", WORKER])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            let pipes = (
                p.stdin.take().unwrap(),
                p.stdout.take().unwrap(),
                p.stderr.take().unwrap(),
            );
            Ok((Self(p), pipes.0, pipes.1, pipes.2))
        }
        fn status(&mut self) -> io::Result<Option<bool>> {
            self.0.try_wait().map(|s| s.map(|s| s.success()))
        }
        fn finish(&mut self, end: Instant) -> Result<(), Uncertain> {
            let _ = self.0.kill();
            while Instant::now() < end {
                if let Ok(Some(_)) = self.status() {
                    return Ok(());
                }
                thread::sleep(POLL);
            }
            Err(Uncertain)
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::{Cell, Data, Kind, Table, DEFAULT_TIME, MAX_CODE_BYTES, MAX_WHOLE};
    use std::time::{Duration, Instant};

    fn script(code: &str) -> Script {
        Script {
            code: code.into(),
            inputs: vec![],
            results: vec![],
            time: DEFAULT_TIME,
        }
    }
    fn run(s: &Script) -> Report {
        Runner::new("/usr/bin/python3".into())
            .run(s, || false)
            .unwrap()
    }

    #[test]
    fn cpython_round_trip_in_order() {
        let mut s = script("output = dict(reversed(input.items()))");
        let pairs = [
            (Kind::Text, Data::Text("Tiếng Việt 🌍\n\0".into())),
            (Kind::YesNo, Data::YesNo(true)),
            (Kind::Whole, Data::Whole(-MAX_WHOLE)),
            (Kind::Date, Data::Date("2024-02-29".into())),
            (Kind::List, Data::List(vec!["A".into()])),
            (Kind::Json, Data::Json(r#"{"x":[true,null,1]}"#.into())),
            (
                Kind::Table,
                Data::Table(Table {
                    columns: vec!["x".into(), "y".into(), "z".into()],
                    rows: vec![vec![
                        Cell::Whole(1),
                        Cell::YesNo(false),
                        Cell::Text("ok".into()),
                    ]],
                }),
            ),
        ];
        for (i, (kind, value)) in pairs.into_iter().enumerate() {
            s.results.push((i.to_string(), kind));
            s.inputs.push((i.to_string(), value));
        }
        assert_eq!(
            run(&s).outcome,
            Ok(s.inputs.into_iter().map(|(_, v)| v).collect())
        );
    }

    #[test]
    fn log_limits_and_errors() {
        let report=run(&script("import sys\nprint('a',file=sys.stderr)\nprint('🌿'*2001)\nfor i in range(110): print(i)"));
        assert_eq!(report.outcome, Ok(vec![]));
        assert_eq!(report.logs.len(), 100);
        assert_eq!(report.logs[0], "a");
        assert_eq!(report.logs[1].chars().count(), 2000);
        assert!(report.logs_cut);
        let report = run(&script("print('ok')\nraise ValueError('private')"));
        assert_eq!(report.logs, ["ok"]);
        assert_eq!(
            report.outcome,
            Err(Problem::Threw {
                message: "ValueError".into(),
                line: Some(2)
            })
        );
        assert!(matches!(
            run(&script("if :")).outcome,
            Err(Problem::Syntax { line: Some(1), .. })
        ));
    }

    #[test]
    fn startup_and_error_fields_do_not_import_or_echo_user_data() {
        let report = run(&script("import sys\nassert sys.flags.isolated and sys.flags.no_site\nassert 'site' not in sys.modules"));
        assert_eq!(report.outcome, Ok(vec![]));
        let report = run(&script("raise type('PrivateValue', (Exception,), {})()"));
        assert_eq!(
            report.outcome,
            Err(Problem::Threw {
                message: "Exception".into(),
                line: Some(1)
            })
        );
        assert_eq!(
            run(&script("output['PrivateValue'] = 1")).outcome,
            Err(Problem::NoResults)
        );
    }

    #[test]
    fn wrong_release_refuses_before_the_step() {
        let r = Runner::for_version("/usr/bin/python3".into(), [3, 11, 255])
            .run(&script("print('ran')"), || false)
            .unwrap();
        assert_eq!(r.outcome, Err(Problem::CannotStart));
        assert!(r.logs.is_empty());
    }

    #[test]
    fn rejected_before_launch() {
        let mut s = script(&"x".repeat(MAX_CODE_BYTES + 1));
        assert_eq!(run(&s).outcome, Err(Problem::TooMuchCode));
        s.code.clear();
        s.inputs.push(("x".into(), Data::Whole(MAX_WHOLE + 1)));
        assert_eq!(run(&s).outcome, Err(Problem::InexactNumber("x".into())));
        s.inputs.clear();
        s.results = vec![("x".into(), Kind::Text); 2];
        assert_eq!(run(&s).outcome, Err(Problem::Broken));
    }

    #[test]
    fn python_types_and_shape() {
        let wrong = || Problem::WrongKind("x".into());
        for (kind, value, expected) in [
            (Kind::Whole, "True", wrong()),
            (Kind::List, "('x',)", wrong()),
            (Kind::Json, "float('nan')", wrong()),
            (Kind::Json, "{1:2}", wrong()),
            // These arrive as malformed successes, not worker error replies.
            (Kind::Whole, "2**53", Problem::Broken),
            (Kind::Date, "'2025-02-29'", Problem::Broken),
            (
                Kind::Table,
                "dict(columns=['x','x'],rows=[])",
                Problem::Broken,
            ),
            (
                Kind::Table,
                "dict(columns=['x'],rows=[[]])",
                Problem::Broken,
            ),
            (
                Kind::Table,
                "dict(columns=['x'],rows=[[2**53]])",
                Problem::Broken,
            ),
        ] {
            let mut s = script(&format!("output['x']={value}"));
            s.results.push(("x".into(), kind));
            assert_eq!(run(&s).outcome, Err(expected), "{value}");
        }
        let mut s = script("output={'other':1}");
        assert!(matches!(run(&s).outcome, Err(Problem::NoResults)));
        s.results.push(("other".into(), Kind::Whole));
        s.results.push(("missing".into(), Kind::Text));
        assert_eq!(
            run(&s).outcome,
            Err(Problem::MissingResult("missing".into()))
        );
    }

    #[test]
    fn out_of_range_line_in_wire_reply_is_omitted() {
        let s = script(
            r#"import os
os.write(1,b'{"Err":{"Syntax":{"message":"SyntaxError","line":4}}}')
os._exit(0)
"#,
        );
        assert_eq!(
            run(&s).outcome,
            Err(Problem::Syntax {
                message: "SyntaxError".into(),
                line: None
            })
        );
    }

    #[test]
    fn wire_and_exit_are_both_required() {
        for (wire, status) in [
            (r#"{"Ok":[]}"#, 0),
            (r#"{"Ok":[["other",{"Whole":1}]]}"#, 0),
            (r#"{"Ok":[["x",{"Text":"a"}]]}"#, 0),
            (r#"{"Ok":[["x",{"Whole":1}],["x",{"Whole":2}]]}"#, 0),
            (r#"{"Ok":[["x",{"Whole":1}]]}junk"#, 0),
            (r#"{"Err":"Stopped"}"#, 0),
            (r#"{"Ok":[["x",{"Whole":1}]]}"#, 1),
        ] {
            let mut s = script(&format!(
                "import os\nos.write(1,b'{wire}')\nos._exit({status})"
            ));
            s.results.push(("x".into(), Kind::Whole));
            assert_eq!(run(&s).outcome, Err(Problem::Broken));
        }
    }

    #[test]
    fn duplicate_json_keys_are_not_lost() {
        let mut s = script("pass");
        s.inputs
            .push(("j".into(), Data::Json(r#"[{"a":1,"a":2}]"#.into())));
        assert_eq!(run(&s).outcome, Err(Problem::WrongKind("j".into())));
    }

    #[test]
    fn overflow_ends_a_worker_without_waiting_for_eof() {
        let s = script("import os\nchunk=b'x'*65536\nwhile True: os.write(1,chunk)");
        assert_eq!(run(&s).outcome, Err(Problem::Broken));
    }

    #[test]
    fn zero_deadline_never_starts() {
        let mut s = script("pass");
        s.time = Duration::ZERO;
        assert_eq!(
            Runner::new("/missing/interpreter".into())
                .run(&s, || false)
                .unwrap()
                .outcome,
            Err(Problem::TimeLimit)
        );
    }

    #[test]
    fn dense_and_deep_replies_fail_before_deserialization() {
        let wire = format!(
            r#"{{"Ok":[["x",{{"List":[{}""]}}]]}}"#,
            r#""","#.repeat(1_100_000)
        );
        assert_eq!(host::budget(wire.as_bytes(), 8), Err(Problem::TooMuchData));
        assert_eq!(
            host::budget(b"[[[[[[[[[0]]]]]]]]]", 8),
            Err(Problem::Broken)
        );
    }

    #[test]
    fn hostile_stderr_is_truncated_before_lossy_decode() {
        let report = run(&script(
            r#"import os
for _ in range(1000): os.write(2,b'\xff'*65536)
os.write(2,b'\r\nsecond\n')"#,
        ));
        assert_eq!(report.outcome, Ok(vec![]));
        assert!(report.logs_cut);
        assert_eq!(
            report.logs,
            ["�".repeat(crate::MAX_LOG_CHARS), "second".into()]
        );
    }

    #[test]
    fn stop_on_final_slot_iteration_releases_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let busy = AtomicBool::new(true);
        let first = AtomicBool::new(true);
        let end = Instant::now() + Duration::from_secs(1);
        let result = host::acquire(&busy, end, &|| {
            if first.swap(false, Ordering::Relaxed) {
                busy.store(false, Ordering::Release);
                false
            } else {
                true
            }
        });
        assert!(matches!(result, Err(Problem::Stopped)));
        assert!(!busy.load(Ordering::Acquire));
        assert!(matches!(
            host::acquire(&busy, Instant::now(), &|| false),
            Err(Problem::TimeLimit)
        ));
        assert!(!busy.load(Ordering::Acquire));
        drop(host::acquire(&busy, end, &|| false).unwrap());
        assert!(!busy.load(Ordering::Acquire));
    }

    #[test]
    fn delayed_creation_checks_both_revocation_and_time() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut window = host::LaunchWindow {
            deadline: Instant::now() + Duration::from_secs(2),
            revoked: AtomicBool::new(false),
        };
        assert!(window.open());
        window.revoked.store(true, Ordering::Release);
        assert!(!window.open());
        window.revoked.store(false, Ordering::Release);
        window.deadline = Instant::now();
        assert!(!window.open());
    }

    #[test]
    fn supervisor_requires_verified_cleanup_even_on_timeout() {
        let mut attempts = 0;
        let result = host::supervise(Instant::now(), || {
            attempts += 1;
            Ok(false)
        });
        assert_eq!(attempts, 1);
        assert_eq!(result, Err(Uncertain));
        assert_eq!(
            host::supervise(Instant::now(), || Err(Uncertain)),
            Err(Uncertain)
        );
        assert_eq!(host::supervise(Instant::now(), || Ok(true)), Ok(()));
    }

    #[test]
    fn stop_and_timeout() {
        let mut s = script("while True: pass");
        let start = Instant::now();
        let r = Runner::new("/usr/bin/python3".into())
            .run(&s, || start.elapsed() > Duration::from_millis(100))
            .unwrap();
        assert_eq!(r.outcome, Err(Problem::Stopped));
        s.time = Duration::from_millis(100);
        assert_eq!(run(&s).outcome, Err(Problem::Broken));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn traceback_line_must_belong_to_the_source() {
        let mut s = script("import sys, types\nf = sys._getframe()\ntb = types.TracebackType(None, f, f.f_lasti, input['number'])\nraise ValueError().with_traceback(tb)");
        for number in [123456, 5, 0, -2] {
            s.inputs = vec![("number".into(), Data::Whole(number))];
            assert_eq!(
                run(&s).outcome,
                Err(Problem::Threw {
                    message: "ValueError".into(),
                    line: None
                })
            );
        }
    }

    #[test]
    fn raised_syntax_error_uses_the_step_frame() {
        let mut s = script("e = SyntaxError()\ne.lineno = input['secret']\nraise e");
        s.inputs.push(("secret".into(), Data::Whole(123456)));
        assert_eq!(
            run(&s).outcome,
            Err(Problem::Threw {
                message: "Exception".into(),
                line: Some(3)
            })
        );
    }
}

#[test]
fn site_configuration_refuses_any_virtual_environment() {
    let root = std::env::temp_dir().join(format!("lw-site-{}", std::process::id()));
    let scripts = root.join("env/Scripts");
    let base = root.join("base");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::create_dir(&base).unwrap();
    let exe = scripts.join("python.exe");
    std::fs::write(&exe, []).unwrap();
    std::fs::write(base.join("python.exe"), []).unwrap();
    for name in ["python._pth", "python312._pth", "python314t._pth"] {
        let path = scripts.join(name);
        std::fs::write(&path, "python312.zip\r\n.\r\n#import site\r\n").unwrap();
        assert!(check_site(&exe).is_ok());
        std::fs::write(&path, "  import site # local\r\n").unwrap();
        assert!(check_site(&exe).is_err(), "{name}");
        std::fs::remove_file(path).unwrap();
    }
    for dir in [&scripts, scripts.parent().unwrap()] {
        let cfg = dir.join("pyvenv.cfg");
        for content in [
            format!("home = {}\r\n", base.display()),
            format!("# home = other\r\nhome = {}\r\n", base.display()),
            String::new(),
        ] {
            std::fs::write(&cfg, content).unwrap();
            assert_eq!(check_site(&exe), Err(StartupError::VirtualEnvironment));
        }
        std::fs::remove_file(&cfg).unwrap();
        std::fs::create_dir(&cfg).unwrap();
        assert_eq!(check_site(&exe), Err(StartupError::VirtualEnvironment));
        std::fs::remove_dir(&cfg).unwrap();
    }
    std::fs::remove_dir_all(root).unwrap();
}
