use super::*;
use crate::{
    session::{
        actions::{Check, Effect, Login, Secret},
        Ready, Session,
        Target::Css,
    },
    windows::Vendor,
};
use serde_json::json;
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, IsTerminal, Seek, SeekFrom, Write},
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, SYSTEMTIME},
    Security::Cryptography::{
        BCryptGenRandom, BCryptHash, BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    },
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    },
    System::{
        Com::CoTaskMemFree,
        Console::{
            GetConsoleMode, GetStdHandle, ReadConsoleW, SetConsoleMode, ENABLE_ECHO_INPUT,
            ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, STD_INPUT_HANDLE,
        },
        SystemInformation::GetSystemTime,
    },
    UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath},
};

const FILE_ERROR: Error = Error::Navigation("intent or log unavailable");
const CONSOLE_ERROR: Error = Error::Navigation("console input unavailable");
const INTENT_LIMIT: u64 = PLAN_LIMIT + 4096;
const WAIT: Duration = Duration::from_secs(12);

pub fn main() -> ExitCode {
    match command() {
        Ok(Outcome::Written | Outcome::Present) => ExitCode::SUCCESS,
        Ok(result) => {
            eprintln!("{}", result.word());
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn command() -> Result<Outcome> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().ok_or(BAD_PLAN)?);
    if args.next().is_some() {
        return Err(BAD_PLAN);
    }
    let plan = Plan::load(&path)?;
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(CONSOLE_ERROR);
    }
    let store = Store::open(&local_app_data()?, &plan)?;
    let pending = Intent::open(&store, &plan)?;
    let mark = match pending.as_ref() {
        Some(intent) => intent.mark.clone(),
        None => new_mark()?,
    };
    println!(
        "Server {}\nAddress {}\nOrder ID {}\nOrder reference {}\nMark {}",
        plan.server, plan.address, plan.order, plan.order_text, mark
    );
    print!("Type the server host name: ");
    io::stdout().flush().map_err(|_| CONSOLE_ERROR)?;
    let typed = ConsoleLine::read(false)?;
    let confirmation =
        plan.confirm(&String::from_utf16(typed.units()).map_err(|_| CONSOLE_ERROR)?)?;
    let setup = confirmation.setup(&plan)?;
    if let Some(result) = pending.as_ref().and_then(Intent::finished) {
        if matches!(result, Outcome::Written | Outcome::Present) {
            println!("{}", result.word());
        }
        return Ok(result);
    }
    print!("Password: ");
    io::stdout().flush().map_err(|_| CONSOLE_ERROR)?;
    let secret = Secret::from_wide(ConsoleLine::read(true)?.units())?;
    println!();
    execute(
        &plan,
        setup,
        Work {
            store: &store,
            mark,
            pending,
            secret,
        },
    )
}

struct ConsoleLine {
    data: Box<[u16; 4098]>,
    len: usize,
}
impl ConsoleLine {
    fn units(&self) -> &[u16] {
        &self.data[..self.len]
    }

    fn read(secret: bool) -> Result<Self> {
        struct Mode(HANDLE, u32, bool);
        impl Mode {
            fn restore(&mut self) -> Result<()> {
                // SAFETY: the borrowed standard console handle is still open.
                if unsafe { SetConsoleMode(self.0, self.1) } == 0 {
                    return Err(CONSOLE_ERROR);
                }
                self.2 = true;
                Ok(())
            }
        }
        impl Drop for Mode {
            fn drop(&mut self) {
                if !self.2 {
                    let _ = self.restore();
                }
            }
        }

        let mut line = Self {
            data: Box::new([0; 4098]),
            len: 0,
        };
        let mut count = 0;
        let mut mode = 0;
        // SAFETY: the standard handle is borrowed and ReadConsoleW writes at most data.len() units.
        unsafe {
            let console = GetStdHandle(STD_INPUT_HANDLE);
            if console == INVALID_HANDLE_VALUE || GetConsoleMode(console, &mut mode) == 0 {
                return Err(CONSOLE_ERROR);
            }
            let mut restore = secret.then(|| Mode(console, mode, false));
            if secret
                && SetConsoleMode(
                    console,
                    (mode | ENABLE_LINE_INPUT) & !(ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT),
                ) == 0
            {
                return Err(CONSOLE_ERROR);
            }
            let read = ReadConsoleW(
                console,
                line.data.as_mut_ptr().cast(),
                line.data.len() as u32,
                &mut count,
                std::ptr::null(),
            );
            if let Some(mode) = &mut restore {
                mode.restore()?;
            }
            if read == 0 {
                return Err(CONSOLE_ERROR);
            }
        }
        let units = &line.data[..count as usize];
        let units = units
            .strip_suffix(&[13, 10])
            .or_else(|| units.strip_suffix(&[10]))
            .or_else(|| units.strip_suffix(&[13]))
            .ok_or(CONSOLE_ERROR)?;
        if units.is_empty() || units.iter().any(|unit| *unit < 32) {
            return Err(CONSOLE_ERROR);
        }
        line.len = units.len();
        Ok(line)
    }
}
impl Drop for ConsoleLine {
    fn drop(&mut self) {
        for unit in self.data.iter_mut() {
            // SAFETY: each unit belongs to the live input buffer.
            unsafe {
                std::ptr::write_volatile(unit, 0);
            }
        }
    }
}

