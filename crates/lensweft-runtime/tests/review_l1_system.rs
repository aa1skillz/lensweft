//! Independent review of Log, Wait and business exceptions. Workflows are plain
//! saved wires, so nothing here depends on how an editor would build them.
use lensweft_editor::Id;
use lensweft_runtime::runtime_v1::{
    run, run_observed, Failure, Phase, Request, RunReport, Terminal,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use serde_json::{json, Value as Wire};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn text(value: &str) -> Wire {
    json!({"kind":"literal","value":{"type":"Text","value":value}})
}

fn step(id: &str, action: &str, version: u32, inputs: Wire) -> Wire {
    json!({"id":id,"kind":"action","action":action,"version":version,"inputs":inputs,"outputs":{}})
}

fn log(id: &str, message: Wire) -> Wire {
    step(id, "system.log", 1, json!({ "message": message }))
}

/// `raw` is put in the file as it is, so it can be a token no editor writes.
fn wait(id: &str, version: u32, raw: &str) -> Wire {
    let raw: Wire = serde_json::from_str(raw).unwrap();
    let duration = json!({"kind":"literal","value":{"type":"Duration","value":raw}});
    step(id, "system.wait", version, json!({ "duration": duration }))
}

fn split(id: &str, value: &str, list: &str) -> Wire {
    json!({"id":id,"kind":"action","action":"text.split","version":1,
        "inputs":{"text":text(value),"delimiter":text(",")},"outputs":{"parts":list}})
}

fn each(id: &str, items: &str, item: &str, body: Wire) -> Wire {
    json!({"id":id,"kind":"for_each","items":items,"item":item,"body":body})
}

fn wire(variables: Wire, body: Wire) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"review","name":"Synthetic","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,"body":body
    }))
    .unwrap()
}

fn list(items: &str, item: &str) -> Wire {
    json!([
        {"id":items,"name":items,"type":"List","scope":"local"},
        {"id":item,"name":item,"type":"Text","scope":"local"}
    ])
}

fn with<T>(
    wire: &[u8],
    control: &WaitControl,
    time: Duration,
    go: impl FnOnce(Request<'_>) -> T,
) -> T {
    go(Request {
        workflow: wire,
        workflow_id: &Id::new("review").unwrap(),
        revision: 1,
        revision_hash: Sha256::digest(wire).into(),
        generation: 1,
        inputs: &HashMap::new(),
        control,
        deadline: Deadline::after(time).unwrap(),
    })
}

fn result(wire: &[u8]) -> RunReport {
    let control = StopSignal::default().control();
    with(wire, &control, Duration::from_secs(20), |request| {
        run(request)
    })
}

fn commas(count: usize) -> String {
    vec!["a"; count].join(",")
}

#[test]
fn stop_ends_a_wait_deep_in_a_loop_at_once_and_nothing_follows() {
    let body = json!([
        split("cut", &commas(50), "parts"),
        each(
            "loop",
            "parts",
            "word",
            json!([
                {"id":"if","kind":"if","condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
                 "then":[wait("hold", 2, "15000"), log("after", text("never"))],"else":[]}
            ])
        ),
        log("end", text("never"))
    ]);
    let wire = wire(list("parts", "word"), body);
    let mut slowest = Duration::ZERO;
    for _ in 0..20 {
        let stop = StopSignal::default();
        let control = stop.control();
        let (sent, events) = mpsc::sync_channel(64);
        let (took, report) = thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let report = with(&wire, &control, Duration::from_secs(20), |request| {
                    run_observed(request, &sent)
                });
                (Instant::now(), report)
            });
            loop {
                let update = events.recv_timeout(Duration::from_secs(5)).unwrap();
                if update.event.node.as_str() == "hold" {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(5));
            let asked = Instant::now();
            stop.stop();
            let (ended, report) = worker.join().unwrap();
            (ended.saturating_duration_since(asked), report)
        });
        slowest = slowest.max(took);
        assert_eq!(report.terminal, Terminal::Stopped);
        assert_eq!(report.events.last().unwrap().node.as_str(), "hold");
        assert!(report.log.entries.is_empty() && report.outputs.is_empty());
    }
    println!("slowest Stop during a wait: {slowest:?}");
    assert!(slowest < Duration::from_millis(250), "{slowest:?}");
}

