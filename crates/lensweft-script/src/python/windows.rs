//! Create the base interpreter inside the Job. Only the three pipe ends are inherited.
use super::{
    host::{LaunchWindow, POLL, WORKER},
    RunError, Runner, StartupError, Uncertain,
};
use crate::Problem;
use std::{
    ffi::OsStr,
    fs::File,
    io,
    mem::{size_of, size_of_val},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::{
        FileIdInfo, FindClose, FindFirstFileW, GetFileInformationByHandleEx,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ID_INFO, WIN32_FIND_DATAW,
    },
    System::{
        JobObjects::*, Pipes::CreatePipe, SystemServices::IO_REPARSE_TAG_APPEXECLINK, Threading::*,
    },
};

pub(super) struct Process {
    root: OwnedHandle,
    job: Arc<OwnedHandle>,
    primary: OwnedHandle,
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn pipe() -> io::Result<(File, File)> {
    let (mut r, mut w) = (null_mut(), null_mut());
    // SAFETY: on success CreatePipe transfers both handles to us.
    unsafe {
        check(CreatePipe(&mut r, &mut w, null(), 0))?;
        Ok((File::from_raw_handle(r), File::from_raw_handle(w)))
    }
}

fn job() -> io::Result<OwnedHandle> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_JOB_MEMORY;
    limits.JobMemoryLimit = super::MAX_JOB_BYTES;
    // SAFETY: unnamed private job, live buffer of the requested type and size.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        check(SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ))?;
        Ok(handle)
    }
}

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: constructed only after successful initialization.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) }
    }
}

type Started = (Process, File, File, File);

// Rust can report completion while DLL thread-detach callbacks still run.
// Only the native thread signal permits a join. Wait failures fail closed.
pub(super) fn signaled(task: &thread::JoinHandle<()>) -> bool {
    matches!(thread_exit(task), Ok(true))
}

fn thread_exit(task: &thread::JoinHandle<()>) -> Result<bool, Uncertain> {
    // SAFETY: the borrowed join handle keeps this native handle live.
    unsafe {
        match WaitForSingleObject(task.as_raw_handle(), 0) {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(Uncertain),
        }
    }
}

pub(super) fn cancel(t: &thread::JoinHandle<()>) {
    // SAFETY: the join handle owns this thread handle until joined.
    unsafe {
        windows_sys::Win32::System::IO::CancelSynchronousIo(t.as_raw_handle());
    }
}

fn allowed(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let mut parts = path.components();
    matches!(parts.next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
        && matches!(parts.next(), Some(Component::RootDir))
        && parts.all(|part| {
            matches!(part, Component::Normal(n) if !n.as_encoded_bytes().iter().any(|&b| {
                matches!(b, 0 | b':' | b'*' | b'?' | b'"')
            }))
        })
}

fn app_execution_alias(path: &Path) -> bool {
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut info = WIN32_FIND_DATAW::default();
    // SAFETY: the validated literal path is NUL-terminated and the output
    // buffer is writable. A successful search transfers exactly one handle.
    unsafe {
        let search = FindFirstFileW(name.as_ptr(), &mut info);
        if search == INVALID_HANDLE_VALUE {
            return false;
        }
        FindClose(search);
        info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            && info.dwReserved0 == IO_REPARSE_TAG_APPEXECLINK
    }
}

/// Require a direct x64 CPython executable and return the DLL that supplies
/// Py_Main. This identifies the layout of a trusted install.
pub fn check_base(path: &Path) -> Result<String, StartupError> {
    use object::{read::pe::PeFile64, Architecture, Object};
    use std::{fs, io::Read, os::windows::fs::MetadataExt};
    use StartupError::{Shortcut, Unverified};

    if !allowed(path) {
        return Err(Unverified);
    }
    let name = path.file_name().ok_or(Unverified)?;
    if [
        "py.exe",
        "pyw.exe",
        "python3.exe",
        "pymanager.exe",
        "pymanagerw.exe",
    ]
    .iter()
    .any(|alias| name.eq_ignore_ascii_case(alias))
        || path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
    {
        return Err(Shortcut);
    }
    if !name.eq_ignore_ascii_case("python.exe") {
        return Err(Unverified);
    }
    let plain = |p: &Path| {
        fs::symlink_metadata(p)
            .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
    };
    if !path.ancestors().skip(1).all(plain) {
        return Err(Unverified);
    }
    // A venv may point to a plain executable by a symbolic link.
    super::check_venv(path)?;
    if !plain(path) {
        return Err(if app_execution_alias(path) {
            Shortcut
        } else {
            Unverified
        });
    }
    super::check_pth(path)?;
    const MAX_IMAGE: usize = 4 * 1024 * 1024;
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| Unverified)?
        .take(MAX_IMAGE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Unverified)?;
    if bytes.len() > MAX_IMAGE {
        return Err(Unverified);
    }
    let image = PeFile64::parse(bytes.as_slice()).map_err(|_| Unverified)?;
    if image.architecture() != Architecture::X86_64 {
        return Err(Unverified);
    }
    for entry in image.imports().map_err(|_| Unverified)? {
        let entry = entry.map_err(|_| Unverified)?;
        if entry.name().into_name() != Some(b"Py_Main".as_slice()) {
            continue;
        }
        let library = std::str::from_utf8(entry.library()).map_err(|_| Unverified)?;
        let name = library.to_ascii_lowercase();
        if !name.starts_with("python3")
            || !name.ends_with(".dll")
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
            || !fs::symlink_metadata(path.with_file_name(library)).is_ok_and(|m| {
                m.is_file() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            })
        {
            return Err(Unverified);
        }
        return Ok(library.to_owned());
    }
    // The base executable imports Py_Main. Forwarders do not.
    Err(Shortcut)
}

