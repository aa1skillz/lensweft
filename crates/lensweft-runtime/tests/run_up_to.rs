//! A run that ends after one step does exactly what the whole run does up to
//! there, and asks for nothing that only a later step needs.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{collections::HashMap, time::Duration};
use tables::{each, from, id, literal, output, read, run_key, step, wire, Run};
use typed::{rule, typed, typed_filter, typed_sort};

/// Grants every file but `private.csv`.
struct Files;

impl FileHost for Files {
    fn grants(&self, _: &RunKey, claim: FileClaim<'_>) -> bool {
        claim.path != Some("private.csv")
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok(b"word,id\na,1\nb,2\na,3\n".to_vec())
    }
}

fn partial(wire: &[u8], inputs: Vec<(&str, Value)>, stop: &StopSignal, until: &str) -> PartialRun {
    let key = run_key(wire);
    let inputs: HashMap<_, _> = inputs.into_iter().map(|(k, v)| (id(k), v)).collect();
    run_up_to(
        Request {
            workflow: wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &inputs,
            control: &stop.control(),
            deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
        },
        Host {
            columns: &[],
            files: &Files,
            ..Host::default()
        },
        &id(until),
        &|_| {},
    )
}

fn up_to(wire: &[u8], inputs: Vec<(&str, Value)>, until: &str) -> PartialRun {
    partial(wire, inputs, &StopSignal::default(), until)
}

fn whole(wire: &[u8], inputs: Vec<(&str, Value)>) -> RunReport {
    Run {
        wire,
        columns: &[],
        files: &Files,
        stop: &StopSignal::default(),
        inputs: inputs.into_iter().map(|(k, v)| (id(k), v)).collect(),
    }
    .report()
}

fn events(events: &[Event]) -> Vec<(String, Phase)> {
    let events = events.iter();
    events
        .map(|e| (e.node.as_str().to_owned(), e.phase))
        .collect()
}

fn given(report: &RunReport) -> Vec<&str> {
    report.outputs.iter().map(|(id, _)| id.as_str()).collect()
}

fn text(name: &str, value: Json, to: &str) -> Json {
    let mut set = step(
        name,
        "var.set",
        json!({ "value": value }),
        json!({"value":to}),
    );
    set["version"] = json!(2);
    set
}

fn keep(name: &str, table: &str, word: &str, to: &str) -> Json {
    let rules = [rule(
        table,
        "word",
        &typed::text(false),
        "eq",
        &[typed(word)],
    )];
    typed_filter(name, table, ["all", "keep"], &rules, to)
}

fn sort(name: &str, table: &str, column: &str, to: &str) -> Json {
    typed_sort(name, table, &[(column, "desc", typed::text(false))], to)
}

fn split(name: &str, value: &str, to: &str) -> Json {
    let inputs =
        json!({"text":literal("Text", json!(value)),"delimiter":literal("Text", json!("|"))});
    step(name, "text.split", inputs, json!({"parts":to}))
}

fn choose(name: &str, condition: Json, then: Vec<Json>, other: Vec<Json>) -> Json {
    json!({"id":name,"kind":"if","version":2,"condition":condition,"then":then,"else":other})
}

const VARIABLES: [(&str, &str, &str); 12] = [
    ("raw", "DataTable", "local"),
    ("some", "DataTable", "local"),
    ("more", "DataTable", "local"),
    ("out", "DataTable", "output"),
    ("parts", "List", "local"),
    ("item", "Text", "local"),
    ("small", "Text", "local"),
    ("word", "Text", "local"),
    ("late", "Text", "output"),
    ("early", "Text", "output"),
    ("flag", "Boolean", "input"),
    ("asked", "Text", "input"),
];

fn nested() -> Vec<u8> {
    let inner = vec![
        text("in-1", from("small"), "word"),
        keep("in-2", "some", "b", "more"),
    ];
    let taken = vec![
        text("then-1", from("item"), "word"),
        each("inner", "parts", "small", inner),
        text("then-2", from("item"), "word"),
    ];
    let body = vec![
        keep("round", "raw", "a", "some"),
        choose(
            "if",
            literal("Boolean", json!(true)),
            taken,
            vec![text("else-1", from("item"), "word")],
        ),
        sort("last", "some", "id", "more"),
    ];
    wire(
        &VARIABLES,
        vec![
            read("read", "a.csv", "raw"),
            text("early", literal("Text", json!("e")), "early"),
            split("split", "x|y|z", "parts"),
            each("outer", "parts", "item", body),
            sort("sort", "raw", "id", "out"),
            text("late", literal("Text", json!("l")), "late"),
        ],
    )
}

