use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn confirmed_windows_get_over_local_tls() {
    // The fixture temporarily trusts its ephemeral CA in CurrentUser.
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return;
    }
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );
    let mut server = Command::new("pwsh")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-File",
            "tests/support/web_tls.ps1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
    for case in [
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
    ] {
        writeln!(input, "{case}").unwrap();
        let port: u16 = lines.next().unwrap().unwrap().parse().unwrap();
        let host = text(&format!("127.0.0.1:{port}"));
        let step = get(
            "get",
            text(&format!("/{case}")),
            json!({"host":host}),
            "got",
        );
        let bytes = wire(&VARIABLES, vec![step]);
        let Ok(OpenedWorkflow::Editable(draft)) = decode(&bytes) else {
            panic!("test workflow")
        };
        let needs = web_needs(draft.editor().document());
        let key = run_key(&bytes);
        let web = ConfirmedWeb::windows(&key, &needs, &[], &|| false);
        let stop = StopSignal::default();
        let run = || {
            request(&bytes, None, 20_000, |req| {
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
        };
        if case == "slow" {
            std::thread::scope(|scope| {
                let cancel = scope.spawn(|| {
                    assert_eq!(lines.next().unwrap().unwrap(), "waiting");
                    let start = Instant::now();
                    stop.stop();
                    start
                });
                let report = run();
                assert_eq!(report.terminal, Terminal::Stopped);
                assert!(cancel.join().unwrap().elapsed() < Duration::from_secs(1));
            });
            continue;
        }
        let report = run();
        let problem = match case {
            "json" => {
                assert_eq!(gave(&report, "got"), r#"{"count":2}"#);
                continue;
            }
            "csv" => {
                assert_eq!(gave(&report, "got"), "id,name\n1,café");
                continue;
            }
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
            "{case}"
        );
        assert!(report.outputs.is_empty() && report.log.entries.is_empty());
    }
    drop(input);
    assert!(server.wait().unwrap().success());
}