// The runtime holds a deny-write/delete handle and guards every ancestor.
// Check the suspended process's actual name and reopen that pinned path
// for its volume and file ID before handing the pipes to the writer.
fn verify_image(root: &OwnedHandle, path: &Path, expected: [u8; 24]) -> io::Result<()> {
    let mut name = vec![0u16; 32768];
    let mut len = name.len() as u32;
    // SAFETY: root is live and len is the writable capacity in UTF-16 units.
    unsafe {
        check(QueryFullProcessImageNameW(
            root.as_raw_handle(),
            0,
            name.as_mut_ptr(),
            &mut len,
        ))?;
    }
    if !path
        .as_os_str()
        .encode_wide()
        .eq(name.into_iter().take(len as usize))
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let file = File::open(path)?;
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the open file and FileIdInfo output buffer live through the call.
    unsafe {
        check(GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
        ))?;
    }
    if expected[..8] != info.VolumeSerialNumber.to_le_bytes()
        || expected[8..] != info.FileId.Identifier
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

enum StartFailure {
    Installation(StartupError),
    Refused,
    Unverified,
}

impl From<io::Error> for StartFailure {
    fn from(_: io::Error) -> Self {
        Self::Refused
    }
}

// Cleanup is owned by the supervisor even while CreateProcessW is blocked.
fn terminate(job: &OwnedHandle) {
    // SAFETY: supervisor retains the Job independently of the launcher.
    unsafe {
        TerminateJobObject(job.as_raw_handle(), 1);
    }
}

fn empty(job: &OwnedHandle) -> Result<bool, Uncertain> {
    let mut stats = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: the buffer matches the requested accounting class.
    unsafe {
        check(QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectBasicAccountingInformation,
            (&raw mut stats).cast(),
            size_of_val(&stats) as u32,
            null_mut(),
        ))
        .map_err(|_| Uncertain)?;
    }
    Ok(stats.ActiveProcesses == 0)
}

fn stop_launcher(
    job: &OwnedHandle,
    task: &thread::JoinHandle<()>,
    end: Instant,
) -> Result<(), Uncertain> {
    super::host::supervise(end, || {
        terminate(job);
        if !signaled(task) {
            cancel(task);
            return Ok(false);
        }
        empty(job)
    })
}

fn prepare() -> io::Result<(Arc<OwnedHandle>, [File; 3], [File; 3])> {
    let (stdin, input) = pipe()?;
    let (output, stdout) = pipe()?;
    let (logs, stderr) = pipe()?;
    Ok((
        Arc::new(job()?),
        [stdin, stdout, stderr],
        [input, output, logs],
    ))
}

