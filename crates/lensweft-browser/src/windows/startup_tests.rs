use super::*;

#[test]
fn slow_history_starts_within_supervisor_deadline() {
    if watchdog::parent("windows::startup_tests::slow_history_starts_within_supervisor_deadline") {
        return;
    }
    let vendor = Vendor::Edge;
    let Some(exe) = vendor.installed() else {
        eprintln!("slow history test requires Edge");
        return;
    };
    let site = crate::fixture::Site::new();
    let origin = site.origin().clone();
    let (stop, _, _) = supervise(START_LIMIT, move |job, path, mut startup| {
        startup.history_delay = Duration::from_secs(12);
        launch(job, vendor, &exe, &path, true, &origin, &startup)
    })
    .unwrap();
    stop.stop().unwrap();
    assert!(!stop.profile.exists());
    eprintln!("slow history test reached verified Edge startup");
}

fn waiting_for_history(
    mut probe: impl FnMut(&OwnedHandle, &Stop) + Send + 'static,
) -> (Error, Duration) {
    let (tx, rx) = mpsc::sync_channel(1);
    let begin = Instant::now();
    let result = supervise(START_LIMIT, move |job, path, startup| {
        let job = job.upgrade().ok_or(Error::Stopped)?;
        let (process, _thread) = suspended(
            &std::env::current_exe().unwrap(),
            "",
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            job.as_raw_handle(),
        )?;
        drop(job);
        tx.send((path, startup.stop.job.clone())).unwrap();
        phase(Phase::Profile);
        let child = process.try_clone().unwrap();
        let stop = startup.stop.clone();
        await_history(&process, &startup, move || {
            probe(&child, &stop);
            false
        })?;
        unreachable!("history probe never succeeds")
    });
    let elapsed = begin.elapsed();
    let (path, job) = rx.try_recv().unwrap();
    assert!(job.upgrade().is_none() && !path.parent().unwrap().exists());
    (result.err().expect("startup must fail"), elapsed)
}

#[test]
fn missing_history_uses_supervisor_deadline() {
    if watchdog::parent("windows::startup_tests::missing_history_uses_supervisor_deadline") {
        return;
    }
    let (error, elapsed) = waiting_for_history(|_, _| {});
    assert_eq!(error, Error::Launch);
    assert!(
        (START_LIMIT..START_LIMIT + JOB_LIMIT + DELETE_LIMIT).contains(&elapsed),
        "missing history ended at {elapsed:?}"
    );
}

#[test]
fn stop_interrupts_history_wait() {
    if watchdog::parent("windows::startup_tests::stop_interrupts_history_wait") {
        return;
    }
    let (tx, rx) = mpsc::sync_channel::<Stop>(1);
    let stopper = thread::spawn(move || {
        let stop = rx.recv_timeout(START_LIMIT).unwrap();
        stop.stop().unwrap();
    });
    let (release, pending) = mpsc::channel::<()>();
    let mut send = Some(tx);
    let (error, elapsed) = waiting_for_history(move |_, stop| {
        if let Some(tx) = send.take() {
            tx.send(stop.clone()).unwrap();
            let _ = pending.recv_timeout(START_LIMIT);
        }
    });
    drop(release);
    stopper.join().unwrap();
    assert_eq!(error, Error::Stopped);
    assert!(elapsed < Duration::from_secs(10));
}

#[test]
fn process_exit_interrupts_history_wait() {
    if watchdog::parent("windows::startup_tests::process_exit_interrupts_history_wait") {
        return;
    }
    let (release, pending) = mpsc::channel::<()>();
    let (error, elapsed) = waiting_for_history(move |process, _| {
        // SAFETY: the test owns the handle to its suspended child.
        assert_ne!(unsafe { TerminateProcess(process.as_raw_handle(), 1) }, 0);
        // Keep the probe outstanding while the caller observes process exit.
        let _ = pending.recv_timeout(START_LIMIT);
    });
    drop(release);
    assert_eq!(error, Error::Launch);
    assert!(
        elapsed < Duration::from_secs(10),
        "process exit was ignored"
    );
}
