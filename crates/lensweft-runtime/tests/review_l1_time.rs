//! Independent review: time inside a Wait is not working time. The delivery
//! callback is the work, because it holds the worker for a known time.
use lensweft_editor::Id;
use lensweft_runtime::runtime_v1::{
    run_with_waits, Host, Phase, Request, RunReport, StepUpdate, Terminal, MAX_RUN_TIME,
};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Wire};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    thread::{self, sleep},
    time::{Duration, Instant},
};

const fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn wait(id: &str, millis: u32) -> Wire {
    json!({"id":id,"kind":"action","action":"system.wait","version":2,"outputs":{},
        "inputs":{"duration":{"kind":"literal","value":{"type":"Duration","value":millis}}}})
}

/// `body` once for each of `items` items.
fn looped(items: usize, body: Wire) -> Vec<u8> {
    let text = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let parts = vec!["a"; items].join(",");
    let split = json!({"id":"cut","kind":"action","action":"text.split","version":1,
        "inputs":{"text":text(&parts),"delimiter":text(",")},"outputs":{"parts":"parts"}});
    let each = json!({"id":"loop","kind":"for_each","items":"parts","item":"word","body":body});
    serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"review","name":"Synthetic","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"parts","name":"Parts","type":"List","scope":"local"},
            {"id":"word","name":"Word","type":"Text","scope":"local"}],
        "body":[split, each]
    }))
    .unwrap()
}

fn run(
    wire: &[u8],
    stop: &StopSignal,
    work: Duration,
    deliver: &dyn Fn(StepUpdate),
) -> (RunReport, Duration) {
    let start = Instant::now();
    let report = run_with_waits(
        Request {
            workflow: wire,
            workflow_id: &Id::new("review").unwrap(),
            revision: 1,
            revision_hash: Sha256::digest(wire).into(),
            generation: 1,
            inputs: &HashMap::new(),
            control: &stop.control(),
            deadline: Deadline::after(work).unwrap(),
        },
        Host::default(),
        deliver,
    );
    (report, start.elapsed())
}

#[test]
fn many_tiny_or_empty_waits_give_no_extra_working_time() {
    for millis in [0, 1, 3] {
        let wire = looped(250, json!([wait("w", millis)]));
        let (report, took) = run(&wire, &StopSignal::default(), ms(300), &|_| sleep(ms(2)));
        assert_eq!(report.terminal, Terminal::TimedOut, "{millis}");
        let waits = report.events.iter().filter(|e| e.node.as_str() == "w");
        let waits = waits.filter(|e| e.phase == Phase::Started).count();
        let working = took.saturating_sub(ms(u64::from(millis)) * u32::try_from(waits).unwrap());
        println!("wait {millis} ms: {waits} waits, working time {working:?} of 300 ms");
        assert!(working < ms(400), "{millis}: {working:?}");
    }
}

#[test]
fn waits_in_a_loop_may_outlast_the_working_time() {
    // A system can wake up later than asked, and that is working time. So the
    // waits are few and long: each may be 100 ms late.
    let wire = looped(10, json!([wait("w", 150)]));
    let (report, took) = run(&wire, &StopSignal::default(), ms(1000), &|_| {});
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(took >= ms(1500), "{took:?}");
}

#[test]
fn a_wait_does_not_revive_working_time_that_is_already_used_up() {
    let wire = looped(1, json!([wait("w", 10_000)]));
    let (report, took) = run(&wire, &StopSignal::default(), ms(100), &|update| {
        if update.event.node.as_str() == "w" {
            sleep(ms(150));
        }
    });
    assert_eq!(report.terminal, Terminal::TimedOut);
    assert!(took < ms(2_000), "{took:?}");
}

#[test]
fn stop_wins_at_any_moment_of_a_loop_of_waits() {
    let wire = looped(
        250,
        json!([wait("none", 0), wait("tiny", 1), wait("long", 40)]),
    );
    let mut slowest = Duration::ZERO;
    for round in 0..60 {
        let stop = StopSignal::default();
        thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let (report, _) = run(&wire, &stop, ms(5_000), &|_| {});
                (report, Instant::now())
            });
            sleep(Duration::from_micros(5_000 + round * 1_370));
            let asked = Instant::now();
            stop.stop();
            let (report, ended) = worker.join().unwrap();
            assert_eq!(report.terminal, Terminal::Stopped);
            slowest = slowest.max(ended.saturating_duration_since(asked));
        });
    }
    println!("slowest Stop: {slowest:?}");
    assert!(slowest < ms(200), "{slowest:?}");

    // Stop in the last moment before a wait: it must not begin.
    let stop = StopSignal::default();
    let wire = looped(1, json!([wait("day", 80_000_000)]));
    let (report, took) = run(&wire, &stop, ms(5_000), &|update| {
        if update.event.node.as_str() == "day" {
            stop.stop();
        }
    });
    assert_eq!(report.terminal, Terminal::Stopped);
    assert!(took < ms(2_000), "{took:?}");
}

#[test]
fn no_number_of_waits_moves_the_end_past_the_cap() {
    let cap = Instant::now() + MAX_RUN_TIME;
    let mut end = Deadline::after(ms(2_000)).unwrap();
    for _ in 0..10_000 {
        end = end.extended(ms(86_400_000), cap);
        assert!(end.expires_at() <= cap);
    }
    assert_eq!(end.extended(Duration::MAX, cap).expires_at(), cap);
}