impl Process {
    pub(super) fn launch(
        runner: &Runner,
        deadline: Instant,
        stop: &impl Fn() -> bool,
    ) -> Result<Result<Started, Problem>, RunError> {
        // Even a drive-letter path can block in a filesystem filter. Bound
        // outstanding starts and never give the launcher authority to resume.
        let path = &runner.program;
        let pinned = runner.pinned;
        static STARTING: AtomicBool = AtomicBool::new(false);
        if !allowed(path) {
            return Ok(Err(Problem::CannotStart));
        }
        let _slot = match super::host::acquire(&STARTING, deadline, stop) {
            Ok(slot) => slot,
            Err(e) => return Ok(Err(e)),
        };
        // A previous launcher can have entered quarantine while we waited.
        super::host::reap()?;
        let Ok((job, pipes, [input, output, logs])) = prepare() else {
            return Ok(Err(Problem::CannotStart));
        };
        let worker_job = job.clone();
        let window = Arc::new(LaunchWindow {
            deadline,
            revoked: AtomicBool::new(false),
        });
        let worker_window = window.clone();
        let path = path.to_owned();
        let (tx, rx) = mpsc::channel();
        if stop() {
            return Ok(Err(Problem::Stopped));
        }
        if !window.open() {
            return Ok(Err(Problem::TimeLimit));
        }
        let Ok(task) = thread::Builder::new().spawn(move || {
            let result = Self::start(&path, pinned, worker_job, pipes, &worker_window);
            let _ = tx.send(result);
        }) else {
            return Ok(Err(Problem::CannotStart));
        };
        let reason = loop {
            if stop() {
                break Ok(Problem::Stopped);
            }
            if Instant::now() >= deadline {
                break Ok(Problem::TimeLimit);
            }
            match thread_exit(&task) {
                Err(e) => break Err(e),
                Ok(false) => thread::sleep(POLL),
                Ok(true) => {
                    // Even successful startup must wait for native thread exit.
                    task.join().map_err(|_| Uncertain)?;
                    return match rx.try_recv() {
                        Ok(Ok(process)) => Ok(Ok((process, input, output, logs))),
                        Ok(Err(
                            reason @ (StartFailure::Installation(_) | StartFailure::Refused),
                        )) => {
                            super::host::supervise(
                                Instant::now() + Duration::from_secs(2),
                                || {
                                    terminate(&job);
                                    empty(&job)
                                },
                            )?;
                            let error = if let StartFailure::Installation(error) = reason {
                                error
                            } else {
                                StartupError::Unverified
                            };
                            Err(RunError::Refused(error))
                        }
                        _ => {
                            terminate(&job);
                            Err(RunError::Uncertain)
                        }
                    };
                }
            }
        };
        window.revoked.store(true, Ordering::Release);
        drop((input, output, logs));
        let end = Instant::now() + Duration::from_secs(2);
        let cleanup = stop_launcher(&job, &task, end);
        if !signaled(&task) {
            super::host::retain(task)?;
            return Err(RunError::Uncertain);
        }
        task.join().map_err(|_| Uncertain)?;
        cleanup?;
        // A late membership failure can leave a process outside the Job.
        if matches!(rx.try_recv(), Ok(Err(StartFailure::Unverified))) {
            return Err(RunError::Uncertain);
        }
        Ok(Err(reason?))
    }

    pub(super) fn resume(&self) -> bool {
        // SAFETY: only the supervisor has this live primary thread handle.
        unsafe { ResumeThread(self.primary.as_raw_handle()) == 1 }
    }

