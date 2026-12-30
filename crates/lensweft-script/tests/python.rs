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
    fn isolated_working_directory_and_launch_time_site_check() {
        use std::{fs, path::PathBuf};
        let source = PathBuf::from(std::env::var_os("LENSWEFT_TEST_PYTHON").unwrap());
        let install = source.parent().unwrap();
        let root = std::env::temp_dir().join(format!("lw-python-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        // Only copies in this synthetic installation ever receive a ._pth.
        let exe = root.join("python.exe");
        fs::copy(&source, &exe).unwrap();
        for entry in fs::read_dir(install).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".dll")
                && (name.starts_with("python") || name.starts_with("vcruntime"))
            {
                fs::copy(entry.path(), root.join(entry.file_name())).unwrap();
            }
        }
        let pth = root.join("python._pth");
        fs::write(
            &pth,
            format!(
                "{}\r\n{}\r\n.\r\n#import site\r\n",
                install.join("Lib").display(),
                install.join("DLLs").display()
            ),
        )
        .unwrap();
        let runner = Runner::new(exe.clone());
        let step =
            script("import os, sys\nassert os.path.samefile('.', os.path.dirname(sys.executable))");
        assert_eq!(runner.run(&step, || false).unwrap().outcome, Ok(vec![]));
        fs::write(&pth, "import site\r\n").unwrap();
        let refused = runner.run(&step, || false).unwrap();
        assert_eq!(refused.outcome, Err(Problem::CannotStart));
        assert!(refused.logs[0].contains("._pth"));
        fs::remove_file(pth).unwrap();
        let cfg = root.join("PyVeNv.CfG");
        fs::write(&cfg, format!("home = {}\r\n", install.display())).unwrap();
        let refused = runner.run(&step, || false).unwrap();
        assert_eq!(refused.outcome, Err(Problem::CannotStart));
        assert_eq!(
            refused.logs,
            [
                lensweft_script::python::VIRTUAL_ENV_EN,
                lensweft_script::python::VIRTUAL_ENV_VI,
            ]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn wrong_file_id_is_refused_while_suspended() {
        let source = std::env::var_os("LENSWEFT_TEST_PYTHON").unwrap();
        let refused = Runner::new(source.into())
            .with_file_id([0; 24])
            .run(&script("print('ran')"), || false)
            .unwrap();
        assert_eq!(refused.outcome, Err(Problem::CannotStart));
        assert!(refused.logs.is_empty());
    }

    #[test]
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
                    1 => Err(Problem::Broken),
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
