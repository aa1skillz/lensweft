use super::*;
use std::{
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
};

const CASES: [&str; 13] = [
    "json",
    "csv",
    "missing",
    "error",
    "redirect",
    "login",
    "broken",
    "large",
    "slow",
    "wrong",
    "expired",
    "untrusted",
    "client",
];

fn powershell() -> Command {
    let mut command = Command::new("pwsh");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-File",
        "tests/support/web_tls.ps1",
    ]);
    command.stdin(Stdio::null());
    command
}

fn wait_until(child: &mut Child, end: Instant) -> io::Result<Option<ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        thread::sleep(left.min(Duration::from_millis(10)));
    }
}

fn terminate(child: &mut Child) -> bool {
    let _ = child.kill();
    matches!(
        wait_until(child, Instant::now() + Duration::from_secs(2)),
        Ok(Some(_))
    )
}

struct Fixture {
    child: Child,
    lines: Receiver<io::Result<String>>,
    marker: PathBuf,
    _scratch: tempfile::TempDir,
    end: Instant,
}

impl Fixture {
    fn start() -> Self {
        let end = Instant::now() + Duration::from_secs(75);
        let scratch = tempfile::tempdir().expect("fixture start: create trust marker directory");
        let marker = scratch.path().join("root-thumbprint");
        let child = powershell()
            .arg("-TrustMarker")
            .arg(&marker)
            .args(["-Cases", &CASES.join(",")])
            .stdout(Stdio::piped())
            .spawn()
            .expect("fixture start: launch PowerShell");
        let (send, lines) = mpsc::channel();
        let mut fixture = Self {
            child,
            lines,
            marker,
            _scratch: scratch,
            end,
        };
        let stdout = fixture.child.stdout.take().expect("fixture start: stdout");
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        assert_eq!(fixture.line("fixture start", 10), "started");
        assert_eq!(fixture.line("fixture trust", 10), "trusted");
        fixture
    }

    fn remaining(&self, seconds: u64) -> Duration {
        self.end
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(seconds))
    }

    fn line(&self, phase: &str, seconds: u64) -> String {
        self.lines
            .recv_timeout(self.remaining(seconds))
            .unwrap_or_else(|err| panic!("{phase}: PowerShell stdout {err}"))
            .unwrap_or_else(|err| panic!("{phase}: PowerShell stdout {err}"))
    }

    fn finish(&mut self) {
        let end = Instant::now() + self.remaining(10);
        let status = wait_until(&mut self.child, end)
            .expect("fixture trust cleanup: read exit status")
            .expect("fixture trust cleanup: timed out");
        assert!(status.success(), "fixture trust cleanup: {status}");
        assert!(
            !self.marker.exists(),
            "fixture trust cleanup: marker remains"
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Kill and reap before using the marker so a late add cannot race removal.
        if !terminate(&mut self.child) {
            let _ = writeln!(io::stderr(), "fixture trust cleanup: server did not exit");
            return;
        }
        if !self.marker.exists() {
            return;
        }
        let cleaned = powershell()
            .arg("-TrustMarker")
            .arg(&self.marker)
            .arg("-Cleanup")
            .spawn()
            .is_ok_and(|mut child| {
                if let Ok(Some(status)) =
                    wait_until(&mut child, Instant::now() + Duration::from_secs(8))
                {
                    status.success()
                } else {
                    terminate(&mut child);
                    false
                }
            });
        if !cleaned || self.marker.exists() {
            let _ = writeln!(
                io::stderr(),
                "fixture trust cleanup: fallback removal failed"
            );
        }
    }
}

fn run_case(bytes: &[u8], stop: &StopSignal) -> RunReport {
    let Ok(OpenedWorkflow::Editable(draft)) = decode(bytes) else {
        panic!("test workflow")
    };
    let needs = web_needs(draft.editor().document());
    let key = run_key(bytes);
    let web = ConfirmedWeb::windows(&key, &needs, &[], &|| false);
    request(bytes, None, 20_000, |req| {
        run_with_waits(
            Request {
                control: &stop.control(),
                ..req
            },
            Host {
                web: Some(&web),
                ..Host::default()
            },
            &|_| {},
        )
    })
}