    fn start(
        path: &Path,
        pinned: Option<[u8; 24]>,
        job: Arc<OwnedHandle>,
        ends: [File; 3],
        window: &LaunchWindow,
    ) -> Result<Self, StartFailure> {
        let mut exe: Vec<_> = path.as_os_str().encode_wide().collect();
        check_base(path).map_err(StartFailure::Installation)?;
        let mut cmd = vec![34];
        cmd.extend_from_slice(&exe);
        exe.push(0);
        // Only static adapter source goes on the command line. It contains
        // no backslashes, so each internal quote needs one escape.
        debug_assert!(!WORKER.contains('\\'));
        cmd.extend(
            format!("\" -I -S -X utf8 -u -c \"{}\"", WORKER.replace('"', "\\\"")).encode_utf16(),
        );
        cmd.push(0);
        let root = std::env::var_os("SystemRoot").ok_or(StartFailure::Refused)?;
        let env: Vec<_> = OsStr::new("SystemRoot=")
            .encode_wide()
            .chain(root.encode_wide())
            .chain([0, 0])
            .collect();
        let pipes = ends.each_ref().map(AsRawHandle::as_raw_handle);
        // A private, never-resumed parent is the only process with
        // inheritable pipe handles. Even broad inheritance by an unrelated
        // concurrent spawn in the host cannot copy them.
        let mut parent_cmd = cmd.clone();
        let (parent, _thread) = suspended(
            &exe,
            &mut parent_cmd,
            window,
            &env,
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            job.as_raw_handle(),
            None,
        )?;
        // A delayed first creation may return after the supervisor's last
        // termination request. Never advance that parent to a second launch.
        if !window.open() {
            terminate(&job);
            return Err(StartFailure::Refused);
        }
        let mut remote = [null_mut(); 3];
        // SAFETY: source and destination processes remain live. Remote
        // handles belong only to parent, which is killed on every exit.
        unsafe {
            for (source, target) in pipes.into_iter().zip(&mut remote) {
                check(DuplicateHandle(
                    GetCurrentProcess(),
                    source,
                    parent.as_raw_handle(),
                    target,
                    0,
                    1,
                    DUPLICATE_SAME_ACCESS,
                ))?;
            }
        }
        // No local pipe handles remain in the launcher during the second
        // creation. Killing the private parent closes its remote copies.
        drop(ends);
        let (root, primary) = suspended(
            &exe,
            &mut cmd,
            window,
            &env,
            PROC_THREAD_ATTRIBUTE_PARENT_PROCESS,
            parent.as_raw_handle(),
            Some(remote),
        )?;
        // SAFETY: verify inherited membership before any thread can run.
        unsafe {
            let mut inside = 0;
            if IsProcessInJob(root.as_raw_handle(), job.as_raw_handle(), &mut inside) == 0
                || inside == 0
            {
                // The Job cannot establish termination of a nonmember.
                // A failed termination request can also mean it already exited.
                TerminateProcess(root.as_raw_handle(), 1);
                return Err(
                    if WaitForSingleObject(root.as_raw_handle(), 1500) == WAIT_OBJECT_0 {
                        StartFailure::Refused
                    } else {
                        StartFailure::Unverified
                    },
                );
            }
            check(TerminateProcess(parent.as_raw_handle(), 0))?;
        }
        if let Some(expected) = pinned {
            verify_image(&root, path, expected)?;
        }
        // Process creation may have taken time. Before allowing any input
        // or resume, recheck configuration on this bounded thread.
        super::check_site(path).map_err(StartFailure::Installation)?;
        Ok(Self { root, primary, job })
    }

    pub(super) fn status(&mut self) -> io::Result<Option<bool>> {
        let root = self.root.as_raw_handle();
        // SAFETY: root remains open throughout both calls.
        unsafe {
            match WaitForSingleObject(root, 0) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    check(GetExitCodeProcess(root, &mut code))?;
                    Ok(Some(code == 0))
                }
                _ => Err(io::Error::last_os_error()),
            }
        }
    }

    pub(super) fn finish(&mut self, end: Instant) -> Result<(), Uncertain> {
        super::host::supervise(end, || {
            terminate(&self.job);
            Ok(empty(&self.job)? && matches!(self.status(), Ok(Some(_))))
        })
    }
}

