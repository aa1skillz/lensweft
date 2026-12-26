//! Create the interpreter inside the Job. Even Python startup hooks and venv
//! launchers run under the same limits. Only the three pipe ends are inherited.
use super::{
    host::{POLL, WORKER},
    Uncertain,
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
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, Pipes::CreatePipe, Threading::*},
};

pub(super) struct Process {
    root: OwnedHandle,
    job: OwnedHandle,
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
    limits.JobMemoryLimit = 512 * 1024 * 1024;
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
        && parts.all(
            |part| matches!(part,Component::Normal(n) if !n.as_encoded_bytes().contains(&b':')),
        )
        && path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("python.exe"))
}

impl Process {
    pub(super) fn launch(
        path: &Path,
        deadline: Instant,
        stop: &impl Fn() -> bool,
    ) -> Result<Result<Started, Problem>, Uncertain> {
        // Even a drive-letter path can block in a filesystem filter. Bound
        // outstanding starts and never give the launcher authority to resume.
        static STARTING: AtomicBool = AtomicBool::new(false);
        if !allowed(path) {
            return Ok(Err(Problem::CannotStart));
        }
        while STARTING.swap(true, Ordering::AcqRel) {
            if stop() {
                return Ok(Err(Problem::Stopped));
            }
            if Instant::now() >= deadline {
                return Ok(Err(Problem::TimeLimit));
            }
            thread::sleep(POLL);
        }
        let path = path.to_owned();
        let (tx, rx) = mpsc::channel();
        let Ok(task) = thread::Builder::new().spawn(move || {
            let result = Self::start(&path);
            STARTING.store(false, Ordering::Release);
            let _ = tx.send(result);
        }) else {
            STARTING.store(false, Ordering::Release);
            return Ok(Err(Problem::CannotStart));
        };
        loop {
            if stop() || Instant::now() >= deadline {
                let reason = if Instant::now() >= deadline {
                    Problem::TimeLimit
                } else {
                    Problem::Stopped
                };
                let end = Instant::now() + Duration::from_secs(2);
                while !task.is_finished() {
                    cancel(&task);
                    if Instant::now() >= end {
                        return Err(Uncertain);
                    }
                    thread::sleep(POLL);
                }
                task.join().map_err(|_| Uncertain)?;
                if let Ok(Ok((mut process, ..))) = rx.try_recv() {
                    process.finish(end)?
                }
                return Ok(Err(reason));
            }
            match rx.recv_timeout(POLL) {
                Ok(result) => return Ok(result.map_err(|_| Problem::CannotStart)),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(_) => return Err(Uncertain),
            }
        }
    }

    pub(super) fn resume(&self) -> bool {
        // SAFETY: only the supervisor has this live primary thread handle.
        unsafe { ResumeThread(self.primary.as_raw_handle()) == 1 }
    }

    fn start(path: &Path) -> io::Result<Started> {
        let mut exe: Vec<_> = path.as_os_str().encode_wide().collect();
        if exe.contains(&0)
            || exe.contains(&34)
            || !path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("python.exe"))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut cmd = vec![34];
        cmd.extend_from_slice(&exe);
        exe.push(0);
        // Only static adapter source goes on the command line. It contains
        // no backslashes, so each internal quote needs one escape.
        debug_assert!(!WORKER.contains('\\'));
        cmd.extend(
            format!("\" -I -X utf8 -u -c \"{}\"", WORKER.replace('"', "\\\"")).encode_utf16(),
        );
        cmd.push(0);
        let root = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
        let env: Vec<_> = OsStr::new("SystemRoot=")
            .encode_wide()
            .chain(root.encode_wide())
            .chain([0, 0])
            .collect();
        let job = job()?;
        let (stdin, input) = pipe()?;
        let (output, stdout) = pipe()?;
        let (logs, stderr) = pipe()?;
        let pipes = [
            stdin.as_raw_handle(),
            stdout.as_raw_handle(),
            stderr.as_raw_handle(),
        ];
        // A private, never-resumed parent is the only process with
        // inheritable pipe handles. Even broad inheritance by an unrelated
        // concurrent spawn in the host cannot copy them.
        let mut parent_cmd = cmd.clone();
        let (parent, _thread) = suspended(
            &exe,
            &mut parent_cmd,
            &env,
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            job.as_raw_handle(),
            None,
        )?;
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
        let (root, primary) = suspended(
            &exe,
            &mut cmd,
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
                TerminateProcess(root.as_raw_handle(), 1);
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            check(TerminateProcess(parent.as_raw_handle(), 0))?;
        }
        Ok((Self { root, primary, job }, input, output, logs))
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
        let job = self.job.as_raw_handle();
        // SAFETY: job remains live through termination and accounting. A
        // termination request alone is never proof of an empty Job.
        unsafe {
            TerminateJobObject(job, 1);
            while Instant::now() < end {
                let mut stats = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
                if QueryInformationJobObject(
                    job,
                    JobObjectBasicAccountingInformation,
                    (&raw mut stats).cast(),
                    size_of_val(&stats) as u32,
                    null_mut(),
                ) == 0
                {
                    return Err(Uncertain);
                }
                if stats.ActiveProcesses == 0 && matches!(self.status(), Ok(Some(_))) {
                    return Ok(());
                }
                thread::sleep(POLL);
            }
        }
        Err(Uncertain)
    }
}

fn suspended(
    exe: &[u16],
    cmd: &mut [u16],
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
            null(),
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
    fn rejects_network_device_relative_and_stream_paths() {
        for p in [
            r"\\server\share\python.exe",
            r"\\?\C:\python.exe",
            r"C:python.exe",
            r"C:\dir:stream\python.exe",
            r"C:\..\python.exe",
            "python.exe",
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
        while !t.is_finished() && Instant::now() < end {
            cancel(&t);
            thread::sleep(POLL);
        }
        assert!(t.is_finished());
        t.join().unwrap();
        drop(writer);
    }
}