fn new_mark() -> Result<String> {
    let mut now = SYSTEMTIME::default();
    let mut random = [0u8; 4];
    // SAFETY: both pointers refer to writable buffers of the declared sizes.
    unsafe {
        GetSystemTime(&mut now);
        if BCryptGenRandom(
            std::ptr::null_mut(),
            random.as_mut_ptr(),
            4,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        ) != 0
        {
            return Err(Error::Protocol);
        }
    }
    Ok(format!(
        "Lensweft test {:04}-{:02}-{:02}T{:02}:{:02}Z {:08x}",
        now.wYear,
        now.wMonth,
        now.wDay,
        now.wHour,
        now.wMinute,
        u32::from_be_bytes(random)
    ))
}

fn is_mark(value: &str) -> bool {
    let Some(value) = value.strip_prefix("Lensweft test ") else {
        return false;
    };
    let Some((minute, nonce)) = value.split_once(' ') else {
        return false;
    };
    let bytes = minute.as_bytes();
    if bytes.len() != 17
        || nonce.len() != 8
        || !nonce
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return false;
    }
    bytes.iter().enumerate().all(|(i, byte)| match i {
        4 | 7 => *byte == b'-',
        10 => *byte == b'T',
        13 => *byte == b':',
        16 => *byte == b'Z',
        _ => byte.is_ascii_digit(),
    }) && &bytes[5..7] >= b"01"
        && &bytes[5..7] <= b"12"
        && &bytes[8..10] >= b"01"
        && &bytes[8..10] <= b"31"
        && &bytes[11..13] <= b"23"
        && &bytes[14..16] <= b"59"
}

fn local_app_data() -> Result<PathBuf> {
    let mut raw = std::ptr::null_mut();
    // SAFETY: the Known Folder call writes an allocated NUL-terminated string.
    unsafe {
        let status =
            SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, std::ptr::null_mut(), &mut raw);
        let path = if status >= 0 && !raw.is_null() {
            let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
            Ok(PathBuf::from(OsString::from_wide(
                std::slice::from_raw_parts(raw, len),
            )))
        } else {
            Err(FILE_ERROR)
        };
        CoTaskMemFree(raw.cast());
        path
    }
}

struct Store {
    dir: PathBuf,
    intent: PathBuf,
    _folders: [File; 3],
}

impl Store {
    fn open(root: &Path, plan: &Plan) -> Result<Self> {
        // The origin uses canonical HTTPS with an explicit port. Hash the
        // host, port and order so long DNS names still fit in one component.
        let origin = plan.server.strip_prefix("https://").ok_or(FILE_ERROR)?;
        let key = format!("{origin}/{}", plan.order);
        let mut hash = [0u8; 32];
        // SAFETY: the input and output buffers have the stated lengths.
        if unsafe {
            BCryptHash(
                BCRYPT_SHA256_ALG_HANDLE,
                std::ptr::null(),
                0,
                key.as_ptr(),
                key.len() as u32,
                hash.as_mut_ptr(),
                hash.len() as u32,
            )
        } != 0
        {
            return Err(FILE_ERROR);
        }
        let name: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        let local = Self::folder(root)?;
        let lensweft = root.join("Lensweft");
        let parent = Self::create_folder(&lensweft)?;
        let dir = lensweft.join("live-note");
        let child = Self::create_folder(&dir)?;
        Ok(Self {
            intent: dir.join(format!("{name}.intent")),
            dir,
            _folders: [child, parent, local],
        })
    }

