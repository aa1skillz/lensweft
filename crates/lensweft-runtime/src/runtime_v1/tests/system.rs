use super::{for_each::*, *};
use lensweft_editor::{
    workflow::{DurationLiteral, WaitDurationMillis},
    Binding as EditBinding, Change, Command, PriorTextTarget,
};
use std::{sync::mpsc, thread, time::Instant};

fn step(node: &str, action: &str, version: u32, inputs: &[(&str, Input)]) -> Node {
    Node::Action {
        id: id(node),
        action: Action::catalog(
            action,
            version,
            Bindings {
                inputs: inputs
                    .iter()
                    .map(|(key, value)| ((*key).into(), value.clone()))
                    .collect(),
                ..Bindings::default()
            },
        )
        .unwrap(),
    }
}

fn log(node: &str, message: Input) -> Node {
    step(node, "system.log", 1, &[("message", message)])
}

fn wait(version: u32, duration: u32) -> Node {
    let duration = if version == 1 {
        DurationLiteral::from_wire(&duration.to_string()).unwrap()
    } else {
        DurationLiteral::from_millis(WaitDurationMillis::new(duration).unwrap())
    };
    step(
        "delay",
        "system.wait",
        version,
        &[("duration", Input::Duration(duration))],
    )
}

#[test]
fn logs_follow_selected_branch_and_loop_item_and_keep_text_in_the_run() {
    let mut draft = draft(
        vec![
            log("host", Input::Variable(id("source"))),
            parts("một,hai"),
            each(
                "outer",
                "word",
                vec![Node::IfV2 {
                    id: id("if"),
                    condition: IfV2Condition::Literal(true),
                    then_body: vec![wait(2, 1), log("item", literal("first draft"))],
                    else_body: vec![log("skipped", literal("never"))],
                }],
            ),
        ],
        vec![
            variable("source", Scope::Input),
            Variable {
                ty: Scalar::List,
                ..variable("parts", Scope::Local)
            },
            variable("word", Scope::Local),
        ],
    );
    let editor = draft.editor();
    let document = editor.document();
    let (workflow, revision, node_id) = (document.id().clone(), document.revision(), id("item"));
    let entry = lensweft_catalog::resolve("system.log", Some(1)).unwrap();
    let lensweft_catalog::Kind::Action(action) = &entry.kind else {
        panic!("expected the Log action");
    };
    assert_eq!(
        editor
            .prior_produced_text_sources(
                PriorTextTarget::Saved {
                    workflow: &workflow,
                    revision,
                    node: &node_id
                },
                entry.id,
                action.version,
                &action.fields[0],
                None
            )
            .unwrap(),
        [&id("word")]
    );
    draft
        .dispatch(Command::SetBinding {
            workflow,
            revision,
            node_id,
            binding: EditBinding::Field {
                action: entry.id.to_owned(),
                version: action.version,
                change: Change::Input {
                    key: "message".into(),
                    value: Some(Input::Variable(id("word"))),
                },
            },
        })
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    let bytes = draft.to_bytes().unwrap();
    let report = run(Request {
        revision: draft.editor().document().revision(),
        ..request(
            &bytes,
            &id("labels"),
            &StopSignal::default().control(),
            &HashMap::from([(id("source"), Value::Text("input".into()))]),
        )
    });
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(
        report
            .log
            .entries
            .iter()
            .map(|entry| (
                entry.level,
                entry.node.as_str(),
                entry.iteration,
                entry.text.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            (LogLevel::Info, "host", None, "input"),
            (LogLevel::Info, "item", Some(1), "một"),
            (LogLevel::Info, "item", Some(2), "hai"),
        ]
    );
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.node == id("delay") && e.phase == Phase::Completed)
            .count(),
        2
    );
    assert!(report.outputs.is_empty());
    assert_eq!(draft.to_bytes().unwrap(), bytes);
}

#[test]
fn log_keeps_bounded_entries_and_valid_utf8() {
    let mut log = RunLog::default();
    let node = id("log");
    let long = "ệ".repeat(MAX_LOG_ENTRY_BYTES);
    for _ in 0..MAX_LOG_ENTRIES {
        log.record(&node, None, &long);
    }
    assert!(log.omitted > 0);
    assert!(log.bytes <= MAX_LOG_BYTES);
    assert!(log
        .entries
        .iter()
        .all(|e| e.truncated && e.text.len() <= MAX_LOG_ENTRY_BYTES));

    let mut empty = RunLog::default();
    for _ in 0..=MAX_LOG_ENTRIES {
        empty.record(&node, None, "");
    }
    assert_eq!(empty.entries.len(), MAX_LOG_ENTRIES);
    assert_eq!(empty.omitted, 1);
}

