//! Test evidence for live Job members. Never log command lines or paths.
use super::*;
use windows_sys::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation},
    Win32::UI::Shell::CommandLineToArgvW,
};

fn command(process: &OwnedHandle) -> Result<Vec<String>> {
    let mut data = vec![0usize; 131072 / size_of::<usize>()];
    let mut written = 0;
    // SAFETY: a pointer-aligned buffer holds the returned UNICODE_STRING and text.
    // Validate the byte range before using the text, even on a successful query.
    unsafe {
        if NtQueryInformationProcess(
            process.as_raw_handle(),
            ProcessCommandLineInformation,
            data.as_mut_ptr().cast(),
            size_of_val(data.as_slice()) as u32,
            &mut written,
        ) != 0
            || (written as usize) < size_of::<UNICODE_STRING>()
            || written as usize > size_of_val(data.as_slice())
        {
            return Err(Error::Launch);
        }
        let header = &*data.as_ptr().cast::<UNICODE_STRING>();
        let bytes = header.Length as usize;
        let offset = (header.Buffer as usize)
            .checked_sub(data.as_ptr() as usize)
            .ok_or(Error::Launch)?;
        if offset < size_of::<UNICODE_STRING>()
            || !offset.is_multiple_of(2)
            || bytes == 0
            || !bytes.is_multiple_of(2)
            || offset
                .checked_add(bytes)
                .is_none_or(|end| end > written as usize)
        {
            return Err(Error::Launch);
        }
        let mut text =
            std::slice::from_raw_parts(data.as_ptr().cast::<u16>().add(offset / 2), bytes / 2)
                .to_vec();
        if text.contains(&0) {
            return Err(Error::Launch);
        }
        text.push(0);
        let mut count = 0;
        let argv = CommandLineToArgvW(text.as_ptr(), &mut count);
        if argv.is_null() {
            return Err(Error::Launch);
        }
        // CommandLineToArgvW returns count terminated strings in one allocation.
        let result = std::slice::from_raw_parts(argv, count as usize)
            .iter()
            .map(|&arg| {
                let mut len = 0;
                while *arg.add(len) != 0 {
                    len += 1;
                }
                String::from_utf16(std::slice::from_raw_parts(arg, len)).map_err(|_| Error::Launch)
            })
            .collect();
        LocalFree(argv.cast());
        result
    }
}

fn profile_args(args: &[String], data: &Path) -> Result<bool> {
    let mut found = false;
    for arg in args.iter().skip(1) {
        let Some(flag) = arg
            .strip_prefix("--")
            .or_else(|| arg.strip_prefix(['-', '/']))
        else {
            continue;
        };
        let (key, value) = flag.split_once('=').unwrap_or((flag, ""));
        if key.eq_ignore_ascii_case("user-data-dir") {
            if found || Path::new(value) != data {
                return Err(Error::Launch);
            }
            found = true;
        }
        if key.eq_ignore_ascii_case("profile-directory") && value != "Default" {
            return Err(Error::Launch);
        }
    }
    // The browser itself must identify its data directory. Subprocesses may
    // inherit it without repeating the flag.
    let browser = !args.iter().any(|a| a.starts_with("--type="));
    if browser && !found {
        return Err(Error::Launch);
    }
    Ok(browser)
}

impl Stop {
    fn members(&self) -> Result<Vec<OwnedHandle>> {
        let job = self.job.upgrade().ok_or(Error::Stopped)?;
        // Two DWORD counts followed by a bounded array of ULONG_PTRs.
        #[repr(C)]
        struct Members {
            assigned: u32,
            listed: u32,
            ids: [usize; 128],
        }
        let mut members = Members {
            assigned: 0,
            listed: 0,
            ids: [0; 128],
        };
        // SAFETY: the job is live, the buffer is aligned and every opened
        // process is checked for membership to reject PID reuse.
        unsafe {
            check(QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicProcessIdList,
                (&raw mut members).cast(),
                size_of_val(&members) as u32,
                null_mut(),
            ))?;
            if members.assigned != members.listed
                || members.listed < 2
                || members.listed as usize > members.ids.len()
            {
                return Err(Error::Launch);
            }
            members.ids[..members.listed as usize]
                .iter()
                .map(|&id| {
                    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id as u32);
                    if handle.is_null() && GetLastError() == ERROR_INVALID_PARAMETER {
                        return Err(Error::Missing);
                    }
                    if handle.is_null() {
                        return Err(Error::Launch);
                    }
                    let process = OwnedHandle::from_raw_handle(handle);
                    let mut inside = 0;
                    check(IsProcessInJob(handle, job.as_raw_handle(), &mut inside))?;
                    check(inside)?;
                    Ok(process)
                })
                .collect()
        }
    }

    pub fn audit(&self) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(6);
        loop {
            match self.snapshot() {
                Err(Error::Missing) if Instant::now() < end => {
                    thread::sleep(Duration::from_millis(25))
                }
                result => return result,
            }
        }
    }
    fn snapshot(&self) -> Result<()> {
        let mut browsers = 0;
        for process in self.members()? {
            let args = command(&process).map_err(|e| {
                let mut code = 0;
                // SAFETY: query the owned handle for exit during the snapshot.
                if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } != 0
                    && code != STILL_ACTIVE as u32
                {
                    Error::Missing
                } else {
                    e
                }
            })?;
            browsers += usize::from(profile_args(&args, &self.profile.join("data"))?);
        }
        if browsers != 1 {
            return Err(Error::Launch);
        }
        Ok(())
    }

    pub fn kill_for_test(&self) -> Result<()> {
        let job = self.job.upgrade().ok_or(Error::Stopped)?;
        // SAFETY: this handle identifies only the test's private Job.
        unsafe { check(TerminateJobObject(job.as_raw_handle(), 1)) }
    }
}

#[test]
fn second_profile_even_in_a_child_is_refused() {
    let data = Path::new("fixture");
    let mut args = vec!["test.exe".into(), "--user-data-dir=fixture".into()];
    assert_eq!(profile_args(&args, data), Ok(true));
    args.push("--type=renderer".into());
    assert_eq!(profile_args(&args, data), Ok(false));
    for extra in [
        "--user-data-dir=other",
        "--profile-directory=Profile 2",
        "/USER-DATA-DIR=other",
    ] {
        args.push(extra.into());
        assert_eq!(profile_args(&args, data), Err(Error::Launch));
        args.pop();
    }
}
