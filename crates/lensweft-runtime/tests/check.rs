//! `check` tells everything that a run would refuse before its first step.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::workflow::{column_identity::saved::decode_for_run, OpenedWorkflow};
use lensweft_runtime::runtime_v1::*;
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{collections::HashMap, time::Duration};
use tables::*;

const VARIABLES: [(&str, &str, &str); 7] = [
    ("flag", "Boolean", "input"),
    ("path", "FilePath", "input"),
    ("asked", "Text", "input"),
    ("orders", "DataTable", "local"),
    ("some", "DataTable", "output"),
    ("word", "Text", "local"),
    ("yes", "Boolean", "local"),
];

fn found(body: Vec<Json>, columns: &Columns) -> Vec<(Option<String>, Failure, Option<String>)> {
    let wire = wire(&VARIABLES, body);
    let Ok(OpenedWorkflow::Editable(draft)) = decode_for_run(&wire) else {
        panic!("the test workflow must open")
    };
    let name = |id: Option<lensweft_editor::Id>| id.map(|id| id.as_str().to_owned());
    let findings = check(draft.editor().document(), columns, false);
    let findings = findings.into_iter();
    findings
        .map(|one| (name(one.node), one.failure, name(one.variable)))
        .collect()
}

fn at(node: &str, failure: Failure) -> (Option<String>, Failure, Option<String>) {
    (Some(node.into()), failure, None)
}

