//! A private suspended parent owns the only inheritable handles. Like the
//! Python launcher, it enters the job atomically, before any code executes.
use super::{Error, Result};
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

pub enum Vendor {
    Edge,
    Chrome,
}

impl Vendor {
    pub fn installed(&self) -> Option<PathBuf> {
        let suffix = match self {
            Self::Edge => r"Microsoft\Edge\Application\msedge.exe",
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
    job: &OwnedHandle,
    exe: &Path,
    profile: &Path,
    headless: bool,
    cancelled: &AtomicBool,
) -> Result<(File, File)> {
    let (input, writer) = pipe()?;
    let (reader, output) = pipe()?;
    let (parent, _thread) =
        suspended(exe, "", PROC_THREAD_ATTRIBUTE_JOB_LIST, job.as_raw_handle())?;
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
    let dir = profile.to_str().ok_or(Error::Launch)?;
    let args = format!(
        r#"{mode} --remote-debugging-pipe --remote-debugging-io-pipes={},{} --user-data-dir="{dir}" --no-first-run --no-default-browser-check --disable-background-networking --disable-component-update --disable-sync --disable-extensions --disable-breakpad --disable-crash-reporter --disable-logging --disable-default-apps --disable-features=msEdgeFirstRunExperience,msEdgeStartupBoost,PasswordManagerOnboarding --proxy-server=http://blocked.invalid:80 --host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE 127.0.0.1" --disable-quic about:blank"#,
        remote[0] as usize, remote[1] as usize
    );
    let (process, primary) = suspended(
        exe,
        &args,
        PROC_THREAD_ATTRIBUTE_PARENT_PROCESS,
        parent.as_raw_handle(),
    )?;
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
        check(TerminateProcess(parent.as_raw_handle(), 0))?;
        if cancelled.load(Ordering::Acquire) {
            return Err(Error::Stopped);
        }
        if ResumeThread(primary.as_raw_handle()) != 1 {
            return Err(Error::Launch);
        }
    }
    Ok((reader, writer))
}

fn cleanup(job: &OwnedHandle, path: &Path) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(5);
    // SAFETY: the job handle stays live until accounting and cleanup finish.
    unsafe {
        if TerminateJobObject(job.as_raw_handle(), 1) == 0 {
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
                return Err(Error::Cleanup);
            }
            if stats.ActiveProcesses == 0
                && (std::fs::remove_dir_all(path).is_ok() || matches!(path.try_exists(), Ok(false)))
            {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    Err(Error::Cleanup)
}

#[derive(Clone)]
pub struct Stop {
    request: mpsc::Sender<()>,
    done: Arc<OnceLock<Result<()>>>,
    pub profile: PathBuf,
    pub cancelled: Arc<AtomicBool>,
}
impl Stop {
    pub fn stop(&self) -> Result<()> {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.request.send(());
        let end = Instant::now() + Duration::from_secs(6);
        while Instant::now() < end {
            if let Some(result) = self.done.get() {
                return *result;
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err(Error::Cleanup)
    }
}

pub fn start(vendor: Vendor, headless: bool) -> Result<(Stop, File, File)> {
    let exe = vendor.installed().ok_or(Error::Launch)?;
    let dir = tempfile::tempdir().map_err(|_| Error::Launch)?;
    let (request, rx) = mpsc::channel();
    let (tx, started) = mpsc::sync_channel(1);
    let done = Arc::new(OnceLock::new());
    let cancelled = Arc::new(AtomicBool::new(false));
    let stop = Stop {
        cancelled: cancelled.clone(),
        request,
        done: done.clone(),
        profile: dir.path().to_owned(),
    };
    // Independent of both blocking pipe threads. Loss of the caller and
    // the hard session ceiling are stop requests too.
    thread::spawn(move || {
        let result = job().and_then(|job| {
            let pipes = launch(&job, &exe, dir.path(), headless, &cancelled);
            let ok = pipes.is_ok();
            if tx.send(pipes).is_ok() && ok {
                let _ = rx.recv_timeout(Duration::from_secs(90));
            }
            cancelled.store(true, Ordering::Release);
            cleanup(&job, dir.path())
        });
        drop(dir);
        let _ = done.set(result);
    });
    match started.recv_timeout(Duration::from_secs(15)) {
        Ok(Ok((r, w))) => Ok((stop, r, w)),
        failure => {
            stop.stop()?;
            Err(failure.err().map_or(Error::Launch, |_| Error::Timeout))
        }
    }
}
