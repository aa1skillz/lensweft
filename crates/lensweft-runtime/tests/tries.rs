//! A Try runs its steps again, passes over a failure or goes another way. It
//! never hides that something failed, and never goes on after the end of a run.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::{
    formula::Formula,
    workflow::{column_identity::saved::decode_for_run, OpenedWorkflow},
    Branch, Scalar,
};
use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};
use tables::*;

/// A file that cannot be read the first times.
#[derive(Default)]
struct Files {
    fail: Vec<ReadError>,
    reads: RefCell<usize>,
    stop: Option<StopSignal>,
}

impl FileHost for Files {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        let mut reads = self.reads.borrow_mut();
        *reads += 1;
        if let Some(stop) = &self.stop {
            stop.stop();
        }
        match self.fail.get(*reads - 1) {
            Some(error) => Err(*error),
            None => Ok(b"Order\nA-1\n".to_vec()),
        }
    }
}

fn tried(node: &str, attempts: u8, wait: u8, body: Vec<Json>, catch: Vec<Json>) -> Json {
    json!({"id":node,"kind":"try","version":1,"attempts":attempts,"wait_seconds":wait,
        "body":body,"catch":catch})
}

/// A step that gives `to` the value of a formula.
fn set(node: &str, text: &str, to: &str) -> Json {
    let lookup = |name: &str| {
        let ty = if name == "item" {
            Scalar::Text
        } else {
            Scalar::Integer
        };
        Some((id(name), ty))
    };
    let formula = Formula::read(text, &lookup).unwrap_or_else(|_| panic!("{text}"));
    let setting = formula.setting().unwrap();
    let formula = literal("JSON", setting.as_value().clone());
    let mut step = step(
        node,
        "var.set",
        json!({"formula":formula}),
        json!({"value":to}),
    );
    step["version"] = json!(3);
    step
}

fn workflow(body: Vec<Json>) -> Vec<u8> {
    let variables = [
        ("orders", "DataTable", "output"),
        ("count", "Integer", "output"),
        ("other", "Integer", "output"),
        ("sum", "Integer", "output"),
        ("parts", "List", "local"),
        ("item", "Text", "local"),
        ("words", "Text", "local"),
        ("yes", "Boolean", "local"),
    ];
    wire(&variables, body)
}

fn run(body: Vec<Json>, files: &Files) -> RunReport {
    let wire = workflow(body);
    let stop = files.stop.clone().unwrap_or_default();
    Run {
        wire: &wire,
        columns: &[],
        files,
        stop: &stop,
        inputs: HashMap::new(),
    }
    .report()
}

fn number(report: &RunReport, name: &str) -> Option<i64> {
    let found = report.outputs.iter().find(|(id, _)| id.as_str() == name);
    found.map(|(_, value)| match value {
        Value::Integer(number) => *number,
        _ => panic!("a number"),
    })
}

fn fails(errors: &[ReadError]) -> Files {
    Files {
        fail: errors.to_vec(),
        ..Files::default()
    }
}

#[test]
fn a_file_in_use_is_read_again_after_a_pause() {
    let files = fails(&[ReadError::InUse]);
    let since = Instant::now();
    let body = vec![read("read", "orders.csv", "orders")];
    let report = run(vec![tried("try", 3, 1, body, vec![])], &files);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(since.elapsed() >= Duration::from_secs(1));
    assert_eq!(*files.reads.borrow(), 2, "no third time once it worked");
    let [caught] = &report.caught[..] else {
        panic!("one Try failed")
    };
    assert_eq!((caught.failed, caught.gave_up), (1, 0));
    assert_eq!(caught.step.as_str(), "read");
    assert_eq!(caught.failure, Failure::File(ReadError::InUse));
    assert_eq!(caught.refused_file.as_deref(), Some("orders.csv"));
    assert_eq!(report.refused_file, None, "the run itself was not refused");
    assert_eq!(report.tables.len(), 1);
}