    fn create_folder(path: &Path) -> Result<File> {
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(FILE_ERROR),
        }
        Self::folder(path)
    }

    fn folder(path: &Path) -> Result<File> {
        let folder = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|_| FILE_ERROR)?;
        let info = folder.metadata().map_err(|_| FILE_ERROR)?;
        if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(FILE_ERROR);
        }
        Ok(folder)
    }
}

struct Intent {
    file: File,
    mark: String,
    result: Option<Outcome>,
    partial_at: Option<u64>,
}
impl Intent {
    fn finished(&self) -> Option<Outcome> {
        self.result.filter(|result| *result != Outcome::Unknown)
    }

    fn open(store: &Store, plan: &Plan) -> Result<Option<Self>> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&store.intent);
        let mut file = match file {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(FILE_ERROR),
        };
        ordinary_file(&file)?;
        let mut data = Vec::new();
        (&mut file)
            .take(INTENT_LIMIT + 1)
            .read_to_end(&mut data)
            .map_err(|_| FILE_ERROR)?;
        if data.len() as u64 > INTENT_LIMIT {
            return Err(FILE_ERROR);
        }
        let record_end = data.iter().position(|b| *b == b'\n').ok_or(FILE_ERROR)? + 1;
        let record: Value = unique_json(&data[..record_end]).ok_or(FILE_ERROR)?;
        let mark = record["mark"]
            .as_str()
            .filter(|mark| is_mark(mark))
            .ok_or(FILE_ERROR)?;
        if record.as_object().map(serde_json::Map::len) != Some(5)
            || record["origin"] != plan.server
            || record["order"] != plan.order
            || record["order_text"] != plan.order_text
            || record["state"] != "intent"
        {
            return Err(FILE_ERROR);
        }
        let (result, partial) = intent_result(&data[record_end..])?;
        Ok(Some(Self {
            file,
            mark: mark.into(),
            result,
            partial_at: partial.map(|offset| (record_end + offset) as u64),
        }))
    }

    fn create(store: &Store, plan: &Plan, mark: &str) -> Result<Self> {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(&store.intent)
            .map_err(|_| FILE_ERROR)?;
        writeln!(
            file,
            "{}",
            json!({"mark":mark,"origin":plan.server,"order":plan.order,"order_text":plan.order_text,"state":"intent"})
        )
        .map_err(|_| FILE_ERROR)?;
        file.sync_all().map_err(|_| FILE_ERROR)?;
        Ok(Self {
            file,
            mark: mark.into(),
            result: None,
            partial_at: None,
        })
    }

    fn finish(&mut self, result: Outcome) -> Result<()> {
        if !intent_transition(self.result, result) {
            return Err(FILE_ERROR);
        }
        if let Some(offset) = self.partial_at {
            self.file.set_len(offset).map_err(|_| FILE_ERROR)?;
            self.file
                .seek(SeekFrom::Start(offset))
                .map_err(|_| FILE_ERROR)?;
        }
        writeln!(self.file, "{}", result.word()).map_err(|_| FILE_ERROR)?;
        self.file.sync_all().map_err(|_| FILE_ERROR)?;
        self.result = Some(result);
        self.partial_at = None;
        Ok(())
    }
}

fn intent_transition(previous: Option<Outcome>, next: Outcome) -> bool {
    matches!(
        (previous, next),
        (
            None,
            Outcome::Written | Outcome::NotWritten | Outcome::Unknown
        ) | (
            None | Some(Outcome::Unknown),
            Outcome::Present | Outcome::Absent
        )
    )
}

