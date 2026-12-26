use lensweft_script::{python::Runner, Problem, Script, DEFAULT_TIME};
fn script(code: &str) -> Script {
    Script {
        code: code.into(),
        inputs: vec![],
        results: vec![],
        time: DEFAULT_TIME,
    }
}

#[test]
fn no_path_search() {
    assert_eq!(
        Runner::new("python.exe".into())
            .run(&script("pass"), || false)
            .unwrap()
            .outcome,
        Err(Problem::CannotStart)
    );
}
#[cfg(not(windows))]
#[test]
fn production_requires_windows() {
    assert_eq!(
        Runner::new("/usr/bin/python3".into())
            .run(&script("pass"), || false)
            .unwrap()
            .outcome,
        Err(Problem::CannotStart)
    );
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    };

    fn runner() -> Runner {
        Runner::new(
            std::env::var_os("LENSWEFT_TEST_PYTHON")
                .expect("absolute trusted python.exe path")
                .into(),
        )
    }

    #[test]
    #[ignore = "requires an approved Windows session and LENSWEFT_TEST_PYTHON"]
    fn normal_exit_timeout_and_stop_end_descendants() {
        for mode in 0..3 {
            let mut s=script("import subprocess,sys\np=subprocess.Popen([sys.executable,'-I','-c','import time; time.sleep(60)'],close_fds=False)\nprint(p.pid)");
            if mode != 0 {
                s.code.push_str("\nwhile True: pass")
            }
            if mode == 1 {
                s.time = Duration::from_secs(2)
            }
            let marker =
                std::env::temp_dir().join(format!("lensweft-child-{}.pid", std::process::id()));
            if mode == 2 {
                s.inputs.push((
                    "marker".into(),
                    lensweft_script::Data::Text(marker.to_str().unwrap().into()),
                ));
                s.code = s.code.replace(
                    "print(p.pid)",
                    "print(p.pid)\nwith open(input['marker'],'x') as f: f.write(str(p.pid))",
                );
            }
            let alive = std::cell::Cell::new(false);
            let start = Instant::now();
            let report = runner()
                .run(&s, || {
                    if mode != 2 {
                        return false;
                    }
                    let Some(pid) = std::fs::read_to_string(&marker)
                        .ok()
                        .and_then(|s| s.parse().ok())
                    else {
                        return false;
                    };
                    // SAFETY: query only the fixture process, closing the query handle.
                    unsafe {
                        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
                        if h.is_null() {
                            return false;
                        }
                        alive.set(WaitForSingleObject(h, 0) == WAIT_TIMEOUT);
                        CloseHandle(h);
                    }
                    alive.get()
                })
                .unwrap();
            if mode == 2 {
                assert!(alive.get());
                std::fs::remove_file(marker).unwrap();
            }
            assert!(start.elapsed() < Duration::from_secs(6));
            assert_eq!(
                report.outcome,
                match mode {
                    0 => Ok(vec![]),
                    1 => Err(Problem::TimeLimit),
                    _ => Err(Problem::Stopped),
                }
            );
            let pid = report.logs[0].parse().unwrap();
            // SAFETY: only query the synthetic descendant and close our own handle.
            unsafe {
                let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
                if h.is_null() {
                    assert_eq!(GetLastError(), ERROR_INVALID_PARAMETER)
                } else {
                    let state = WaitForSingleObject(h, 0);
                    CloseHandle(h);
                    assert_eq!(state, WAIT_OBJECT_0)
                }
            }
        }
    }

    #[test]
    #[ignore = "requires an approved Windows session and LENSWEFT_TEST_PYTHON"]
    fn job_caps_commit() {
        assert_eq!(
            runner()
                .run(&script("x=bytearray(600*1024*1024)"), || false)
                .unwrap()
                .outcome,
            Err(Problem::MemoryLimit)
        );
    }
}