#[test]
fn the_last_failure_goes_to_the_catch_and_the_run_goes_on() {
    let files = fails(&[ReadError::InUse; 9]);
    let body = vec![
        set("early", "7", "other"),
        read("read", "orders.csv", "orders"),
        set("late", "1", "count"),
    ];
    let catch = vec![set("instead", "0 - 1", "count")];
    let steps = vec![
        set("before", "5", "other"),
        tried("try", 2, 0, body, catch),
        set("then", "[count] * 10 + [other]", "sum"),
    ];
    let report = run(steps, &files);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(*files.reads.borrow(), 2);
    // `other` has the value from before the Try, not the 7 of the failed body.
    assert_eq!(number(&report, "sum"), Some(-5));
    assert_eq!(number(&report, "other"), Some(5));
    assert!(report.outputs.iter().all(|(id, _)| id.as_str() != "orders"));
    let caught = &report.caught[0];
    assert_eq!((caught.failed, caught.gave_up), (2, 1));
    let phases: Vec<_> = report
        .events
        .iter()
        .filter(|event| event.node.as_str() == "try")
        .map(|event| event.phase)
        .collect();
    let (number, total) = (1, 2);
    assert_eq!(
        phases,
        [
            Phase::Started,
            Phase::Attempt { number, total },
            Phase::Attempt { number: 2, total },
            Phase::Selected(Branch::Catch),
            Phase::Completed
        ]
    );
}

#[test]
fn a_loop_passes_over_the_items_that_fail() {
    let split = step(
        "split",
        "text.split",
        json!({"text":literal("Text", json!("a,,b,,,c")),"delimiter":literal("Text", json!(","))}),
        json!({"parts":"parts"}),
    );
    // An empty item divides by 0.
    let body = vec![
        set("work", "[count] + QUOTIENT(1, LEN([item]))", "sum"),
        set("keep", "[sum] + 0", "count"),
    ];
    let steps = vec![
        set("zero", "0", "count"),
        split,
        each(
            "loop",
            "parts",
            "item",
            vec![tried("try", 1, 0, body, vec![])],
        ),
    ];
    let report = run(steps, &Files::default());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(number(&report, "count"), Some(3));
    let caught = &report.caught[0];
    assert_eq!((caught.failed, caught.gave_up), (3, 3));
    assert_eq!(caught.failure, Failure::ZeroDivisor);
    assert_eq!(caught.step.as_str(), "work");
}

#[test]
fn stop_a_missing_permission_and_a_business_reason_go_through() {
    let stop = StopSignal::default();
    let files = Files {
        fail: vec![ReadError::InUse; 9],
        stop: Some(stop),
        ..Files::default()
    };
    let body = || vec![read("read", "orders.csv", "orders")];
    let report = run(vec![tried("try", 5, 60, body(), vec![])], &files);
    assert_eq!(report.terminal, Terminal::Stopped);
    assert_eq!(*files.reads.borrow(), 1);

    let files = fails(&[ReadError::Denied; 9]);
    let report = run(vec![tried("try", 5, 0, body(), vec![])], &files);
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::File(ReadError::Denied))
    );
    assert_eq!(*files.reads.borrow(), 1);
    assert_eq!(report.rejected_node.unwrap().as_str(), "read");

    // A failure in the catch ends the run and names that step.
    let files = fails(&[ReadError::InUse; 9]);
    let catch = vec![set("worse", "QUOTIENT(1, 0)", "count")];
    let report = run(vec![tried("try", 1, 0, body(), catch)], &files);
    assert_eq!(report.terminal, Terminal::Failed(Failure::ZeroDivisor));
    assert_eq!(report.rejected_node.unwrap().as_str(), "worse");
    assert_eq!(report.caught.len(), 1);
}

#[test]
fn a_question_is_not_asked_again_by_itself() {
    let mut ask = step(
        "ask",
        "system.confirm",
        json!({"message":literal("Text", json!("Go on?")),"timeout":literal("Duration", json!(1000))}),
        json!({"approved":"yes"}),
    );
    ask["version"] = json!(2);
    let inside = json!({"id":"if","kind":"if","version":2,
        "condition":literal("Boolean", json!(true)),"then":[ask],"else":[]});
    let steps = |attempts| vec![tried("try", attempts, 0, vec![inside.clone()], vec![])];
    let report = run(steps(2), &Files::default());
    assert_eq!(report.terminal, Terminal::Rejected(Failure::NotRepeatable));
    assert_eq!(report.rejected_node.unwrap().as_str(), "ask");
    // Once is no repetition. Here nobody can be asked.
    let report = run(steps(1), &Files::default());
    assert_ne!(report.terminal, Terminal::Rejected(Failure::NotRepeatable));
}

