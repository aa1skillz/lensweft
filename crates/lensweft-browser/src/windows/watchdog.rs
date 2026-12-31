//! Each installed-browser test runs in its own process and outer kill-on-close
//! Job. No hung native call or libtest capture lock can outlive the deadline.
use super::{job, thread, AsRawHandle, AssignProcessToJobObject, Duration, Instant, Path};

const ROOT: &str = "LENSWEFT_FIXTURE_WATCH";
#[derive(Clone, Copy, Debug)]
pub enum Phase {
    Start,
    Recovery,
    Trust,
    Launch,
    Profile,
    Attach,
    Navigate,
    Reply,
    Read,
    Stop,
    Cleanup,
    Trap,
    Tls,
    Audit,
    Cookie,
}
use Phase::*;
const PHASES: &[Phase] = &[
    Start, Recovery, Trust, Launch, Profile, Attach, Navigate, Reply, Read, Stop, Cleanup, Trap,
    Tls, Audit, Cookie,
];

pub fn phase(p: Phase) {
    if let Some(root) = std::env::var_os(ROOT) {
        let _ = std::fs::write(Path::new(&root).join("last"), [p as u8]);
    }
}

pub fn parent(name: &str) -> bool {
    checked_parent(name, &[])
}

pub fn checked_parent(name: &str, markers: &[&str]) -> bool {
    let start = Instant::now();
    if let Some(root) = std::env::var_os(ROOT) {
        while !Path::new(&root).join("go").is_file() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "watchdog handshake"
            );
            thread::sleep(Duration::from_millis(10));
        }
        phase(Start);
        return false;
    }

    let root = tempfile::tempdir().unwrap();
    let outer = job().unwrap();
    let output = root.path().join("output");
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    if !markers.is_empty() {
        let file = std::fs::File::create(&output).unwrap();
        command.stdout(file.try_clone().unwrap()).stderr(file);
    }
    let mut worker = command
        .args(["--exact", name, "--nocapture", "--include-ignored"])
        .env(ROOT, root.path())
        .spawn()
        .unwrap();
    // SAFETY: owned job and child handles. The worker cannot start the
    // test until the assignment succeeds and the parent releases it.
    if unsafe { AssignProcessToJobObject(outer.as_raw_handle(), worker.as_raw_handle()) } == 0 {
        let _ = worker.kill();
        panic!("watchdog assignment failed");
    }
    std::fs::write(root.path().join("go"), []).unwrap();
    loop {
        if let Some(status) = worker.try_wait().unwrap() {
            if !markers.is_empty() {
                let bytes = std::fs::read(&output).unwrap();
                let log = String::from_utf8_lossy(&bytes);
                assert!(
                    !markers.iter().any(|m| log.contains(m)),
                    "private marker in worker output"
                );
                eprintln!("{log}");
            }
            let elapsed = start.elapsed().as_secs_f64();
            eprintln!(
                "edge-test {name} success={} seconds={elapsed:.2}",
                status.success()
            );
            assert!(
                status.success() && root.path().join("last").is_file(),
                "{name} failed"
            );
            return true;
        }
        if start.elapsed() >= Duration::from_secs(90) {
            drop(outer);
            let last = std::fs::read(root.path().join("last")).unwrap_or_default();
            let phase = last
                .first()
                .and_then(|&v| PHASES.get(v as usize))
                .unwrap_or(&Start);
            panic!("edge-test {name} timeout after 90s phase={phase:?}");
        }
        thread::sleep(Duration::from_millis(25));
    }
}