#[test]
fn the_deadline_covers_many_short_waits_in_a_loop() {
    let wire = wire(
        list("parts", "word"),
        json!([
            split("cut", &commas(100), "parts"),
            each("loop", "parts", "word", json!([wait("hold", 2, "50")]))
        ]),
    );
    let control = StopSignal::default().control();
    let start = Instant::now();
    let report = with(&wire, &control, Duration::from_millis(400), |r| run(r));
    let took = start.elapsed();
    assert_eq!(report.terminal, Terminal::TimedOut);
    assert!(took >= Duration::from_millis(390), "{took:?}");
    assert!(took < Duration::from_millis(900), "{took:?}");
}

#[test]
fn a_saved_wait_outside_its_range_never_starts_a_run() {
    for version in [1, 2] {
        for raw in [
            "-1",
            "86400001",
            "4294967296",
            "4294967297",
            "18446744073709551616",
            "1.5",
            "1e3",
            "\"5\"",
            "null",
            "true",
        ] {
            let wire = wire(
                json!([]),
                json!([log("first", text("x")), wait("w", version, raw)]),
            );
            let report = result(&wire);
            assert!(
                matches!(report.terminal, Terminal::Rejected(_)),
                "v{version} {raw}: {:?}",
                report.terminal
            );
            assert!(report.events.is_empty() && report.log.entries.is_empty());
        }
        let zero = result(&wire(json!([]), json!([wait("w", version, "0")])));
        assert_eq!(zero.terminal, Terminal::Succeeded);
    }
}

#[test]
fn a_business_exception_ends_the_run_inside_if_and_loop() {
    let wire = wire(
        list("parts", "word"),
        json!([
            split("cut", "A1,B2", "parts"),
            each(
                "loop",
                "parts",
                "word",
                json!([
                    log("before", json!({"kind":"variable","id":"word"})),
                    {"id":"if","kind":"if","condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
                     "then":[step("raise", "queue.raise_business", 1,
                        json!({"code":{"kind":"variable","id":"word"}})),
                        log("same_arm", text("never"))],"else":[]},
                    log("same_item", text("never"))
                ])
            ),
            log("end", text("never"))
        ]),
    );
    let report = result(&wire);
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::BusinessException)
    );
    assert_eq!(report.rejected_node.as_ref().unwrap().as_str(), "raise");
    let logged: Vec<_> = report.log.entries.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(logged, ["A1"]);
    assert_eq!(report.business_reason.unwrap().code, "A1");
    assert_eq!(report.events.last().unwrap().phase, Phase::Started);
}

#[test]
fn the_largest_loop_keeps_a_bounded_log_and_counts_the_rest() {
    let wire = wire(
        list("parts", "word"),
        json!([
            split("cut", &commas(256), "parts"),
            each(
                "loop",
                "parts",
                "word",
                json!([log("say", text("m")), log("again", text("n"))])
            )
        ]),
    );
    let report = result(&wire);
    assert_eq!(
        report.terminal,
        Terminal::Succeeded,
        "{:?}",
        report.rejected_node
    );
    assert_eq!(report.log.entries.len(), 128);
    assert_eq!(report.log.entries.len() + report.log.omitted, 512);
}

/// The view shows one line, after the last entry, for all that is missing. That
/// is only true if nothing is missing between two entries it shows.
#[test]
fn a_full_log_has_no_unmarked_hole_between_two_entries() {
    let long = "x".repeat(8_000);
    let mut body: Vec<_> = (0..9)
        .map(|n| log(&format!("long_{n}"), text(&long)))
        .collect();
    body.push(log("short", text("last")));
    let report = result(&wire(json!([]), body.into()));
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(report.log.omitted > 0, "control: the log is full");
    let shown: Vec<_> = report.log.entries.iter().map(|e| e.node.as_str()).collect();
    let expected: Vec<_> = (0..shown.len()).map(|n| format!("long_{n}")).collect();
    assert_eq!(shown, expected, "an entry before the last one is missing");
}

#[test]
fn nothing_that_can_be_printed_holds_the_text_of_a_log_or_a_reason() {
    let secret = "SYNTHETIC-SECRET";
    let raise = json!({"code":text(secret),"message":text(secret)});
    let wire = wire(
        json!([]),
        json!([
            log("say", text(secret)),
            step("raise", "queue.raise_business", 1, raise)
        ]),
    );
    let report = result(&wire);
    assert_eq!(report.log.entries[0].text, secret);
    // Neither the entry, the reason, the event nor the report has a Debug form.
    let printed = format!("{:?} {:?}", report.terminal, report.rejected_node);
    assert!(!printed.contains(secret));
}
