//! A private suspended parent owns the only inheritable handles. Like the
//! Python launcher, it enters the job atomically, before any code executes.
use super::{Error, Origin, Result};
use std::{
    fs::File,
    mem::{size_of, size_of_val},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, Pipes::CreatePipe, Threading::*},
};

#[cfg(test)]
mod audit;
mod profile;
#[cfg(test)]
mod startup_tests;
mod trust;
pub mod watchdog;
use watchdog::{phase, Phase};

#[derive(Clone, Copy)]
pub enum Vendor {
    Edge,
    #[cfg(test)]
    Chrome,
}

impl Vendor {
    pub fn installed(&self) -> Option<PathBuf> {
        let suffix = match self {
            Self::Edge => r"Microsoft\Edge\Application\msedge.exe",
            #[cfg(test)]
            Self::Chrome => r"Google\Chrome\Application\chrome.exe",
        };
        [r"C:\Program Files", r"C:\Program Files (x86)"]
            .into_iter()
            .map(|base| Path::new(base).join(suffix))
            .find(|p| p.is_file())
    }
}

fn check(ok: i32) -> Result<()> {
    if ok == 0 {
        Err(Error::Launch)
    } else {
        Ok(())
    }
}

fn pipe() -> Result<(File, File)> {
    let (mut r, mut w) = (null_mut(), null_mut());
    // SAFETY: CreatePipe gives ownership of two non-inheritable handles on success.
    unsafe {
        check(CreatePipe(&mut r, &mut w, null(), 0))?;
        Ok((File::from_raw_handle(r), File::from_raw_handle(w)))
    }
}

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: storage was initialized once and is still live.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) }
    }
}

fn suspended(
    exe: &Path,
    args: &str,
    key: u32,
    value: HANDLE,
) -> Result<(OwnedHandle, OwnedHandle)> {
    let app: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut command: Vec<_> = format!("\"{}\" {args}", exe.display())
        .encode_utf16()
        .chain([0])
        .collect();
    let cwd: Vec<_> = exe
        .parent()
        .ok_or(Error::Launch)?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    // SAFETY: aligned list and attribute, command line, application and
    // working directory remain live through creation. No thread is resumed here.
    unsafe {
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
        if size == 0 {
            return Err(Error::Launch);
        }
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 1, 0, &mut size))?;
        let _guard = Attributes(storage);
        check(UpdateProcThreadAttribute(
            list,
            0,
            key as usize,
            (&raw const value).cast(),
            size_of_val(&value),
            null_mut(),
            null(),
        ))?;
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                ..Default::default()
            },
            lpAttributeList: list,
        };
        let mut info = PROCESS_INFORMATION::default();
        check(CreateProcessW(
            app.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            (key == PROC_THREAD_ATTRIBUTE_PARENT_PROCESS).into(),
            CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            null(),
            cwd.as_ptr(),
            &startup.StartupInfo,
            &mut info,
        ))?;
        Ok((
            OwnedHandle::from_raw_handle(info.hProcess),
            OwnedHandle::from_raw_handle(info.hThread),
        ))
    }
}

fn job() -> Result<OwnedHandle> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: unnamed job, owned handle and matching buffer type.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(Error::Launch);
        }
        let job = OwnedHandle::from_raw_handle(raw);
        check(SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ))?;
        Ok(job)
    }
}