#[test]
fn wait_accepts_both_versions_and_refuses_out_of_range_before_starting() {
    let run = |node| {
        let bytes = draft(vec![node], vec![]).to_bytes().unwrap();
        super::run(request(
            &bytes,
            &id("labels"),
            &StopSignal::default().control(),
            &HashMap::new(),
        ))
    };
    for version in [1, 2] {
        let start = Instant::now();
        assert_eq!(run(wait(version, 12)).terminal, Terminal::Succeeded);
        assert!(start.elapsed() >= Duration::from_millis(12));
    }
    let report = run(wait(1, WaitDurationMillis::MAX + 1));
    assert_eq!(
        report.terminal,
        Terminal::Rejected(Failure::UnsupportedOption("duration"))
    );
    assert_eq!(report.rejected_node, Some(id("delay")));
    assert!(report.events.is_empty());
}

#[test]
fn waiting_uses_run_deadline_and_stop_wakes_the_worker() {
    let bytes = draft(
        vec![wait(2, 10_000), log("after", literal("never"))],
        vec![],
    )
    .to_bytes()
    .unwrap();
    let workflow = id("labels");
    let inputs = HashMap::new();
    let stop = StopSignal::default();
    let control = stop.control();

    let (tx, rx) = mpsc::sync_channel(4);
    let (done, result) = mpsc::sync_channel(1);
    thread::scope(|scope| {
        scope.spawn(|| {
            let report = run_observed(request(&bytes, &workflow, &control, &inputs), &tx);
            done.send(report).unwrap();
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap().event.phase,
            Phase::Started
        );
        stop.stop();
        let report = result.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(report.terminal, Terminal::Stopped);
        assert_eq!(report.events.len(), 1);
        assert!(report.log.entries.is_empty());
    });

    let control = StopSignal::default().control();
    let mut request = request(&bytes, &workflow, &control, &inputs);
    request.deadline = Deadline::after(Duration::from_millis(250)).unwrap();
    let report = run(request);
    assert_eq!(report.terminal, Terminal::TimedOut);
    assert_eq!(report.events.len(), 1);
    assert!(report.log.entries.is_empty());
}

#[test]
fn business_reason_ends_run_without_outputs_or_later_steps() {
    let bytes = draft(
        vec![
            text_step(
                "trim",
                "text.trim",
                &[("text", literal(" result "))],
                "answer",
            ),
            step(
                "exception",
                "queue.raise_business",
                1,
                &[
                    ("code", literal("MISSING_ATTACHMENT")),
                    ("message", literal("Review intake")),
                ],
            ),
            log("after", literal("never")),
        ],
        vec![variable("answer", Scope::Output)],
    )
    .to_bytes()
    .unwrap();
    let report = run(request(
        &bytes,
        &id("labels"),
        &StopSignal::default().control(),
        &HashMap::new(),
    ));
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::BusinessException)
    );
    assert_eq!(report.rejected_node, Some(id("exception")));
    assert_eq!(report.events.len(), 3);
    assert!(report.outputs.is_empty());
    assert!(report.log.entries.is_empty());
    let reason = report.business_reason.unwrap();
    assert_eq!(reason.code, "MISSING_ATTACHMENT");
    assert_eq!(reason.message.as_deref(), Some("Review intake"));
}

fn named(node: &str, duration: u32) -> Node {
    let duration = DurationLiteral::from_millis(WaitDurationMillis::new(duration).unwrap());
    step(
        node,
        "system.wait",
        2,
        &[("duration", Input::Duration(duration))],
    )
}

fn when(condition: IfV2Condition, then_body: Vec<Node>, else_body: Vec<Node>) -> Node {
    Node::IfV2 {
        id: id("if"),
        condition,
        then_body,
        else_body,
    }
}