#[test]
fn what_only_one_way_makes_is_not_known_after_it() {
    let steps = vec![
        tried("try", 1, 0, vec![set("one", "1", "count")], vec![]),
        set("then", "[count] + 1", "other"),
    ];
    assert!(!matches!(
        decode_for_run(&workflow(steps)),
        Ok(OpenedWorkflow::Editable(_))
    ));
    // What the body makes is not known in the catch.
    let catch = vec![set("two", "[count] + 1", "count")];
    let steps = vec![tried("try", 1, 0, vec![set("one", "1", "count")], catch)];
    assert!(!matches!(
        decode_for_run(&workflow(steps)),
        Ok(OpenedWorkflow::Editable(_))
    ));
}

#[test]
fn a_run_up_to_a_step_inside_shows_how_that_step_ends() {
    let body = vec![read("read", "orders.csv", "orders")];
    let catch = vec![set("instead", "1", "count")];
    let wire = workflow(vec![tried("try", 5, 0, body, catch)]);
    let key = run_key(&wire);
    let files = fails(&[ReadError::InUse; 9]);
    let stop = StopSignal::default();
    let inputs = HashMap::new();
    let run = |until: &str| {
        let request = Request {
            workflow: &wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &inputs,
            control: &stop.control(),
            deadline: lensweft_wait::Deadline::after(Duration::from_secs(20)).unwrap(),
        };
        let host = Host {
            files: &files,
            ..Host::default()
        };
        run_up_to(request, host, &id(until), &|_| {})
    };
    let read = run("read");
    assert_eq!(
        read.report.terminal,
        Terminal::Failed(Failure::File(ReadError::InUse))
    );
    assert_eq!(*files.reads.borrow(), 1);
    // Nothing failed on the way to the catch, so the run did not come there.
    let instead = run("instead");
    assert_eq!(instead.report.terminal, Terminal::Succeeded);
    assert!(!instead.reached && read.rounds.is_empty());
    assert!(instead.report.outputs.is_empty());
}

#[test]
fn the_size_of_the_whole_run_is_never_passed_over() {
    let split = step(
        "split",
        "text.split",
        json!({"text":literal("Text", json!("a".to_owned() + &",a".repeat(39))),
            "delimiter":literal("Text", json!(","))}),
        json!({"parts":"parts"}),
    );
    // 40 times 4,000 bytes. Each text alone is short enough.
    let body = vec![set("grow", "REPT([item], 4000)", "words")];
    let inner = tried("try", 3, 0, body, vec![]);
    let steps = vec![split, each("loop", "parts", "item", vec![inner])];
    let report = run(steps, &Files::default());
    assert_eq!(report.terminal, Terminal::Failed(Failure::Limit));
    assert!(report.caught.is_empty());
}

#[test]
fn a_file_outside_of_the_chosen_folder_is_not_passed_over() {
    let files = fails(&[ReadError::OutsideFolder; 9]);
    let body = vec![read("read", "orders.csv", "orders")];
    let report = run(vec![tried("try", 5, 0, body, vec![])], &files);
    let failure = Failure::File(ReadError::OutsideFolder);
    assert_eq!(report.terminal, Terminal::Failed(failure));
    assert_eq!(*files.reads.borrow(), 1);
}

#[test]
fn a_business_exception_ends_the_run_also_without_a_good_reason() {
    for (code, failure) in [
        ("PROBE", Failure::BusinessException),
        (" ", Failure::InvalidBinding),
    ] {
        let raise = step(
            "raise",
            "queue.raise_business",
            json!({"code":{"kind":"variable","id":"words"}}),
            json!({}),
        );
        let make = set("make", &format!("\"{code}\" & \"\""), "words");
        let steps = vec![
            make,
            tried(
                "outer",
                1,
                0,
                vec![tried("try", 1, 0, vec![raise], vec![])],
                vec![],
            ),
            set("then", "1", "count"),
        ];
        let report = run(steps, &Files::default());
        assert_eq!(report.terminal, Terminal::Failed(failure));
        assert!(report.caught.is_empty());
    }
}

fn jump(kind: &str) -> Json {
    json!({"id":"jump","kind":kind,"version":1})
}