fn launch(
    supervisor: std::sync::Weak<OwnedHandle>,
    vendor: Vendor,
    exe: &Path,
    profile: &Path,
    headless: bool,
    origin: &Origin,
    startup: &Startup,
) -> Result<(File, File, u32)> {
    let cancelled = &startup.stop.cancelled;
    phase(Phase::Trust);
    startup.check("executable trust");
    let (_pins, major) = trust::pin(&vendor, exe)?;
    startup.check("policy before parent creation");
    trust::no_override(&vendor)?;
    if cancelled.load(Ordering::Acquire) {
        return Err(Error::Stopped);
    }
    phase(Phase::Launch);
    startup.check("browser pipes");
    let (input, writer) = pipe()?;
    let (reader, output) = pipe()?;
    startup.check("suspended parent creation");
    let job = supervisor.upgrade().ok_or(Error::Stopped)?;
    let (parent, _thread) =
        suspended(exe, "", PROC_THREAD_ATTRIBUTE_JOB_LIST, job.as_raw_handle())?;

    drop(job);
    startup.check("parent pipe handles");
    let mut remote = [null_mut(); 2];
    // SAFETY: only the never-resumed job member owns the duplicated handles.
    unsafe {
        for (file, target) in [input, output].into_iter().zip(&mut remote) {
            check(DuplicateHandle(
                GetCurrentProcess(),
                file.as_raw_handle(),
                parent.as_raw_handle(),
                target,
                0,
                1,
                DUPLICATE_SAME_ACCESS,
            ))?;
        }
    }
    let mode = if headless { "--headless=new" } else { "" };
    let privacy = match vendor {
        Vendor::Edge => "--inprivate",
        #[cfg(test)]
        Vendor::Chrome => "--incognito",
    };
    startup.check("profile path encoding");
    let dir = profile.to_str().ok_or(Error::Launch)?;
    let network = origin.switches();
    let args = format!(
        r#"{mode} {privacy} --remote-debugging-pipe --remote-debugging-io-pipes={},{} --user-data-dir="{dir}" --no-first-run --no-default-browser-check --disable-background-networking --disable-component-update --disable-sync --disable-extensions --disable-component-extensions-with-background-pages --disable-breakpad --disable-crash-reporter --disable-logging --disable-default-apps --disable-features=msEdgeFirstRunExperience,msEdgeStartupBoost,PasswordManagerOnboarding {network} about:blank"#,
        remote[0] as usize, remote[1] as usize
    );
    startup.check("policy before browser creation");
    trust::no_override(&vendor)?;
    if cancelled.load(Ordering::Acquire) {
        return Err(Error::Stopped);
    }
    startup.check("suspended browser creation");
    let (process, primary) = suspended(
        exe,
        &args,
        PROC_THREAD_ATTRIBUTE_PARENT_PROCESS,
        parent.as_raw_handle(),
    )?;
    startup.check("browser job membership");
    let job = supervisor.upgrade().ok_or(Error::Stopped)?;
    // SAFETY: the owned primary thread is suspended. Verify inherited job
    // membership before allowing execution, then retire the dormant parent.
    unsafe {
        let mut inside = 0;
        if IsProcessInJob(process.as_raw_handle(), job.as_raw_handle(), &mut inside) == 0
            || inside == 0
        {
            TerminateProcess(process.as_raw_handle(), 1);
            return Err(Error::Cleanup);
        }
        startup.check("suspended parent termination");
        check(TerminateProcess(parent.as_raw_handle(), 0))?;
        if cancelled.load(Ordering::Acquire) {
            return Err(Error::Stopped);
        }
        startup.check("resume browser");
        if ResumeThread(primary.as_raw_handle()) != 1 {
            return Err(Error::Launch);
        }
    }
    drop(job);
    phase(Phase::Profile);
    startup.check("browser process identity");
    let mut created = FILETIME::default();
    // SAFETY: process is still owned and all four time outputs are writable.
    let pid = unsafe {
        check(GetProcessTimes(
            process.as_raw_handle(),
            &mut created,
            &mut FILETIME::default(),
            &mut FILETIME::default(),
            &mut FILETIME::default(),
        ))?;
        let pid = GetProcessId(process.as_raw_handle());
        if pid == 0 {
            return Err(Error::Launch);
        }
        pid
    };
    let profile = profile.to_owned();
    #[cfg(test)]
    let began = Instant::now();
    #[cfg(test)]
    let delay = startup.history_delay;
    await_history(&process, startup, move || {
        #[cfg(test)]
        if began.elapsed() < delay {
            return false;
        }
        trust::owns_history(&profile, pid, created)
    })?;
    Ok((reader, writer, major))
}

fn await_history(
    process: &OwnedHandle,
    startup: &Startup,
    mut probe: impl FnMut() -> bool + Send + 'static,
) -> Result<()> {
    startup.check("profile history ownership");
    startup.waiting_for_history.store(true, Ordering::Release);
    let ready = Arc::new(event()?);
    let found = ready.clone();
    let wake = startup.stop.wake.clone();
    let cancelled = startup.stop.cancelled.clone();
    let deadline = startup.deadline;
    // Restart Manager can block inside an ownership probe. Keep process exit
    // and cancellation observable even while that call is outstanding.
    thread::spawn(move || {
        while !cancelled.load(Ordering::Acquire) && Instant::now() < deadline {
            if probe() {
                signal(&found);
                break;
            }
            // SAFETY: the worker owns a reference to the live event.
            if unsafe { WaitForSingleObject(wake.as_raw_handle(), 100) } != WAIT_TIMEOUT {
                break;
            }
        }
    });
    let handles = [
        startup.stop.wake.as_raw_handle(),
        process.as_raw_handle(),
        ready.as_raw_handle(),
    ];
    let left = deadline.saturating_duration_since(Instant::now());
    let millis = left.as_nanos().div_ceil(1_000_000) as u32;
    // SAFETY: all three handles are live. If more than one is signaled,
    // cancellation and exit take precedence over a successful probe.
    let result =
        unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, millis) };
    if result == WAIT_OBJECT_0 || startup.stop.cancelled.load(Ordering::Acquire) {
        startup.check("profile history cancelled");
        return Err(Error::Stopped);
    }
    match result {
        result if result == WAIT_OBJECT_0 + 1 => {
            startup.check("browser exited before profile history");
            Err(Error::Launch)
        }
        result if result == WAIT_OBJECT_0 + 2 => {
            if Instant::now() < deadline {
                Ok(())
            } else {
                Err(Error::Launch)
            }
        }
        WAIT_TIMEOUT => Err(Error::Launch),
        _ => {
            startup.check("profile history signal wait");
            Err(Error::Launch)
        }
    }
}

