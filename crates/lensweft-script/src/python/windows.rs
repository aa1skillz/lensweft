//! Create the interpreter inside the Job. Even Python startup hooks and venv
//! launchers run under the same limits. Only the three pipe ends are inherited.
use super::{
    host::{POLL, WORKER},
    Uncertain,
};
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
    thread,
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, Pipes::CreatePipe, Threading::*},
};

pub(super) struct Process {
    root: OwnedHandle,
    job: OwnedHandle,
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

impl Process {
    pub(super) fn start(path: &Path) -> io::Result<(Self, File, File, File)> {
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
        let jobs = [job.as_raw_handle()];
        // SAFETY: all handles and attribute values outlive CreateProcessW.
        // The attribute list has pointer alignment and the size Windows requests.
        unsafe {
            for h in pipes {
                check(SetHandleInformation(
                    h,
                    HANDLE_FLAG_INHERIT,
                    HANDLE_FLAG_INHERIT,
                ))?
            }
            let mut size = 0;
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size);
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
            let list = storage.as_mut_ptr().cast();
            check(InitializeProcThreadAttributeList(list, 2, 0, &mut size))?;
            let _attributes = Attributes(storage);
            for (key, values) in [
                (PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs[..]),
                (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &pipes[..]),
            ] {
                check(UpdateProcThreadAttribute(
                    list,
                    0,
                    key as usize,
                    values.as_ptr().cast(),
                    size_of_val(values),
                    null_mut(),
                    null(),
                ))?;
            }
            let startup = STARTUPINFOEXW {
                StartupInfo: STARTUPINFOW {
                    cb: size_of::<STARTUPINFOEXW>() as u32,
                    dwFlags: STARTF_USESTDHANDLES,
                    hStdInput: pipes[0],
                    hStdOutput: pipes[1],
                    hStdError: pipes[2],
                    ..Default::default()
                },
                lpAttributeList: list,
            };
            let mut info = PROCESS_INFORMATION::default();
            check(CreateProcessW(
                exe.as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                null(),
                &startup.StartupInfo,
                &mut info,
            ))?;
            drop(OwnedHandle::from_raw_handle(info.hThread));
            let root = OwnedHandle::from_raw_handle(info.hProcess);
            Ok((Self { root, job }, input, output, logs))
        }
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