/// Runs with a working time of 200 ms, as a host that allows waits.
fn waiting(body: Vec<Node>, control: &WaitControl) -> RunReport {
    let flag = Variable {
        ty: Scalar::Boolean,
        ..variable("flag", Scope::Input)
    };
    let uses_flag = body.iter().any(|node| {
        matches!(node, Node::IfV2 { condition, .. }
            if matches!(condition, IfV2Condition::Variable(_)))
    });
    let bytes = draft(body, vec![flag]).to_bytes().unwrap();
    let inputs = if uses_flag {
        HashMap::from([(id("flag"), Value::Boolean(true))])
    } else {
        HashMap::new()
    };
    run_with_waits(
        Request {
            deadline: Deadline::after(Duration::from_millis(200)).unwrap(),
            ..request(&bytes, &id("labels"), control, &inputs)
        },
        Host::default(),
        &|_| {},
    )
}

#[test]
fn time_inside_a_wait_is_not_working_time_when_the_host_allows_waits() {
    let control = StopSignal::default().control();
    let start = Instant::now();
    let report = waiting(
        vec![
            named("one", 300),
            named("two", 300),
            log("after", literal("done")),
        ],
        &control,
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.log.entries.len(), 1);
    assert!(start.elapsed() >= Duration::from_millis(600));

    // The working time itself does not grow.
    let mut budget = Budget {
        control: &control,
        deadline: Deadline::after(Duration::from_millis(40)).unwrap(),
        waits_until: Instant::now().checked_add(MAX_RUN_TIME),
        bytes: 0,
        data: 0,
        last: false,
        person: None,
        web_limits: Default::default(),
        web: None,
        script: None,
        python: None,
        stepper: None,
        calls: Vec::new(),
    };
    budget.start_wait(Duration::from_millis(20));
    assert!(budget.deadline.remaining() <= Duration::from_millis(60));
    budget.start_wait(MAX_RUN_TIME);
    assert!(budget.deadline.expires_at() == budget.waits_until.unwrap());
    thread::sleep(Duration::from_millis(1));
    assert!(budget.deadline.remaining() < MAX_RUN_TIME);
}

#[test]
fn waits_that_cannot_fit_a_day_are_refused_before_any_step() {
    const HALF: u32 = 12 * 60 * 60 * 1000;
    let control = StopSignal::default().control();
    let yes = || IfV2Condition::Literal(true);
    let flag = || IfV2Condition::Variable(id("flag"));
    for (body, wait) in [
        (vec![named("all", WaitDurationMillis::MAX)], "all"),
        (vec![named("one", HALF), named("two", HALF)], "two"),
        (
            vec![
                named("one", HALF),
                when(yes(), vec![named("two", HALF)], vec![]),
            ],
            "two",
        ),
        (
            vec![
                named("one", HALF),
                when(flag(), vec![named("two", HALF)], vec![named("other", HALF)]),
            ],
            "two",
        ),
    ] {
        let mut body = body;
        body.insert(0, log("first", literal("never")));
        let report = waiting(body, &control);
        assert_eq!(report.terminal, Terminal::Rejected(Failure::WaitsTooLong));
        assert_eq!(report.rejected_node, Some(id(wait)));
        assert!(report.events.is_empty() && report.log.entries.is_empty());
    }
    // A wait that some or all runs pass by does not count.
    for body in [
        vec![when(
            IfV2Condition::Literal(false),
            vec![named("all", WaitDurationMillis::MAX)],
            vec![],
        )],
        vec![when(
            flag(),
            vec![],
            vec![named("all", WaitDurationMillis::MAX)],
        )],
    ] {
        assert_eq!(waiting(body, &control).terminal, Terminal::Succeeded);
    }
}

#[test]
fn stop_ends_a_wait_that_outlasts_the_working_time() {
    let stop = StopSignal::default();
    let control = stop.control();
    thread::scope(|scope| {
        let worker = scope.spawn(|| {
            waiting(
                vec![named("hour", 3_600_000), log("after", literal("never"))],
                &control,
            )
        });
        thread::sleep(Duration::from_millis(400));
        assert!(!worker.is_finished(), "the wait outlasts the working time");
        let asked = Instant::now();
        stop.stop();
        let report = worker.join().unwrap();
        assert!(asked.elapsed() < Duration::from_millis(500));
        assert_eq!(report.terminal, Terminal::Stopped);
        assert!(report.log.entries.is_empty());
    });
}

#[test]
fn a_full_log_keeps_nothing_after_the_first_omitted_entry() {
    let mut log = RunLog::default();
    let node = id("log");
    let long = "x".repeat(MAX_LOG_ENTRY_BYTES);
    while log.omitted == 0 {
        log.record(&node, None, &long);
    }
    let kept = log.entries.len();
    log.record(&node, None, "");
    assert_eq!((log.entries.len(), log.omitted), (kept, 2));
}
