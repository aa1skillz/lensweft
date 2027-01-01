use super::*;
use crate::{
    loopback_tls::{windows::TestRoot, Authority},
    web_tls_server::{WebTls, CASES},
};
use std::{
    io::{self, Write},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
};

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

    let end = Instant::now() + Duration::from_secs(75);
    let started = Instant::now();
    let ca = Authority::new();
    let trust = TestRoot::install(&ca.cert).expect("install temporary WinHTTP TLS root");
    writeln!(
        io::stderr(),
        "web TLS fixture trust ready: {} µs",
        started.elapsed().as_micros()
    )
    .expect("write fixture timing");
    for case in CASES {
        let started = Instant::now();
        let fixture = WebTls::start(case, &ca);
        writeln!(
            io::stderr(),
            "web TLS {case} fixture ready: {} µs",
            started.elapsed().as_micros()
        )
        .expect("write case timing");
        let host = text(&fixture.address().to_string());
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
            fixture
                .waiting
                .recv_timeout(
                    end.saturating_duration_since(Instant::now())
                        .min(Duration::from_secs(10)),
                )
                .expect("slow fixture did not receive the WinHTTP request");
            let now = Instant::now();
            stop.stop();
            Some(now)
        } else {
            None
        };
        let deadline = started + Duration::from_secs(u64::from(DEFAULT_WEB_SECONDS) + 2);
        let deadline = stop_at.map_or(deadline, |now| now + Duration::from_secs(1));
        let report = result
            .recv_timeout(deadline.min(end).saturating_duration_since(Instant::now()))
            .unwrap_or_else(|err| {
                stop.stop();
                panic!("{case} answer: runtime GET did not return within its wait limit ({err})")
            });
        let stopped_in = stop_at.map(|at| at.elapsed());
        let completion = format!(
            "{case} TLS/answer completion (runtime {:?})",
            report.terminal
        );
        fixture
            .done
            .recv_timeout(
                end.saturating_duration_since(Instant::now())
                    .min(Duration::from_secs(12)),
            )
            .unwrap_or_else(|err| panic!("{completion}: {err}"))
            .unwrap_or_else(|err| panic!("{completion}: {err}"));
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
    drop(trust);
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