const JOB_LIMIT: Duration = Duration::from_secs(5);
const DELETE_LIMIT: Duration = Duration::from_secs(15);

fn stop_job(job: &OwnedHandle) -> Result<()> {
    let start = Instant::now();
    let end = start + JOB_LIMIT;
    let mut active = 0;
    // SAFETY: the job handle stays live until accounting and cleanup finish.
    unsafe {
        if TerminateJobObject(job.as_raw_handle(), 1) == 0 {
            eprintln!(
                "cleanup job terminate os error {} ms={}",
                GetLastError(),
                start.elapsed().as_millis()
            );
            return Err(Error::Cleanup);
        }
        while Instant::now() < end {
            let mut stats = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            if QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut stats).cast(),
                size_of_val(&stats) as u32,
                null_mut(),
            ) == 0
            {
                eprintln!(
                    "cleanup job query os error {} ms={}",
                    GetLastError(),
                    start.elapsed().as_millis()
                );
                return Err(Error::Cleanup);
            }
            active = stats.ActiveProcesses;
            if active == 0 {
                eprintln!("cleanup job empty ms={}", start.elapsed().as_millis());
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    eprintln!(
        "cleanup job still has {active} processes ms={}",
        start.elapsed().as_millis()
    );
    Err(Error::Cleanup)
}

#[derive(Clone)]
pub struct Stop {
    #[cfg(test)]
    job: std::sync::Weak<OwnedHandle>,
    request: mpsc::Sender<()>,
    wake: Arc<OwnedHandle>,
    done: Arc<OnceLock<Result<()>>>,
    #[cfg(test)]
    pub profile: PathBuf,
    #[cfg(feature = "live-note")]
    pub major: u32,
    pub cancelled: Arc<AtomicBool>,
    cleanup_failed: Arc<AtomicBool>,
}

fn event() -> Result<OwnedHandle> {
    // SAFETY: an unnamed manual-reset event with default security and no inheritance.
    let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
    if raw.is_null() {
        return Err(Error::Launch);
    }
    // SAFETY: successful creation transferred ownership.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn signal(event: &OwnedHandle) {
    // SAFETY: the owned manual-reset event is live for this call.
    unsafe { SetEvent(event.as_raw_handle()) };
}

fn cancel(flag: &AtomicBool, wake: &OwnedHandle) {
    flag.store(true, Ordering::Release);
    signal(wake);
}

impl Stop {
    pub fn stop(&self) -> Result<()> {
        cancel(&self.cancelled, &self.wake);
        let _ = self.request.send(());
        let end = Instant::now() + JOB_LIMIT + DELETE_LIMIT + Duration::from_secs(1);
        while Instant::now() < end {
            if let Some(result) = self.done.get() {
                if self.cleanup_failed.load(Ordering::Acquire) {
                    return Err(Error::Cleanup);
                }
                return result.clone();
            }
            thread::sleep(Duration::from_millis(10));
        }
        self.cleanup_failed.store(true, Ordering::Release);
        Err(Error::Cleanup)
    }
}

pub fn start(vendor: Vendor, headless: bool, origin: &Origin) -> Result<(Stop, File, File)> {
    let origin = origin.clone();
    let exe = vendor
        .installed()
        .ok_or_else(|| startup_failure("browser installation", Error::Launch))?;
    supervise(START_LIMIT, move |job, path, startup| {
        launch(job, vendor, &exe, &path, headless, &origin, &startup)
    })
}

const START_LIMIT: Duration = Duration::from_secs(25);

pub(super) fn startup_failure(_check: &'static str, error: Error) -> Error {
    #[cfg(test)]
    eprintln!("browser startup failed: {_check}");
    error
}

#[derive(Clone)]
struct Startup {
    stop: Stop,
    deadline: Instant,
    waiting_for_history: Arc<AtomicBool>,
    #[cfg(test)]
    check: Arc<std::sync::Mutex<&'static str>>,
    #[cfg(test)]
    history_delay: Duration,
}

impl Startup {
    fn check(&self, _name: &'static str) {
        #[cfg(test)]
        {
            *self.check.lock().unwrap() = _name;
        }
    }

    fn failure(&self, error: Error) -> Error {
        #[cfg(test)]
        let error = {
            let check = *self.check.lock().unwrap();
            startup_failure(check, error)
        };
        error
    }
}

fn supervise(
    timeout: Duration,
    launcher: impl FnOnce(std::sync::Weak<OwnedHandle>, PathBuf, Startup) -> Result<(File, File, u32)>
        + Send
        + 'static,
) -> Result<(Stop, File, File)> {
    phase(Phase::Recovery);
    let deadline = Instant::now() + timeout;
    let (ready, prepared) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = ready.send(profile::create(&std::env::temp_dir()));
    });
    let profile = prepared
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| startup_failure("profile preparation deadline", Error::Timeout))?
        .map_err(|_| startup_failure("profile preparation", Error::Cleanup))?;
    let dir = profile.dir;
    let lease = profile._lease;
    let job = Arc::new(job().map_err(|error| startup_failure("launch job creation", error))?);
    let wake =
        Arc::new(event().map_err(|error| startup_failure("cancellation event creation", error))?);
    let (request, rx) = mpsc::channel();
    let (tx, started) = mpsc::sync_channel(1);
    let done = Arc::new(OnceLock::new());
    let cancelled = Arc::new(AtomicBool::new(false));
    let stop = Stop {
        cleanup_failed: Arc::new(AtomicBool::new(false)),
        #[cfg(test)]
        job: Arc::downgrade(&job),
        cancelled: cancelled.clone(),
        request,
        wake: wake.clone(),
        done: done.clone(),
        #[cfg(test)]
        profile: dir.path().to_owned(),
        #[cfg(feature = "live-note")]
        major: 0,
    };
    let child_job = Arc::downgrade(&job);
    let startup = Startup {
        stop: stop.clone(),
        deadline,
        waiting_for_history: Arc::new(AtomicBool::new(false)),
        #[cfg(test)]
        check: Arc::new(std::sync::Mutex::new("launcher start")),
        #[cfg(test)]
        history_delay: Duration::ZERO,
    };
    let launch_startup = startup.clone();
    let data = dir.path().join("data");
    thread::spawn(move || {
        let _ = tx.send(launcher(child_job, data, launch_startup));
    });
    // Neither CreateProcessW nor a blocked pipe can hold this supervisor.
    thread::spawn(move || {
        let _ = rx.recv_timeout(Duration::from_secs(90));
        cancel(&cancelled, &wake);
        phase(Phase::Cleanup);
        let result = stop_job(&job);
        drop(job);
        // TempDir::close consumes the owner even on failure. Keep the
        // marked directory until both stages have explicitly succeeded.
        let path = dir.keep();
        let closed = result.and_then(|()| profile::delete(&path, lease, DELETE_LIMIT));
        let _ = done.set(closed);
    });
    match started.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(Ok((r, w, _major))) => {
            #[cfg(feature = "live-note")]
            let stop = Stop {
                major: _major,
                ..stop
            };
            Ok((stop, r, w))
        }
        failure => {
            let error = startup.failure(match failure {
                Ok(Err(e)) => e,
                // Preserve the profile ownership refusal if the supervisor
                // reaches the shared deadline before the wait reports it.
                Err(mpsc::RecvTimeoutError::Timeout)
                    if startup.waiting_for_history.load(Ordering::Acquire) =>
                {
                    Error::Launch
                }
                _ => Error::Timeout,
            });
            stop.stop()
                .map_err(|error| startup_failure("startup cleanup", error))?;
            Err(error)
        }
    }
}

#[test]
fn blocked_second_creation_cannot_hold_job_or_profile() {
    let (tx, rx) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let result = supervise(Duration::from_secs(2), move |job, path, _| {
        let job = job.upgrade().ok_or(Error::Stopped)?;
        let exe = std::env::current_exe().unwrap();
        let (parent, _thread) = suspended(
            &exe,
            "",
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            job.as_raw_handle(),
        )?;
        let weak = Arc::downgrade(&job);
        drop(job);
        tx.send((parent, weak, path)).unwrap();
        let _ = wait.recv_timeout(Duration::from_secs(15));
        Err(Error::Launch)
    });
    assert!(matches!(result, Err(Error::Timeout)));
    let (parent, job, path) = rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(job.upgrade().is_none() && !path.parent().unwrap().exists());
    // SAFETY: test owns the suspended process handle.
    assert_eq!(
        unsafe { WaitForSingleObject(parent.as_raw_handle(), 1000) },
        WAIT_OBJECT_0
    );
    release.send(()).unwrap();
}