#[test]
fn confirmed_windows_get_over_local_tls() {
    // The fixture temporarily trusts its ephemeral CA on a disposable runner.
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        writeln!(
            io::stderr(),
            "web TLS fixture SKIPPED: requires a GitHub-hosted Windows runner"
        )
        .expect("write fixture skip reason");
        return;
    }
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );

    let mut fixture = Fixture::start();
    for case in CASES {
        let listening = fixture.line(&format!("{case} listen"), 10);
        let port: u16 = listening
            .strip_prefix(&format!("listen {case} "))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{case} listen: unexpected response {listening:?}"));
        let host = text(&format!("127.0.0.1:{port}"));
        let step = get(
            "get",
            text(&format!("/{case}")),
            json!({"host":host}),
            "got",
        );
        let bytes = wire(&VARIABLES, vec![step]);
        let stop = StopSignal::default();
        let control = stop.clone();
        let (send, result) = mpsc::channel();
        // An outer deadline also catches regressions in the product's own deadline.
        let started = Instant::now();
        thread::spawn(move || {
            let _ = send.send(run_case(&bytes, &control));
        });
        let stop_at = if case == "slow" {
            assert_eq!(fixture.line("slow answer", 10), "waiting");
            let now = Instant::now();
            stop.stop();
            Some(now)
        } else {
            None
        };
        let deadline = started + Duration::from_secs(u64::from(DEFAULT_WEB_SECONDS) + 2);
        let deadline = stop_at.map_or(deadline, |now| now + Duration::from_secs(1));
        let report = result
            .recv_timeout(
                deadline
                    .min(fixture.end)
                    .saturating_duration_since(Instant::now()),
            )
            .unwrap_or_else(|err| {
                stop.stop();
                panic!("{case} answer: runtime GET did not return within its wait limit ({err})")
            });
        let stopped_in = stop_at.map(|at| at.elapsed());
        let completion = format!(
            "{case} TLS/answer completion (runtime {:?})",
            report.terminal
        );
        assert_eq!(
            fixture.line(&completion, 12),
            format!("done {case}"),
            "{completion}"
        );
        match case {
            "slow" => {
                assert_eq!(report.terminal, Terminal::Stopped, "{case} answer");
                assert!(
                    stopped_in.unwrap() < Duration::from_secs(1),
                    "{case} answer"
                );
            }
            "json" | "csv" => {
                assert_eq!(report.terminal, Terminal::Succeeded, "{case} answer");
                let expected = if case == "json" {
                    r#"{"count":2}"#
                } else {
                    "id,name\n1,café"
                };
                assert_eq!(gave(&report, "got"), expected, "{case} answer");
            }
            _ => {
                let problem = match case {
                    "missing" => WebProblem::Status(404),
                    "error" => WebProblem::Status(500),
                    "redirect" => WebProblem::Status(302),
                    "login" => WebProblem::Status(401),
                    "large" => WebError::TooLarge.into(),
                    "broken" => WebError::NoConnection.into(),
                    "client" => WebError::ClientCertificate.into(),
                    _ => WebError::Certificate.into(),
                };
                assert_eq!(
                    report.terminal,
                    Terminal::Failed(Failure::Web(problem)),
                    "{case} answer"
                );
                assert!(
                    report.outputs.is_empty() && report.log.entries.is_empty(),
                    "{case} answer"
                );
            }
        }
        // Write to the OS stream so successful cases appear in hosted libtest logs.
        writeln!(io::stderr(), "web TLS case {case}: PASS").expect("write case evidence");
    }
    fixture.finish();
}

#[test]
fn local_tls_fixture_reports_why_it_skips_off_ci() {
    use std::io::{Read, Seek, SeekFrom};

    let mut stderr = tempfile::tempfile().expect("skip test: create log");
    let mut child = Command::new(std::env::current_exe().expect("skip test: executable"))
        .args(["--exact", "web_tls::confirmed_windows_get_over_local_tls"])
        .env_remove("GITHUB_ACTIONS")
        .env_remove("RUNNER_ENVIRONMENT")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr.try_clone().expect("skip test: clone log"))
        .spawn()
        .expect("skip test: start fixture test");
    let status = wait_until(&mut child, Instant::now() + Duration::from_secs(10));
    if !matches!(status, Ok(Some(_))) {
        terminate(&mut child);
    }
    assert!(status.unwrap().expect("skip test: timed out").success());

    let mut log = String::new();
    stderr.seek(SeekFrom::Start(0)).unwrap();
    stderr.read_to_string(&mut log).unwrap();
    assert!(
        log.contains("SKIPPED: requires a GitHub-hosted Windows runner"),
        "{log}"
    );
}