/// What a run says first, with the input given and no file granted.
fn first(body: Vec<Json>) -> (Terminal, Option<String>) {
    let report = Run {
        wire: &wire(&VARIABLES, body),
        columns: &[],
        files: &NoFiles,
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    let node = report.rejected_node.map(|id| id.as_str().to_owned());
    (report.terminal, node)
}

/// Its columns are saved without a name, so nobody knows them after reopening.
fn unnamed(node: &str) -> Json {
    filter(node, "orders", &[("word", "eq", "a")], "some")
}

fn wait(node: &str, hours: u64) -> Json {
    let mut wait = step(
        node,
        "system.wait",
        json!({"duration":literal("Duration", json!(hours * 3_600_000))}),
        json!({}),
    );
    wait["version"] = json!(2);
    wait
}

fn notify(node: &str) -> Json {
    let text = |text: &str| literal("Text", json!(text));
    step(
        node,
        "system.notify",
        json!({"title":text("a"),"message":text("b")}),
        json!({}),
    )
}

#[test]
fn a_workflow_that_only_waits_for_its_answers_has_no_finding() {
    let body = vec![read_from("read", "csv.read", from("path"), "orders")];
    assert_eq!(found(body, &[]), []);
    assert_eq!(found(vec![], &[]), []);
}

#[test]
fn every_step_is_looked_at_and_not_only_the_first() {
    let branch = json!({"id":"if","kind":"if","version":2,
        "condition":literal("Boolean", json!(true)),
        "then":[notify("told")],"else":[unnamed("in-else")]});
    let body = vec![
        read("read", "orders.csv", "orders"),
        unnamed("one"),
        branch,
        unnamed("two"),
    ];
    assert_eq!(
        found(body.clone(), &[]),
        [
            at("one", Failure::UnknownColumn),
            at("told", Failure::UnsupportedAction),
            at("in-else", Failure::UnknownColumn),
            at("two", Failure::UnknownColumn),
        ]
    );
    // The first one is what the run says.
    let refused = Terminal::Rejected(Failure::UnknownColumn);
    assert_eq!(first(body.clone()), (refused, Some("one".into())));
    // With the names of the columns only the step without support is left.
    let columns = [(column("orders", "word"), "word".to_owned())];
    let left = found(body, &columns);
    assert_eq!(left, [at("told", Failure::UnsupportedAction)]);
}

#[test]
fn a_step_that_only_needs_what_a_refused_one_gives_is_not_named() {
    let path = literal("FilePath", json!("orders.xlsx"));
    let mut read = read_from("read", "excel.read_file", path, "orders");
    read["inputs"]["sheet"] = literal("Text", json!("Orders"));
    read["inputs"]["range"] = literal("Text", json!("everything"));
    let columns = [(column("orders", "word"), "word".to_owned())];
    let found = found(vec![read, unnamed("next")], &columns);
    assert_eq!(found, [at("read", Failure::UnsupportedOption("range"))]);
}

#[test]
fn a_question_that_would_be_asked_again_and_the_waits_are_told_too() {
    let mut ask = step(
        "ask",
        "system.confirm",
        json!({"message":literal("Text", json!("Go on?")),"timeout":literal("Duration", json!(1000))}),
        json!({"approved":"yes"}),
    );
    ask["version"] = json!(2);
    let tried = json!({"id":"try","kind":"try","version":1,"attempts":2,"wait_seconds":0,
        "body":[ask],"catch":[]});
    let body = vec![tried, wait("half", 13), wait("rest", 13)];
    assert_eq!(
        found(body, &[]),
        [
            at("ask", Failure::NotRepeatable),
            at("ask", Failure::NoPerson),
            at("rest", Failure::WaitsTooLong),
        ]
    );
}

#[test]
fn a_stop_skips_only_unreachable_waits_in_check_and_run() {
    let stop = json!({"id":"finish","kind":"stop","version":1});
    let day = wait("day", 24);
    assert_eq!(found(vec![stop.clone(), day.clone()], &[]), []);
    assert_eq!(
        found(vec![day.clone(), stop.clone()], &[]),
        [at("day", Failure::WaitsTooLong)]
    );
    assert_eq!(
        found(vec![stop.clone(), notify("later")], &[]),
        [at("later", Failure::UnsupportedAction)]
    );
    let call = json!({"id":"call","kind":"call","version":1,"subflow":"child",
        "inputs":{},"outputs":{}});
    let mut doc: Json = serde_json::from_slice(&wire(&[], vec![call, day])).unwrap();
    doc["subflows"] = json!([{"id":"child","name":"Child","layout":{"positions":{}},
        "variables":[],"body":[stop]}]);
    let bytes = serde_json::to_vec(&doc).unwrap();
    let key = run_key(&bytes);
    let report = run_with_waits(
        Request {
            workflow: &bytes,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &HashMap::new(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        },
        Host::default(),
        &|_| {},
    );
    assert_eq!(report.terminal, Terminal::WorkflowStopped);
    assert_eq!(report.events.last().unwrap().node, id("finish"));
}

#[test]
fn a_wait_after_a_branch_counts_only_paths_that_can_reach_it() {
    let stop = json!({"id":"finish","kind":"stop","version":1});
    let other = json!({"id":"other","kind":"stop","version":1});
    let choice = |condition: Json, otherwise: Json| {
        json!({"id":"branch","kind":"if","version":2,
        "condition":condition,"then":[stop],"else":otherwise})
    };
    let attempt = |catch: Json| {
        json!({"id":"try","kind":"try","version":1,
        "attempts":1,"wait_seconds":0,"body":[stop],"catch":catch})
    };
    for node in [
        choice(literal("Boolean", json!(true)), json!([])),
        choice(from("flag"), json!([other])),
        attempt(json!([other])),
    ] {
        assert_eq!(found(vec![node, wait("day", 24)], &[]), []);
    }
    for node in [
        choice(literal("Boolean", json!(false)), json!([])),
        choice(from("flag"), json!([])),
        attempt(json!([])),
    ] {
        assert_eq!(
            found(vec![node, wait("day", 24)], &[]),
            [at("day", Failure::WaitsTooLong)]
        );
    }
    let branch = choice(from("flag"), json!([wait("half", 12)]));
    assert_eq!(
        found(vec![branch, wait("rest", 12)], &[]),
        [at("rest", Failure::WaitsTooLong)]
    );
    let rows = each("each", "orders", "word", vec![stop]);
    assert_eq!(
        found(
            vec![read("read", "orders.csv", "orders"), rows, wait("day", 24)],
            &[]
        ),
        [at("day", Failure::WaitsTooLong)]
    );
}

#[test]
fn fixed_waits_follow_literal_conditions_inside_tries_and_calls() {
    let stop = |id: &str| json!({"kind":"stop","version":1,"id":id});
    let attempt = |id: &str, step: Json, catch: Json| {
        json!({"kind":"try","version":1,
        "id":id,"attempts":1,"wait_seconds":0,"body":[step],"catch":[catch]})
    };
    for take in [true, false] {
        let choice = json!({"kind":"if","version":2,"id":"choice",
            "condition":literal("Boolean",json!(take)),"then":[stop("done")],"else":[]});
        let inner = attempt("inner", choice, stop("caught"));
        let expected = if take {
            vec![]
        } else {
            vec![at("day", Failure::WaitsTooLong)]
        };
        assert_eq!(found(vec![inner.clone(), wait("day", 24)], &[]), expected);
        let call = json!({"kind":"call","version":1,"id":"visit","subflow":"child",
            "inputs":{},"outputs":{}});
        let outer = attempt("outer", call, stop("failed"));
        let mut doc: Json =
            serde_json::from_slice(&wire(&[], vec![outer, wait("day", 24)])).unwrap();
        doc["subflows"] = json!([{"id":"child","name":"Child","layout":{"positions":{}},
            "variables":[],"body":[inner]}]);
        let bytes = serde_json::to_vec(&doc).unwrap();
        let Ok(OpenedWorkflow::Editable(draft)) = decode_for_run(&bytes) else {
            panic!("editable workflow")
        };
        let issues = check(draft.editor().document(), &[], false);
        let got: Vec<_> = issues
            .into_iter()
            .map(|issue| {
                (
                    issue.node.map(|node| node.as_str().to_owned()),
                    issue.failure,
                    None,
                )
            })
            .collect();
        assert_eq!(got, expected);
    }
}

#[test]
fn a_workflow_with_too_many_steps_is_told_as_a_whole() {
    let body = (0..300).map(|n| notify(&format!("n{n}"))).collect();
    let found = found(body, &[]);
    assert_eq!(found.last(), Some(&(None, Failure::Limit, None)));
    assert_eq!(found[0], at("n0", Failure::UnsupportedAction));
}

#[test]
fn a_call_is_looked_at_with_the_steps_of_its_subflow() {
    let subflow = json!({"id":"inner","name":"Inner","layout":{"positions":{}},
        "variables":[{"id":"file","name":"file","type":"FilePath","scope":"input"},
            {"id":"rows","name":"rows","type":"DataTable","scope":"output"}],
        "body":[read_from("read", "csv.read", from("file"), "rows"), notify("told")]});
    let call = |node: &str, inputs: Json| {
        json!({"id":node,"kind":"call","version":1,"subflow":"inner",
            "inputs":inputs,"outputs":{"rows":"orders"}})
    };
    let body = vec![
        call("one", json!({"file":from("path")})),
        call("two", json!({})),
    ];
    let mut wire: Json = serde_json::from_slice(&wire(&VARIABLES, body)).unwrap();
    wire["subflows"] = json!([subflow]);
    let wire = serde_json::to_vec(&wire).unwrap();
    let Ok(OpenedWorkflow::Editable(draft)) = decode_for_run(&wire) else {
        panic!("the test workflow must open")
    };
    let findings = check(draft.editor().document(), &[], false).into_iter();
    let findings = findings.map(|one| (one.node, one.failure, one.variable));
    let id = |name: &str| Some(lensweft_editor::Id::new(name).unwrap());
    // What is wrong in the subflow is told once, however often it is called.
    assert_eq!(
        findings.collect::<Vec<_>>(),
        [
            (id("told"), Failure::UnsupportedAction, None),
            (id("two"), Failure::MissingValue, id("file")),
        ]
    );
}
