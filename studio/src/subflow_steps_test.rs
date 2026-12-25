//! Two steps call one subflow. What went wrong in the second call is not said of
//! the first one.
use super::*;
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_runtime::runtime_v1::{Failure, Request, Terminal, run};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{Value as Wire, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

fn text(value: &str) -> Wire {
    json!({"kind":"literal","value":{"type":"Text","value":value}})
}

fn log(id: &str) -> Wire {
    json!({"id":id,"kind":"action","action":"system.log","version":1,
        "inputs":{"message":text(id)},"outputs":{}})
}

fn call(id: &str, subflow: &str, find: Wire) -> Wire {
    json!({"id":id,"kind":"call","version":1,"subflow":subflow,
        "inputs":{format!("{subflow}_find"):find},"outputs":{}})
}

fn attempt(id: &str, body: Wire, catch: Wire) -> Wire {
    json!({"id":id,"kind":"try","version":1,"attempts":1,"wait_seconds":0,
        "body":body,"catch":catch})
}

/// Nothing to find makes the step of the subflow fail.
fn subflow(id: &str, wrap: impl FnOnce(Wire) -> Wire) -> Wire {
    let find = format!("{id}_find");
    let step = json!({"id":format!("{id}_replace"),"kind":"action","action":"text.replace",
        "version":1,"inputs":{"text":text("a/b"),"from":{"kind":"variable","id":find},"to":text("-")},
        "outputs":{"text":format!("{id}_out")}});
    json!({"id":id,"name":id,"layout":{"positions":{}},
        "variables":[
            {"id":find,"name":"Find","type":"Text","scope":"input"},
            {"id":format!("{id}_out"),"name":"Out","type":"Text","scope":"local"}],
        "body":[log(&format!("{id}_log")), wrap(step)]})
}

fn draft(body: Wire) -> (Vec<u8>, Draft) {
    let wire = json!({
        "schema_version":1,"workflow_id":"main","name":"Main","revision":0,
        "variables":[{"id":"word","name":"Word","type":"Text","scope":"input"}],
        "resources":[],"layout":{"positions":{}},"body":body,
        "subflows":[
            subflow("part", |step| step),
            subflow("soft", |step| attempt("inner_try", json!([step]), json!([]))),
        ],
    });
    let wire = serde_json::to_vec(&wire).unwrap();
    let flow = match decode(&wire).unwrap() {
        OpenedWorkflow::Editable(flow) => flow,
        OpenedWorkflow::ReadOnly(one) => panic!("{:?}", one.reason()),
    };
    (wire, Draft::new(flow))
}

fn told(body: Wire) -> RunReport {
    ran(body).1
}

fn ran(body: Wire) -> (Draft, RunReport) {
    let (wire, draft) = draft(body);
    let document = draft.document();
    let report = run(Request {
        workflow: &wire,
        workflow_id: document.id(),
        revision: document.revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 1,
        inputs: &Default::default(),
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    });
    let report = seen(&draft, report);
    let own = |event: &lensweft_runtime::runtime_v1::Event| draft.node(&event.node).is_some();
    assert!(report.events.iter().all(own));
    (draft, report)
}

fn logged(report: &RunReport) -> Vec<&str> {
    let entries = report.log.entries.iter();
    entries.map(|entry| entry.node.as_str()).collect()
}

#[test]
fn a_failure_and_the_log_belong_to_the_call_that_ran() {
    let report = told(json!([
        call("one", "part", text("a")),
        attempt(
            "outer",
            json!([call("two", "part", text(""))]),
            json!([log("own")])
        ),
        call("three", "part", text("b")),
    ]));
    assert_eq!(report.terminal, Terminal::Succeeded);
    let [caught] = &report.caught[..] else {
        panic!("one Try went on")
    };
    assert_eq!(
        (caught.node.as_str(), caught.step.as_str()),
        ("outer", "two")
    );
    assert_eq!(caught.failure, Failure::EmptyPattern);
    assert_eq!(logged(&report), ["one", "two", "own", "three"]);
}

/// The engine names no step for such a failure. Results still say which call it
/// was.
#[gpui::test]
fn the_call_that_failed_is_marked(app: &mut gpui::TestAppContext) {
    let (draft, report) = ran(json!([
        call("one", "part", text("a")),
        call("two", "part", text("")),
    ]));
    assert_eq!(report.terminal, Terminal::Failed(Failure::EmptyPattern));
    assert_eq!(logged(&report), ["one", "two"]);
    let summary = app
        .update(|c| in_memory_run::run_summary::Summary::capture(&draft, &report, Locale::En, c));
    assert_eq!(summary.failed_step(), Some(&Id::new("two").unwrap()));
}

#[test]
fn a_try_inside_a_subflow_is_told_of_the_call_where_it_went_on() {
    let report = told(json!([
        call("one", "soft", text("a")),
        call("two", "soft", text("")),
        call("three", "soft", text("a")),
    ]));
    assert_eq!(report.terminal, Terminal::Succeeded);
    let caught = report.caught.iter();
    let caught: Vec<_> = caught
        .map(|one| (one.node.as_str(), one.step.as_str()))
        .collect();
    assert_eq!(caught, [("two", "two")]);
}

/// The user is asked for an answer that only a call needs.
#[test]
fn what_a_call_gives_is_read_by_the_workflow() {
    let word = json!({"kind":"variable","id":"word"});
    let (_, draft) = draft(json!([call("one", "part", word)]));
    let read = in_memory_run::referenced(draft.document().body());
    assert_eq!(read, [Id::new("word").unwrap()].into());
}