fn intent_result(bytes: &[u8]) -> Result<(Option<Outcome>, Option<usize>)> {
    let mut state = None;
    let mut offset = 0;
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        let next = match line {
            b"written\n" => Outcome::Written,
            b"not-written\n" => Outcome::NotWritten,
            b"unknown\n" => Outcome::Unknown,
            b"present\n" => Outcome::Present,
            b"absent\n" => Outcome::Absent,
            partial
                if !partial.ends_with(b"\n") && matches!(state, None | Some(Outcome::Unknown)) =>
            {
                return Ok((state, Some(offset)));
            }
            _ => return Err(FILE_ERROR),
        };
        if !intent_transition(state, next) {
            return Err(FILE_ERROR);
        }
        state = Some(next);
        offset += line.len();
    }
    Ok((state, None))
}

fn ordinary_file(file: &File) -> Result<()> {
    let meta = file.metadata().map_err(|_| FILE_ERROR)?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(FILE_ERROR);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Written,
    NotWritten,
    Unknown,
    Present,
    Absent,
    Foreign,
}
impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::NotWritten => "not-written",
            Self::Unknown => "unknown",
            Self::Present => "present",
            Self::Absent => "absent",
            Self::Foreign => "foreign-note",
        }
    }
}

struct Log {
    file: File,
    major: u32,
}
impl Log {
    fn write(
        &mut self,
        step: &'static str,
        since: Instant,
        result: &'static str,
        rows: usize,
        columns: usize,
    ) -> Result<()> {
        writeln!(
            self.file,
            "{step} {} {result} {rows} {columns} {}",
            since.elapsed().as_millis(),
            self.major
        )
        .map_err(|_| FILE_ERROR)
    }
}

struct Work<'a> {
    store: &'a Store,
    mark: String,
    pending: Option<Intent>,
    secret: Secret,
}

fn execute(plan: &Plan, setup: Setup, work: Work<'_>) -> Result<Outcome> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(work.store.dir.join("live-note.log"))
        .map_err(|_| FILE_ERROR)?;
    ordinary_file(&file)?;
    let mut log = Log { file, major: 0 };
    let start = Instant::now();
    let opened = Session::open(Vendor::Edge, true, setup);
    if let Ok(session) = &opened {
        log.major = session.stop.major;
    }
    log.write(
        "open",
        start,
        if opened.is_ok() { "ok" } else { "error" },
        0,
        0,
    )?;
    let mut session = opened?;
    let step = Instant::now();
    let result = operate(&mut session, plan, work, &mut log);
    let close = session.close();
    log.write(
        "flow",
        step,
        result.as_ref().map_or("error", |value| value.word()),
        0,
        0,
    )?;
    log.write(
        "close",
        step,
        if close.is_ok() { "ok" } else { "error" },
        0,
        0,
    )?;
    close?;
    result
}