/// Every step once as the last one: the events are those of the whole run up to
/// the first time it completes the step, one by one.
#[test]
fn a_run_up_to_a_step_is_the_start_of_the_whole_run() {
    let wire = nested();
    let all = whole(&wire, vec![]);
    assert_eq!(all.terminal, Terminal::Succeeded);
    let all = events(&all.events);
    let steps = [
        "read", "early", "split", "outer", "round", "if", "then-1", "inner", "in-1", "in-2",
        "then-2", "last", "sort", "late",
    ];
    for until in steps {
        let run = up_to(&wire, vec![], until);
        assert_eq!(run.report.terminal, Terminal::Succeeded, "{until}");
        assert!(run.reached, "{until}");
        let end = (until.to_owned(), Phase::Completed);
        let end = all.iter().position(|event| *event == end).unwrap();
        assert_eq!(events(&run.report.events), all[..=end], "{until}");
    }
}

#[test]
fn the_result_of_the_step_is_given_beside_the_outputs_so_far() {
    let wire = nested();
    for (until, expected) in [
        ("read", vec!["raw"]),
        ("early", vec!["early"]),
        ("split", vec!["parts", "early"]),
        ("in-2", vec!["more", "early"]),
        ("outer", vec!["early"]),
        ("sort", vec!["out", "early"]),
        ("late", vec!["out", "late", "early"]),
    ] {
        assert_eq!(given(&up_to(&wire, vec![], until).report), expected);
    }
    // The first round of both loops, not the last.
    let run = up_to(&wire, vec![], "in-1");
    let word = run
        .report
        .outputs
        .iter()
        .find(|(name, _)| *name == id("word"));
    assert!(matches!(word, Some((_, Value::Text(word))) if word == "x"));
    // The whole table, and its size.
    let run = up_to(&wire, vec![], "round");
    assert_eq!(output(&run.report, "some"), ["word|id", "a|1", "a|3"]);
    let last = run.report.tables.last().unwrap();
    assert_eq!((last.rows, &last.source_rows[..]), (2, &[3][..]));
}

#[test]
fn nothing_after_the_step_is_needed_or_checked() {
    let wire = wire(
        &VARIABLES,
        vec![
            read("read", "a.csv", "raw"),
            text("asks", from("asked"), "early"),
            read("private", "private.csv", "some"),
            sort("sort", "some", "nothing", "out"),
        ],
    );
    let asked = || vec![("asked", Value::Text("yes".into()))];
    let run = up_to(&wire, vec![], "read");
    assert_eq!(run.report.terminal, Terminal::Succeeded);
    assert_eq!(output(&run.report, "raw").len(), 4);
    // An answer that this run does not use is refused, as in every run.
    let run = up_to(&wire, asked(), "read");
    let unused = Terminal::Rejected(Failure::InvalidBinding);
    assert_eq!((run.report.terminal, run.reached), (unused, false));

    let run = up_to(&wire, vec![], "asks");
    let missing = Terminal::Rejected(Failure::MissingValue);
    assert_eq!((run.report.terminal, run.reached), (missing, false));
    assert!(up_to(&wire, asked(), "asks").reached);

    // The files up to the step keep their rule, before anything runs.
    for until in ["private", "sort"] {
        let run = up_to(&wire, asked(), until);
        let denied = Terminal::Rejected(Failure::File(ReadError::Denied));
        assert_eq!((run.report.terminal, run.reached), (denied, false));
        assert_eq!(run.report.rejected_node, Some(id("private")));
        assert!(run.report.events.is_empty());
    }
}

#[test]
fn a_step_on_the_way_not_taken_is_not_reached() {
    let wire = wire(
        &VARIABLES,
        vec![
            text("before", literal("Text", json!("old")), "word"),
            choose(
                "if",
                from("flag"),
                vec![text("yes", from("asked"), "word")],
                vec![text("no", literal("Text", json!("n")), "word")],
            ),
            text("after", literal("Text", json!("x")), "late"),
        ],
    );
    let flag = |value| ("flag", Value::Boolean(value));
    let run = up_to(
        &wire,
        vec![flag(false), ("asked", Value::Text("y".into()))],
        "yes",
    );
    assert_eq!(
        (run.report.terminal, run.reached),
        (Terminal::Succeeded, false)
    );
    // The old text of the same variable is not the result of the step.
    assert!(run.report.outputs.is_empty());
    let (last, phase) = events(&run.report.events).pop().unwrap();
    assert_eq!(
        (&*last, phase),
        ("if", Phase::Selected(lensweft_editor::Branch::Else))
    );

    // The other arm needs no answer.
    let run = up_to(&wire, vec![flag(false)], "no");
    assert!(run.reached);
    assert_eq!(given(&run.report), ["word"]);
}

#[test]
fn a_stopped_run_and_an_unknown_step_give_nothing() {
    let wire = nested();
    let stop = StopSignal::default();
    stop.stop();
    let run = partial(&wire, vec![], &stop, "round");
    assert_eq!(
        (run.report.terminal, run.reached),
        (Terminal::Stopped, false)
    );
    assert!(run.report.outputs.is_empty());

    let run = up_to(&wire, vec![], "nowhere");
    let unknown = Terminal::Rejected(Failure::StaleRevision);
    assert_eq!((run.report.terminal, run.reached), (unknown, false));
    assert!(run.report.events.is_empty());
}