fn suspended(
    exe: &[u16],
    cmd: &mut [u16],
    window: &LaunchWindow,
    env: &[u16],
    key: u32,
    value: HANDLE,
    pipes: Option<[HANDLE; 3]>,
) -> io::Result<(OwnedHandle, OwnedHandle)> {
    // SAFETY: all buffers and the attribute value live through CreateProcessW.
    // The list uses pointer alignment and the size requested by Windows.
    unsafe {
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 1, 0, &mut size))?;
        let _attributes = Attributes(storage);
        check(UpdateProcThreadAttribute(
            list,
            0,
            key as usize,
            (&raw const value).cast(),
            size_of_val(&value),
            null_mut(),
            null(),
        ))?;
        let mut startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                ..Default::default()
            },
            lpAttributeList: list,
        };
        if let Some([input, output, logs]) = pipes {
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = input;
            startup.StartupInfo.hStdOutput = output;
            startup.StartupInfo.hStdError = logs;
        }
        let mut info = PROCESS_INFORMATION::default();
        // Keep the app's working directory out of loader and file lookups.
        let split = exe
            .iter()
            .rposition(|c| matches!(*c, 47 | 92))
            .ok_or(io::ErrorKind::InvalidInput)?;
        let mut directory = exe[..=split].to_vec();
        directory.push(0);
        if !window.open() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        check(CreateProcessW(
            exe.as_ptr(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            pipes.is_some().into(),
            CREATE_SUSPENDED
                | EXTENDED_STARTUPINFO_PRESENT
                | CREATE_NO_WINDOW
                | CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr().cast(),
            directory.as_ptr(),
            &startup.StartupInfo,
            &mut info,
        ))?;
        Ok((
            OwnedHandle::from_raw_handle(info.hProcess),
            OwnedHandle::from_raw_handle(info.hThread),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supervisor_terminates_parent_even_if_launcher_cannot_return() {
        let job = Arc::new(job().unwrap());
        let exe: Vec<_> = std::env::current_exe()
            .unwrap()
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        let (parent, _primary) = suspended(
            &exe,
            &mut exe.clone(),
            &LaunchWindow {
                deadline: Instant::now() + Duration::from_secs(5),
                revoked: AtomicBool::new(false),
            },
            &[0, 0],
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            job.as_raw_handle(),
            None,
        )
        .unwrap();
        let held = job.clone();
        let (release, wait) = mpsc::channel::<()>();
        let task = thread::spawn(move || {
            let _ = wait.recv_timeout(Duration::from_secs(5));
            drop(held);
        });
        assert!(matches!(
            stop_launcher(&job, &task, Instant::now()),
            Err(Uncertain)
        ));
        // SAFETY: parent is the suspended fixture and remains open here.
        assert_eq!(
            unsafe { WaitForSingleObject(parent.as_raw_handle(), 1500) },
            WAIT_OBJECT_0
        );
        assert!(!signaled(&task));
        release.send(()).unwrap();
        assert!(
            super::super::host::supervise(Instant::now() + Duration::from_secs(2), || Ok(
                signaled(&task)
            ))
            .is_ok()
        );
        task.join().unwrap();
        assert!(matches!(empty(&job), Ok(true)));
    }

    #[test]
    fn native_exit_waits_for_thread_local_destruction() {
        static ENTERED: AtomicBool = AtomicBool::new(false);
        static RELEASE: AtomicBool = AtomicBool::new(false);
        struct Delay;
        impl Drop for Delay {
            fn drop(&mut self) {
                let end = Instant::now() + Duration::from_secs(2);
                ENTERED.store(true, Ordering::Release);
                while !RELEASE.load(Ordering::Acquire) && Instant::now() < end {
                    thread::sleep(POLL);
                }
            }
        }
        thread_local! {static DELAY:Delay=const{Delay};}
        let task = thread::spawn(|| DELAY.with(|_| ()));
        let end = Instant::now() + Duration::from_secs(3);
        while !ENTERED.load(Ordering::Acquire) && Instant::now() < end {
            thread::sleep(POLL);
        }
        let blocked = matches!(thread_exit(&task), Ok(false));
        RELEASE.store(true, Ordering::Release);
        assert!(ENTERED.load(Ordering::Acquire) && blocked);
        assert!(super::super::host::supervise(end, || thread_exit(&task)).is_ok());
        task.join().unwrap();
    }

    #[test]
    fn rejects_network_device_relative_and_stream_paths() {
        for p in [
            r"\\server\share\python.exe",
            r"\\?\C:\python.exe",
            r"C:python.exe",
            r"C:\dir:stream\python.exe",
            r"C:\..\python.exe",
            "python.exe",
            r"C:\Python\py*.exe",
        ] {
            assert!(!allowed(Path::new(p)));
        }
        assert!(allowed(Path::new(r"C:\Python\python.exe")));
    }

    #[test]
    fn host_pipes_cannot_leak_to_broad_inheritance_and_blocked_read_is_cancellable() {
        use std::io::Read;
        let (mut reader, writer) = pipe().unwrap();
        for file in [&reader, &writer] {
            let mut flags = 0;
            // SAFETY: both owned endpoints remain open throughout the query.
            unsafe { check(GetHandleInformation(file.as_raw_handle(), &mut flags)).unwrap() }
            assert_eq!(flags & HANDLE_FLAG_INHERIT, 0);
        }
        let t = thread::spawn(move || assert!(reader.read_exact(&mut [0]).is_err()));
        let end = Instant::now() + Duration::from_secs(2);
        while !signaled(&t) && Instant::now() < end {
            cancel(&t);
            thread::sleep(POLL);
        }
        assert!(signaled(&t));
        t.join().unwrap();
        drop(writer);
    }
}