fn operate(s: &mut Session, plan: &Plan, mut work: Work<'_>, log: &mut Log) -> Result<Outcome> {
    let t = &plan.selectors;
    let started = Instant::now();
    s.go(0, Ready::Complete)?;
    let login = s.sign_in(
        (Css(&t.user), &plan.user),
        Css(&t.secret_input),
        Css(&t.sign_in),
        work.secret,
        (0, Css(&t.signed_in), Css(&t.refused)),
        || Ok(()),
    );
    match login {
        Login::SignedIn if s.read_text(Css(&t.signed_in))? == plan.signed_in => {
            log.write("sign-in", started, "ok", 0, 0)?;
        }
        Login::Refused if s.read_text(Css(&t.refused))? == plan.refused => {
            log.write("sign-in", started, "refused", 0, 0)?;
            return Err(Error::Navigation("sign-in refused"));
        }
        _ => {
            log.write("sign-in", started, "unknown", 0, 0)?;
            return Err(Error::Readback);
        }
    }
    let started = Instant::now();
    s.go(1, Ready::Complete)?;
    let table = s.read_table(Css(&t.list))?;
    let (rows, columns) = (table.rows.len(), table.columns.len());
    log.write("list", started, "ok", rows, columns)?;
    println!("Rows {rows}, columns {columns}");

    let started = Instant::now();
    // A press independently reloads its proof page. Bind the clicked link too
    // so an allowed link to a different order cannot pass that readback.
    let order_link = format!(r#":is({})[href="{}"]"#, t.open_order, plan.pages[2]);
    if s.press(
        Css(&order_link),
        || Ok(()),
        Check {
            page: 2,
            target: Css(&t.order),
            expected: None,
        },
        WAIT,
    ) != Effect::Done
        || s.read_text(Css(&t.order))? != plan.order_text
    {
        return Err(Error::Readback);
    }
    let note_link = format!(r#":is({})[href="{}"]"#, t.open_note, plan.pages[3]);
    if s.press(
        Css(&note_link),
        || Ok(()),
        Check {
            page: 3,
            target: Css(&t.note),
            expected: None,
        },
        WAIT,
    ) != Effect::Done
        || s.read_text(Css(&t.order))? != plan.order_text
    {
        return Err(Error::Readback);
    }
    if let Some(intent) = &mut work.pending {
        let note = s.read_text(Css(&t.note))?;
        let result = if note.lines().any(|line| line == intent.mark) {
            Outcome::Present
        } else {
            Outcome::Absent
        };
        intent.finish(result)?;
        log.write("reconcile", started, result.word(), 0, 0)?;
        println!("{}", result.word());
        return Ok(result);
    }
    let before = s.begin_set(Check {
        page: 3,
        target: Css(&t.note),
        expected: Some(&work.mark),
    })?;
    if s.read_text(Css(&t.order))? != plan.order {
        return Err(Error::Readback);
    }
    if !before.lines().all(is_mark) {
        log.write("before", started, Outcome::Foreign.word(), 0, 0)?;
        return Ok(Outcome::Foreign);
    }
    log.write("before", started, "ok", 0, 0)?;
    let started = Instant::now();
    if s.press(
        Css(&t.edit),
        || Ok(()),
        Check {
            page: 4,
            target: Css(&t.editor),
            expected: None,
        },
        WAIT,
    ) != Effect::Done
        || s.read_text(Css(&t.order))? != plan.order_text
        || s.read_editor(Css(&t.editor))? != before
    {
        return Err(Error::Readback);
    }
    s.fill(Css(&t.editor), &work.mark)?;
    log.write("edit", started, "ok", 0, 0)?;
    let mut intent = None;
    let started = Instant::now();
    let effect = s.press_set(
        Css(&t.save),
        || {
            intent = Some(Intent::create(work.store, plan, &work.mark)?);
            Ok(())
        },
        WAIT,
    );
    let result = save_outcome(s, plan, effect);
    if let Some(intent) = &mut intent {
        intent.finish(result)?;
    }
    log.write("save", started, result.word(), 0, 0)?;
    if result == Outcome::Written {
        println!("{}", result.word());
    }
    Ok(result)
}

fn save_outcome(s: &mut Session, plan: &Plan, effect: Effect) -> Outcome {
    match effect {
        Effect::Done
            if s.read_text(Css(&plan.selectors.order))
                .is_ok_and(|order| order == plan.order_text) =>
        {
            Outcome::Written
        }
        Effect::NotDone(_) => Outcome::NotWritten,
        _ => Outcome::Unknown,
    }
}

#[cfg(test)]
pub(crate) fn fixture(
    origin: Origin,
    password: &str,
    fixture_mark: &std::sync::OnceLock<String>,
    foreign: &str,
    posts: &std::sync::atomic::AtomicUsize,
    foreign_note: &std::sync::atomic::AtomicBool,
) {
    use std::sync::atomic::Ordering::SeqCst;
    let mark = new_mark().unwrap();
    assert!(is_mark(&mark));
    fixture_mark
        .set(mark.clone())
        .unwrap_or_else(|_| panic!("fixture mark already set"));
    let port = origin.base().rsplit_once(':').unwrap().1.parse().unwrap();
    let confirmation = Plan::parse(fixture_plan(port).to_string().as_bytes())
        .unwrap()
        .confirm_fixture("pinned.test", origin)
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let absent_root = tempfile::tempdir().unwrap();
    let verify_root = tempfile::tempdir().unwrap();
    let plans = tempfile::tempdir().unwrap();
    let plan_a = plans.path().join("a").join("plan.json");
    let plan_b = plans.path().join("b").join("plan.json");
    fs::create_dir(plan_a.parent().unwrap()).unwrap();
    fs::create_dir(plan_b.parent().unwrap()).unwrap();
    fs::write(&plan_a, fixture_plan(port).to_string()).unwrap();
    fs::copy(&plan_a, &plan_b).unwrap();
    let plan = Plan::load(&plan_a).unwrap();
    let run = |root: &Path, path: &Path| {
        let plan = Plan::load(path).unwrap();
        let store = Store::open(root, &plan).unwrap();
        let pending = Intent::open(&store, &plan).unwrap();
        if let Some(result) = pending.as_ref().and_then(Intent::finished) {
            return result;
        }
        execute(
            &plan,
            confirmation.setup(&plan).unwrap(),
            Work {
                store: &store,
                mark: mark.clone(),
                pending,
                secret: Secret::new(password.as_bytes().to_vec()),
            },
        )
        .unwrap_or_else(|error| {
            let log = fs::read_to_string(store.dir.join("live-note.log")).unwrap_or_default();
            let stages = [
                "open",
                "sign-in",
                "list",
                "before",
                "edit",
                "save",
                "reconcile",
            ];
            let latest = log
                .lines()
                .rev()
                .find_map(|line| {
                    let (stage, _) = line.split_once(' ')?;
                    stages.into_iter().find(|fixed| *fixed == stage)
                })
                .unwrap_or("none");
            panic!("live note fixture failed after {latest}: {error:?}")
        })
    };
    let store = Store::open(root.path(), &plan).unwrap();
    foreign_note.store(true, SeqCst);
    assert_eq!(run(root.path(), &plan_a), Outcome::Foreign);
    assert!(!store.intent.exists());
    assert_eq!(posts.load(SeqCst), 0);
    foreign_note.store(false, SeqCst);
    let absent = Store::open(absent_root.path(), &plan).unwrap();
    let mut partial = Intent::create(&absent, &plan, &mark).unwrap();
    partial.finish(Outcome::Unknown).unwrap();
    partial.file.write_all(b"pre").unwrap();
    drop(partial);
    assert_eq!(run(absent_root.path(), &plan_a), Outcome::Absent);
    assert_eq!(run(absent_root.path(), &plan_a), Outcome::Absent);
    assert_eq!(posts.load(SeqCst), 0);
    let mut changed = fixture_plan(port);
    changed["order_text"] = json!("EXAMPLE-008");
    let changed = Plan::parse(changed.to_string().as_bytes()).unwrap();
    let changed_store = Store::open(absent_root.path(), &changed).unwrap();
    assert_eq!(changed_store.intent, absent.intent);
    assert!(matches!(
        Intent::open(&changed_store, &changed),
        Err(FILE_ERROR)
    ));
    assert_eq!(posts.load(SeqCst), 0);
    let legacy_root = tempfile::tempdir().unwrap();
    let legacy = Store::open(legacy_root.path(), &plan).unwrap();
    fs::write(
        &legacy.intent,
        format!(
            "{}\n",
            json!({"mark":mark,"origin":plan.server,"order":plan.order,"state":"intent"})
        ),
    )
    .unwrap();
    assert!(matches!(Intent::open(&legacy, &plan), Err(FILE_ERROR)));
    assert_eq!(run(root.path(), &plan_a), Outcome::Written);
    assert_eq!(run(root.path(), &plan_b), Outcome::Written);
    assert_eq!(posts.load(SeqCst), 1);
    let verify = Store::open(verify_root.path(), &plan).unwrap();
    drop(Intent::create(&verify, &plan, &mark).unwrap());
    assert_eq!(run(verify_root.path(), &plan_b), Outcome::Present);
    assert_eq!(posts.load(SeqCst), 1);
    for dir in [&store.dir, &absent.dir, &verify.dir] {
        let log = std::fs::read_to_string(dir.join("live-note.log")).unwrap();
        assert!(log
            .lines()
            .any(|line| line.starts_with("open ") && !line.ends_with(" 0 0 0")));
        for canary in [
            "pinned.test",
            "192.168.0.1",
            &plan.user,
            &plan.order_text,
            &mark,
            foreign,
            password,
        ] {
            assert!(!log.contains(canary), "canary reached the log");
        }
    }
}

#[cfg(test)]
pub(crate) fn fixture_order_refusal(origin: Origin, password: &str) {
    let port = origin.base().rsplit_once(':').unwrap().1.parse().unwrap();
    let mut value = fixture_plan(port);
    value["read_rules"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":"/card.php","query":{"id":"8","save_lastsearch_values":"1"}}));
    let plan = Plan::parse(value.to_string().as_bytes()).unwrap();
    let confirmation = plan.confirm_fixture("pinned.test", origin).unwrap();
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path(), &plan).unwrap();
    let result = execute(
        &plan,
        confirmation.setup(&plan).unwrap(),
        Work {
            store: &store,
            mark: new_mark().unwrap(),
            pending: None,
            secret: Secret::new(password.as_bytes().to_vec()),
        },
    );
    assert_eq!(result, Err(Error::Readback));
    assert!(!store.intent.exists());
}

#[cfg(test)]
pub(crate) fn fixture_refusal(origin: Origin, password: &str, sign_in: bool, paused_body: bool) {
    let port = origin.base().rsplit_once(':').unwrap().1.parse().unwrap();
    let plan = Plan::parse(fixture_plan(port).to_string().as_bytes()).unwrap();
    let confirmation = plan.confirm_fixture("pinned.test", origin).unwrap();
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path(), &plan).unwrap();
    let mark = new_mark().unwrap();
    let intent = || Intent::create(&store, &plan, &mark).map(drop);
    let mut s = Session::open(Vendor::Edge, true, confirmation.setup(&plan).unwrap()).unwrap();
    let t = &plan.selectors;
    if sign_in {
        s.go(0, Ready::Complete).unwrap();
        assert!(matches!(
            s.sign_in(
                (Css(&t.user), &plan.user),
                Css(&t.secret_input),
                Css(&t.sign_in),
                Secret::new(password.as_bytes().to_vec()),
                (0, Css(&t.signed_in), Css(&t.refused)),
                intent,
            ),
            Login::Unknown
        ));
    } else {
        s.begin_set(Check {
            page: 3,
            target: Css(&t.note),
            expected: Some(&mark),
        })
        .unwrap();
        assert_eq!(s.read_text(Css(&t.order)).unwrap(), plan.order_text);
        assert_eq!(
            s.press(
                Css(&t.edit),
                || Ok(()),
                Check {
                    page: 4,
                    target: Css(&t.editor),
                    expected: None
                },
                WAIT,
            ),
            Effect::Done
        );
        assert_eq!(s.read_text(Css(&t.order)).unwrap(), plan.order_text);
        s.fill(Css(&t.editor), &mark).unwrap();
        if paused_body {
            let mut pending = None;
            let effect = s.swap_in_intent(false, || {
                pending = Some(Intent::create(&store, &plan, &mark)?);
                Ok(())
            });
            assert_eq!(effect, Effect::NotDone(Error::Changed));
            let mut pending = pending.expect("intent must precede Enter");
            pending.finish(save_outcome(&mut s, &plan, effect)).unwrap();
            drop(pending);
            assert_eq!(
                Intent::open(&store, &plan).unwrap().unwrap().finished(),
                Some(Outcome::NotWritten)
            );
            return;
        }
        assert_eq!(
            s.press_set(Css("#save"), intent, WAIT),
            Effect::NotDone(Error::WrongControl)
        );
        s.close().unwrap();
    }
    assert!(!store.intent.exists());
}

#[test]
fn strict_intent_transitions() {
    assert_eq!(intent_result(b""), Ok((None, None)));
    assert_eq!(intent_result(b"written"), Ok((None, Some(0))));
    assert_eq!(
        intent_result(b"unknown\nab"),
        Ok((Some(Outcome::Unknown), Some(8)))
    );
    assert_eq!(
        intent_result(b"unknown\nabsent\n"),
        Ok((Some(Outcome::Absent), None))
    );
    assert_eq!(
        intent_result(b"not-written\n"),
        Ok((Some(Outcome::NotWritten), None))
    );
    for bad in [
        &b"unknown\nunknown\n"[..],
        b"unknown\nwritten\n",
        b"unknown\nnot-written\n",
        b"written\npresent\n",
        b"present\nabsent\n",
        b"not-written\nunknown\n",
        b"absent\npres",
        b"\n",
        b"other\n",
    ] {
        assert_eq!(intent_result(bad), Err(FILE_ERROR));
    }
}