#[test]
fn a_jump_in_the_body_never_retries_and_a_stopping_catch_does_not_require_outputs() {
    let body = vec![set("make", "7", "count")];
    let caught = vec![jump("stop")];
    let after = set("after", "[count] + 1", "sum");
    let report = run(
        vec![tried("try", 2, 0, body, caught), after],
        &Files::default(),
    );
    assert_eq!(number(&report, "sum"), Some(8));

    let stop = StopSignal::default();
    let content = workflow(vec![
        tried(
            "try",
            3,
            0,
            vec![set("before", "1", "count"), jump("stop")],
            vec![set("catch", "2", "count")],
        ),
        set("late", "3", "sum"),
    ]);
    let request = Run {
        wire: &content,
        columns: &[],
        files: &NoFiles,
        stop: &stop,
        inputs: HashMap::new(),
    };
    let report = request.report();
    assert_eq!(report.terminal, Terminal::WorkflowStopped);
    assert!(report.caught.is_empty() && report.outputs.is_empty());
    let started: Vec<_> = report
        .events
        .iter()
        .filter(|e| e.phase == Phase::Started)
        .map(|e| e.node.as_str())
        .collect();
    assert_eq!(started, ["try", "before", "jump"]);
    assert_eq!(stop.control().check(), Ok(()));
    let interrupted = request.watched(&|update| {
        if update.event.node.as_str() == "jump" && update.event.phase == Phase::Completed {
            stop.stop();
        }
    });
    assert_eq!(interrupted.terminal, Terminal::Stopped);
}

#[test]
fn catch_can_continue_or_break_after_rollback() {
    for (kind, rounds) in [("continue", 3), ("break", 1)] {
        let split = step(
            "split",
            "text.split",
            json!({"text":literal("Text",json!("a,b,c")),"delimiter":literal("Text",json!(","))}),
            json!({"parts":"parts"}),
        );
        let body = vec![
            set("change", "9", "count"),
            read("bad", "orders.csv", "orders"),
        ];
        let catch = vec![
            set("plus", "[count] + 1", "other"),
            set("save", "[other] + 0", "count"),
            jump(kind),
        ];
        let repeat = vec![tried("try", 2, 0, body, catch), set("late", "7", "count")];
        let files = fails(&[ReadError::InUse; 6]);
        let report = run(
            vec![
                split,
                set("zero", "0", "count"),
                each("loop", "parts", "item", repeat),
            ],
            &files,
        );
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(number(&report, "count"), Some(rounds));
        assert_eq!(*files.reads.borrow() as i64, 2 * rounds);
        assert!(!report.events.iter().any(|e| e.node.as_str() == "late"));
    }
}

#[test]
fn even_a_file_after_stop_needs_its_grant() {
    let content = workflow(vec![jump("stop"), read("read", "orders.csv", "orders")]);
    let report = Run {
        wire: &content,
        columns: &[],
        files: &NoFiles,
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    assert_eq!(
        report.terminal,
        Terminal::Rejected(Failure::File(ReadError::Denied))
    );
    assert!(report.events.is_empty());
}

#[test]
fn a_loop_jump_closes_if_and_try_before_the_next_step_starts() {
    for kind in ["break", "continue"] {
        for catch in [false, true] {
            let split = step(
                "split",
                "text.split",
                json!({"text":literal("Text",json!("one")),"delimiter":literal("Text",json!(","))}),
                json!({"parts":"parts"}),
            );
            let branch = json!({"id":"choose","kind":"if","version":2,
                "condition":literal("Boolean",json!(true)),"then":[jump(kind)],"else":[]});
            let attempt = if catch {
                tried(
                    "try",
                    1,
                    0,
                    vec![read("bad", "orders.csv", "orders")],
                    vec![branch],
                )
            } else {
                tried("try", 1, 0, vec![branch], vec![])
            };
            let report = run(
                vec![
                    split,
                    each("loop", "parts", "item", vec![attempt]),
                    set("after", "1", "count"),
                ],
                &fails(&[ReadError::InUse]),
            );
            assert_eq!(report.terminal, Terminal::Succeeded);
            let done: Vec<_> = report
                .events
                .iter()
                .take_while(|event| event.node.as_str() != "after")
                .filter(|event| event.phase == Phase::Completed)
                .map(|event| event.node.as_str())
                .collect();
            assert_eq!(done, ["split", "jump", "choose", "try", "loop"]);
            assert_eq!(number(&report, "count"), Some(1));
        }
    }
}
