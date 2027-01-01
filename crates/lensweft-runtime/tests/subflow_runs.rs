//! A subflow runs once for each call, with only what the call gives it, and
//! reads only the files that were confirmed for that call.
#![cfg(any(target_os = "linux", windows))]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/folder.rs"]
mod folder;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use folder::{pick, Folder};
use lensweft_editor::{
    formula::Formula,
    workflow::{column_identity::saved::decode_for_run, decode, OpenedWorkflow},
    Id, Scalar,
};
use lensweft_runtime::{file_grants::FileGrants, runtime_v1::*, ReadError};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    time::{Duration, Instant},
};
use tables::*;

/// Every file has one order, and its path as the name of the customer.
#[derive(Default)]
struct Files {
    fail: Cell<usize>,
    seen: RefCell<Vec<(Vec<String>, String)>>,
    content: Option<Vec<u8>>,
}

impl FileHost for Files {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(
        &self,
        read: FileRead<'_>,
        _: usize,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        let calls = read.calls.iter().map(|id| id.as_str().to_owned());
        let place = (calls.collect(), read.path.to_owned());
        self.seen.borrow_mut().push(place);
        if self.fail.get() > 0 {
            self.fail.set(self.fail.get() - 1);
            return Err(ReadError::InUse);
        }
        Ok(self
            .content
            .clone()
            .unwrap_or_else(|| format!("Customer\n{}\n", read.path).into_bytes()))
    }
}

fn call(node: &str, subflow: &str, inputs: Json, outputs: Json) -> Json {
    json!({"id":node,"kind":"call","version":1,"subflow":subflow,
        "inputs":inputs,"outputs":outputs})
}

fn subflow(name: &str, variables: &[(&str, &str, &str)], body: Json) -> Json {
    let variables: Vec<_> = variables
        .iter()
        .map(|(id, ty, scope)| json!({"id":id,"name":id,"type":ty,"scope":scope}))
        .collect();
    json!({"id":name,"name":name,"variables":variables,"layout":{"positions":{}},"body":body})
}

fn flow(subflows: Json, variables: &[(&str, &str, &str)], body: Vec<Json>) -> Vec<u8> {
    let mut document: Json = serde_json::from_slice(&wire(variables, body)).unwrap();
    document["subflows"] = subflows;
    serde_json::to_vec(&document).unwrap()
}

/// A step that gives `to` the value of a formula over Integers.
fn set(node: &str, text: &str, to: &str) -> Json {
    let lookup = |name: &str| Some((id(name), Scalar::Integer));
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

/// Reads the orders of one month.
fn month() -> Json {
    subflow(
        "month",
        &[
            ("path", "FilePath", "input"),
            ("orders", "DataTable", "output"),
        ],
        json!([read_from("read", "csv.read", from("path"), "orders")]),
    )
}

fn file(path: &str) -> Json {
    literal("FilePath", json!(path))
}

fn two_months(may: &str, june: &str) -> Vec<u8> {
    flow(
        json!([month()]),
        &[
            ("may", "DataTable", "output"),
            ("june", "DataTable", "output"),
        ],
        vec![
            call(
                "one",
                "month",
                json!({"path":file(may)}),
                json!({"orders":"may"}),
            ),
            call(
                "two",
                "month",
                json!({"path":file(june)}),
                json!({"orders":"june"}),
            ),
        ],
    )
}

fn run_with_inputs(wire: &[u8], files: &dyn FileHost, inputs: HashMap<Id, Value>) -> RunReport {
    Run {
        wire,
        columns: &[],
        files,
        stop: &StopSignal::default(),
        inputs,
    }
    .report()
}

fn run(wire: &[u8], files: &dyn FileHost) -> RunReport {
    run_with_inputs(wire, files, HashMap::new())
}

fn number(report: &RunReport, name: &str) -> Option<i64> {
    let found = report.outputs.iter().find(|(id, _)| id.as_str() == name);
    found.map(|(_, value)| match value {
        Value::Integer(number) => *number,
        _ => panic!("a number"),
    })
}

fn needs(wire: &[u8]) -> Vec<FileNeed> {
    let Ok(OpenedWorkflow::Editable(draft)) = decode(wire) else {
        panic!("the test workflow must open")
    };
    file_needs(draft.editor().document())
}

#[test]
fn each_call_reads_its_own_file() {
    let wire = two_months("may.csv", "june.csv");
    let files = Files::default();
    let report = run(&wire, &files);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(output(&report, "may"), ["Customer", "may.csv"]);
    assert_eq!(output(&report, "june"), ["Customer", "june.csv"]);
    // Nothing of the subflow is a result of the workflow.
    assert_eq!(report.outputs.len(), 2);
    let seen = |call: &str, path: &str| (vec![call.to_owned()], path.to_owned());
    let expected = [seen("one", "may.csv"), seen("two", "june.csv")];
    assert_eq!(*files.seen.borrow(), expected);
    let order: Vec<_> = report
        .events
        .iter()
        .map(|event| (event.node.as_str(), event.phase == Phase::Completed))
        .collect();
    let of = |call| [(call, false), ("read", false), ("read", true), (call, true)];
    assert_eq!(order, [of("one"), of("two")].concat());
}

#[test]
fn a_file_is_confirmed_for_one_call_and_not_for_another() {
    let folder = Folder::new();
    let may = folder.file("may.csv", b"Customer\nAn\n");
    let june = folder.file("june.csv", "Customer\nBình\n".as_bytes());
    let wire = two_months(&may, &june);

    let needs = needs(&wire);
    let place = |call: &str| ReadPlace {
        calls: vec![id(call)],
        node: id("read"),
    };
    let named: Vec<_> = needs
        .iter()
        .map(|need| (need.calls.clone(), need.path.clone()))
        .collect();
    assert_eq!(
        named,
        [
            (vec![id("one")], NeededPath::Literal(may.clone())),
            (vec![id("two")], NeededPath::Literal(june.clone())),
        ]
    );

    let grants = |given: Vec<(ReadPlace, &str, &str)>| {
        let mut grants = FileGrants::for_run(run_key(&wire));
        for (place, asked, picked) in given {
            grants.grant(place, asked.to_owned(), pick(picked).unwrap());
        }
        grants
    };
    let both = grants(vec![
        (place("one"), &may, &may),
        (place("two"), &june, &june),
    ]);
    let report = run(&wire, &both);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(output(&report, "june"), ["Customer", "Bình"]);

    let other = || (place("one"), may.as_str(), may.as_str());
    for (given, missing) in [
        (vec![other()], &june),
        // The step alone, and the file of the other call, are not the same read.
        (vec![other(), (id("read").into(), &june, &june)], &june),
        (vec![other(), (place("two"), &may, &may)], &june),
        (vec![(place("two"), &june, &june)], &may),
    ] {
        let report = run(&wire, &grants(given));
        let denied = Terminal::Rejected(Failure::File(ReadError::Denied));
        assert_eq!(report.terminal, denied);
        assert_eq!(report.refused_file.as_ref(), Some(missing));
        assert_eq!(report.rejected_node, Some(id("read")));
        assert!(report.events.is_empty());
    }
}

#[test]
fn a_path_goes_through_calls_in_calls() {
    let outer = subflow(
        "outer",
        &[
            ("where", "FilePath", "input"),
            ("table", "DataTable", "output"),
        ],
        json!([call(
            "inner",
            "month",
            json!({"path":from("where")}),
            json!({"orders":"table"})
        )]),
    );
    let wire = flow(
        json!([month(), outer]),
        &[
            ("asked", "FilePath", "input"),
            ("out", "DataTable", "output"),
        ],
        vec![call(
            "call",
            "outer",
            json!({"where":from("asked")}),
            json!({"table":"out"}),
        )],
    );
    let needs = needs(&wire);
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].calls, [id("call"), id("inner")]);
    assert_eq!(needs[0].path, NeededPath::Input(id("asked")));
    let files = Files::default();
    let inputs = HashMap::from([(id("asked"), Value::FilePath("a.csv".into()))]);
    let report = run_with_inputs(&wire, &files, inputs);
    assert_eq!(output(&report, "out"), ["Customer", "a.csv"]);
    let calls = vec!["call".to_owned(), "inner".to_owned()];
    assert_eq!(*files.seen.borrow(), [(calls, "a.csv".to_owned())]);
}

#[test]
fn a_call_begins_with_nothing_of_the_call_before() {
    let maybe = subflow(
        "maybe",
        &[("yes", "Boolean", "input"), ("made", "Integer", "output")],
        json!([{"id":"if","kind":"if","version":2,"condition":from("yes"),
            "then":[set("give", "7", "made")],"else":[]}]),
    );
    let body = |second: &str| {
        let yes = |value: bool| json!({"yes":literal("Boolean", json!(value))});
        vec![
            call("one", "maybe", yes(true), json!({"made":"first"})),
            call("two", "maybe", yes(false), json!({"made":second})),
        ]
    };
    let variables = [
        ("first", "Integer", "output"),
        ("second", "Integer", "output"),
    ];
    let report = run(&flow(json!([maybe]), &variables, body("second")), &NoFiles);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(number(&report, "first"), Some(7));
    assert_eq!(number(&report, "second"), None);
    // A call without a result takes the old one away: it is not from this call.
    let report = run(&flow(json!([maybe]), &variables, body("first")), &NoFiles);
    assert_eq!(number(&report, "first"), None);
}

#[test]
fn every_kind_of_value_is_given_and_a_round_of_a_loop_too() {
    let add = subflow(
        "add",
        &[
            ("a", "Integer", "input"),
            ("b", "Integer", "input"),
            ("sum", "Integer", "output"),
        ],
        json!([set("plus", "[a] + [b]", "sum")]),
    );
    let split = step(
        "split",
        "text.split",
        json!({"text":literal("Text", json!("x,y,z")),"delimiter":literal("Text", json!(","))}),
        json!({"parts":"parts"}),
    );
    let two = literal("Integer", json!(2));
    let body = vec![call(
        "call",
        "add",
        json!({"a":from("total"),"b":two}),
        json!({"sum":"total"}),
    )];
    let wire = flow(
        json!([add]),
        &[
            ("parts", "List", "local"),
            ("item", "Text", "local"),
            ("total", "Integer", "output"),
        ],
        vec![
            set("zero", "0", "total"),
            split,
            each("loop", "parts", "item", body),
        ],
    );
    let report = run(&wire, &NoFiles);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(number(&report, "total"), Some(6));

    // The old Date steps look only where the answers of the user are.
    let later = subflow(
        "later",
        &[("day", "Date", "input"), ("next", "Date", "output")],
        json!([step(
            "add-day",
            "date.add",
            json!({"value":from("day"),"amount":literal("Integer", json!(1)),
                "unit":literal("Text", json!("day"))}),
            json!({"date":"next"}),
        )]),
    );
    let given = json!({"day":literal("Date", json!("2026-12-31"))});
    let wire = flow(
        json!([later]),
        &[("date", "Date", "output")],
        vec![call("call", "later", given, json!({"next":"date"}))],
    );
    let report = run(&wire, &NoFiles);
    assert_eq!(
        report.terminal,
        Terminal::Succeeded,
        "{:?}",
        report.rejected_node
    );
    let [(_, Value::Date(date))] = &report.outputs[..] else {
        panic!("a date")
    };
    assert_eq!(date.to_string(), "2027-01-01");
}

#[test]
fn a_try_takes_back_a_whole_call_and_makes_it_again() {
    let tried = |body: Json, attempts: u8| {
        json!({"id":"try","kind":"try","version":1,"attempts":attempts,"wait_seconds":0,
            "body":body,"catch":[]})
    };
    let one = json!([call(
        "one",
        "month",
        json!({"path":file("a.csv")}),
        json!({"orders":"out"})
    )]);
    let out = [("out", "DataTable", "output")];
    let files = Files::default();
    files.fail.set(1);
    let wire = flow(json!([month()]), &out, vec![tried(one.clone(), 2)]);
    let report = run(&wire, &files);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(output(&report, "out"), ["Customer", "a.csv"]);
    assert_eq!(report.caught[0].step, id("read"));
    // After a failed call the way of the next read is right again.
    let calls = |call: &str| vec![call.to_owned()];
    assert_eq!(files.seen.borrow()[1].0, calls("one"));

    files.fail.set(1);
    files.seen.borrow_mut().clear();
    let two = call(
        "two",
        "month",
        json!({"path":file("b.csv")}),
        json!({"orders":"out"}),
    );
    let wire = flow(json!([month()]), &out, vec![tried(one, 1), two]);
    let report = run(&wire, &files);
    assert_eq!(output(&report, "out"), ["Customer", "b.csv"]);
    assert_eq!(files.seen.borrow()[1].0, calls("two"));

    // A question inside the subflow is not asked again by itself.
    let mut ask = step(
        "ask",
        "system.confirm",
        json!({"message":literal("Text", json!("Go on?")),"timeout":literal("Duration", json!(1000))}),
        json!({"approved":"yes"}),
    );
    ask["version"] = json!(2);
    let asks = subflow("asks", &[("yes", "Boolean", "output")], json!([ask]));
    let asked = json!([call("call", "asks", json!({}), json!({}))]);
    let report = run(&flow(json!([asks]), &[], vec![tried(asked, 2)]), &NoFiles);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::NotRepeatable));
    assert_eq!(report.rejected_node, Some(id("ask")));
}

#[test]
fn a_failure_names_the_step_inside() {
    let files = Files::default();
    files.fail.set(1);
    let report = run(&two_months("may.csv", "june.csv"), &files);
    let failed = Terminal::Failed(Failure::File(ReadError::InUse));
    assert_eq!(report.terminal, failed);
    assert_eq!(report.rejected_node, Some(id("read")));
    assert_eq!(report.refused_file.as_deref(), Some("may.csv"));
    assert!(report.outputs.is_empty());
}

#[test]
fn calls_in_calls_cannot_make_a_plan_without_end() {
    let name = |level: usize| format!("level-{level}");
    let subflows: Vec<_> = (0..30)
        .map(|level| {
            let twice = |half: &str| {
                let node = format!("{half}-{level}");
                call(&node, &name(level - 1), json!({}), json!({}))
            };
            let body = match level {
                0 => json!([]),
                _ => json!([twice("a"), twice("b")]),
            };
            subflow(&name(level), &[], body)
        })
        .collect();
    let top = call("call", &name(29), json!({}), json!({}));
    // Before a second attempt the steps of all calls are looked at too.
    let tried = json!({"id":"try","kind":"try","version":1,"attempts":2,"wait_seconds":0,
        "body":[top.clone()],"catch":[]});
    for body in [top, tried] {
        let wire = flow(json!(subflows), &[], vec![body]);
        let since = Instant::now();
        assert!(needs(&wire).is_empty());
        let report = run(&wire, &NoFiles);
        assert_eq!(report.terminal, Terminal::Rejected(Failure::Limit));
        assert!(since.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn a_failed_call_leaves_nothing_for_the_next_one() {
    // "made" gets a value only with yes, and after it the read can fail.
    let inner = subflow(
        "inner",
        &[
            ("yes", "Boolean", "input"),
            ("made", "Integer", "output"),
            ("rows", "DataTable", "local"),
        ],
        json!([
            {"id":"if","kind":"if","version":2,"condition":from("yes"),
                "then":[set("make", "7", "made")],"else":[]},
            read("read", "a.csv", "rows"),
        ]),
    );
    let yes = |value: bool| json!({"yes":literal("Boolean", json!(value))});
    let outer = subflow(
        "outer",
        &[],
        json!([call("deep", "inner", yes(true), json!({}))]),
    );
    let tried = json!({"id":"try","kind":"try","version":1,"attempts":1,"wait_seconds":0,
        "body":[call("around", "outer", json!({}), json!({}))],"catch":[]});
    let wire = flow(
        json!([inner, outer]),
        &[("second", "Integer", "output")],
        vec![
            tried,
            call("next", "inner", yes(false), json!({"made":"second"})),
        ],
    );
    let files = Files::default();
    files.fail.set(1);
    let report = run(&wire, &files);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.caught[0].step, id("read"));
    assert_eq!(number(&report, "second"), None);
}

#[test]
fn only_tables_of_a_call_are_shown_beside_the_results() {
    let make = subflow(
        "make",
        &[("n", "Integer", "output"), ("t", "DataTable", "output")],
        json!([set("seven", "7", "n"), read("read", "a.csv", "t")]),
    );
    let wire = flow(
        json!([make]),
        &[
            ("number", "Integer", "local"),
            ("table", "DataTable", "local"),
        ],
        vec![call(
            "call",
            "make",
            json!({}),
            json!({"n":"number","t":"table"}),
        )],
    );
    let report = run(&wire, &Files::default());
    let shown: Vec<_> = report.outputs.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(shown, ["table"]);
}

#[test]
fn a_preview_after_a_call_is_made_again_when_the_subflow_changes() {
    let double = |formula: &str| {
        let inside = json!([set("twice", formula, "result")]);
        let variables = [("n", "Integer", "input"), ("result", "Integer", "output")];
        flow(
            json!([subflow("double", &variables, inside)]),
            &[("two", "Integer", "local"), ("end", "Integer", "output")],
            vec![
                call(
                    "call",
                    "double",
                    json!({"n":literal("Integer", json!(3))}),
                    json!({"result":"two"}),
                ),
                set("last", "[two] + 1", "end"),
            ],
        )
    };
    let mut kept = StepPreview::default();
    let mut show = |wire: &[u8]| {
        let key = run_key(wire);
        let stop = StopSignal::default();
        let request = Request {
            workflow: wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &HashMap::new(),
            control: &stop.control(),
            deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
        };
        let run = preview_step(request, Host::default(), &id("last"), 1, &mut kept, &|_| {});
        assert!(run.reached);
        let ran = run
            .report
            .events
            .iter()
            .any(|event| event.node == id("twice"));
        (number(&run.report, "end"), ran)
    };
    assert_eq!(show(&double("[n] * 2")), (Some(7), true));
    assert_eq!(show(&double("[n] * 2")), (Some(7), false), "kept");
    assert_eq!(show(&double("[n] * 5")), (Some(16), true));
}

#[test]
fn stop_in_a_subflow_ends_the_workflow_without_returning_any_output() {
    let child = subflow(
        "child",
        &[("made", "Integer", "output")],
        json!([set("give","5","made"),{"id":"halt","kind":"stop","version":1}]),
    );
    let steps = vec![
        call("visit", "child", json!({}), json!({"made":"out"})),
        set("late", "9", "out"),
    ];
    let wire = flow(json!([child]), &[("out", "Integer", "output")], steps);
    let report = run(&wire, &NoFiles);
    assert_eq!(report.terminal, Terminal::WorkflowStopped);
    assert!(report.outputs.is_empty());
    assert_eq!(report.events.last().unwrap().node, id("halt"));
    assert_eq!(report.events.last().unwrap().phase, Phase::Completed);
}

#[test]
fn only_a_call_that_ran_replaces_the_table_before_a_jump() {
    for jump in ["break", "continue"] {
        for (items, expected) in [("a,b", "later.csv"), ("b", "early.csv")] {
            let split = step(
                "split",
                "text.split",
                json!({"text":literal("Text",json!(items)),"delimiter":literal("Text",json!(","))}),
                json!({"parts":"parts"}),
            );
            let branch = json!({"id":"choose","kind":"if","version":2,
                "condition":{"kind":"rules","match":"all","rules":[{"source":"item",
                    "compare":{"kind":"text","ignore_case":false},"op":"eq",
                    "values":[{"kind":"literal","value":"b"}]}]},
                "then":[{"kind":jump,"id":"jump","version":1}],"else":[]});
            let later = call(
                "later",
                "month",
                json!({"path":file("later.csv")}),
                json!({"orders":"out"}),
            );
            let wire = flow(
                json!([month()]),
                &[
                    ("out", "DataTable", "output"),
                    ("parts", "List", "local"),
                    ("item", "Text", "local"),
                ],
                vec![
                    read("early", "early.csv", "out"),
                    split,
                    each("each", "parts", "item", vec![branch, later]),
                ],
            );
            let report = run(&wire, &Files::default());
            assert_eq!(report.terminal, Terminal::Succeeded);
            assert_eq!(output(&report, "out")[1], expected);
            let early = &report.tables[0];
            assert_eq!(early.node, id("early"));
            assert_eq!(early.overwritten_in_loop, expected == "later.csv");
            let kept = report.first_rows.get(&early.node, &early.output).unwrap();
            assert_eq!(kept.rows[0][0].text, "early.csv");
        }
    }
}

#[test]
fn call_renders_parts_before_entering_the_callee_and_checks_sources_before_effects() {
    let log = step(
        "log",
        "system.log",
        json!({"message":{"kind":"text_parts","parts":[
            {"kind":"text","id":"message"},{"kind":"boolean","id":"flag"},
            {"kind":"integer","id":"count"},{"kind":"text","id":"empty"}
        ]}}),
        json!({}),
    );
    let show = subflow(
        "show",
        &[
            ("message", "Text", "input"),
            ("flag", "Boolean", "input"),
            ("count", "Integer", "input"),
            ("empty", "Text", "input"),
        ],
        json!([log]),
    );
    let inputs = json!({
        "message":{"kind":"text_parts","parts":[
            {"kind":"text","id":"team"},{"kind":"literal","value":"{team}"},
            {"kind":"text","id":"team"},{"kind":"row_count","id":"rows"}
        ]},
        "flag":literal("Boolean",json!(false)), "count":literal("Integer",json!(0)),
        "empty":literal("Text",json!(""))
    });
    let wire = flow(
        json!([show]),
        &[("team", "Text", "input"), ("rows", "DataTable", "local")],
        vec![
            read("read", "a.csv", "rows"),
            call("call", "show", inputs, json!({})),
        ],
    );
    let files = Files::default();
    let missing = run(&wire, &files);
    assert!(matches!(missing.terminal, Terminal::Rejected(_)));
    assert!(files.seen.borrow().is_empty());
    let with =
        |team: String| run_with_inputs(&wire, &files, [(id("team"), Value::Text(team))].into());
    let ok = with("Huế".into());
    assert_eq!(ok.terminal, Terminal::Succeeded);
    assert_eq!(ok.log.entries[0].text, "Huế{team}Huế1false0");
    let long = with("a".repeat(4096));
    assert_eq!(long.terminal, Terminal::Failed(Failure::Limit));
    assert!(long.log.entries.is_empty());
}

fn trim_step(node: &str, from: Json, destination: &str) -> Json {
    step(
        node,
        "text.trim",
        json!({"text":from}),
        json!({"text":destination}),
    )
}

fn log_step(node: &str, message: Json) -> Json {
    step(node, "system.log", json!({"message":message}), json!({}))
}

fn text(value: &str) -> Json {
    literal("Text", json!(value))
}

fn extract_oracle(wire: Vec<u8>, fail_reads: usize, expected: Terminal) {
    use lensweft_editor::{workflow::WorkflowDraft, BranchStep, Command, Node, SubflowSelection};

    type Siblings = (Vec<BranchStep>, Vec<Id>);

    fn selections(body: &[Node], scope: &mut Vec<BranchStep>, into: &mut Vec<Siblings>) {
        for start in 0..body.len() {
            for end in start + 1..=body.len() {
                into.push((
                    scope.clone(),
                    body[start..end]
                        .iter()
                        .map(|node| node.id().clone())
                        .collect(),
                ));
            }
            for (branch, arm) in body[start].arms() {
                scope.push(BranchStep {
                    parent: body[start].id().clone(),
                    branch,
                });
                selections(arm, scope, into);
                scope.pop();
            }
        }
    }

    fn draft(wire: &[u8]) -> WorkflowDraft {
        let opened = decode_for_run(wire).unwrap();
        match opened {
            OpenedWorkflow::Editable(draft) => draft,
            OpenedWorkflow::ReadOnly(draft) => panic!(
                "fixture refused: {:?}\n{}",
                draft.reason(),
                String::from_utf8_lossy(wire)
            ),
        }
    }

    fn report(wire: &[u8], fail_reads: usize) -> RunReport {
        let files = Files::default();
        files.fail.set(fail_reads);
        run(wire, &files)
    }

    fn outputs(report: &RunReport) -> Vec<(&Id, Json)> {
        report
            .outputs
            .iter()
            .map(|(id, value)| {
                let value = match value {
                    Value::Text(text) => json!(["Text", text]),
                    Value::Integer(number) => json!(["Integer", number]),
                    Value::Table(table) => {
                        let columns: Vec<_> = table
                            .columns()
                            .map(|column| {
                                (column.name, format!("{:?}", column.ty), column.nullable)
                            })
                            .collect();
                        let rows: Vec<_> = table
                            .rows()
                            .iter()
                            .map(|row| (row.end_line(), row.cells()))
                            .collect();
                        json!(["DataTable", columns, rows])
                    }
                    _ => panic!("unexpected value type in fixture"),
                };
                (id, value)
            })
            .collect()
    }

    fn logs(report: &RunReport) -> Vec<&str> {
        report
            .log
            .entries
            .iter()
            .map(|entry| entry.text.as_str())
            .collect()
    }

    let original = draft(&wire);
    let document = original.editor().document();
    let baseline = report(&wire, fail_reads);
    assert_eq!(baseline.terminal, expected);
    let canonical = original.to_bytes().unwrap();
    let mut targets = Vec::new();
    for (owner, body) in std::iter::once((None, document.body())).chain(
        document
            .subflows()
            .iter()
            .map(|subflow| (Some(subflow.document.id().clone()), subflow.document.body())),
    ) {
        let mut one = Vec::new();
        selections(body, &mut Vec::new(), &mut one);
        targets.extend(
            one.into_iter()
                .map(|(scope, steps)| (owner.clone(), scope, steps)),
        );
    }
    assert!(!targets.is_empty());
    for (owner, scope, steps) in targets {
        let mut changed = draft(&canonical);
        let selection = SubflowSelection {
            workflow: document.id().clone(),
            revision: document.revision(),
            owner,
            scope,
            steps,
            name: "Extracted".into(),
            call: id("new-call"),
            subflow: id("new-flow"),
        };
        let state = changed.editor().history_state();
        changed
            .preview_subflow(&selection)
            .unwrap_or_else(|error| panic!("{selection:?}: {error:?}"));
        assert_eq!(changed.editor().history_state(), state);
        assert_eq!(changed.to_bytes().unwrap(), canonical);
        changed
            .dispatch(Command::ExtractSubflow(selection.clone()))
            .unwrap();
        assert_eq!(changed.editor().undo_depth(), 1);
        let after = changed.to_bytes().unwrap();
        let result = report(&after, fail_reads);
        assert_eq!(result.terminal, baseline.terminal, "{selection:?}");
        assert_eq!(
            result.rejected_node, baseline.rejected_node,
            "{selection:?}"
        );
        assert_eq!(outputs(&result), outputs(&baseline), "{selection:?}");
        assert_eq!(logs(&result), logs(&baseline), "{selection:?}");
        assert_eq!(result.caught, baseline.caught, "{selection:?}");

        changed.dispatch(Command::Undo).unwrap();
        assert_eq!(changed.editor().history_state(), state);
        let undone = changed.to_bytes().unwrap();
        // Every edit and Undo issues a revision, so even a stale selection
        // referring to the original workflow revision cannot be applied.
        let mut restored: Json = serde_json::from_slice(&undone).unwrap();
        restored["revision"] = json!(document.revision());
        assert_eq!(
            serde_json::to_string_pretty(&restored).unwrap() + "\n",
            String::from_utf8(canonical.clone()).unwrap()
        );
        changed.redo().unwrap();
        let mut redone: Json = serde_json::from_slice(&changed.to_bytes().unwrap()).unwrap();
        redone["revision"] = json!(document.revision() + 1);
        assert_eq!(redone, serde_json::from_slice::<Json>(&after).unwrap());
    }
}

#[test]
fn extraction_preserves_runs_for_every_contiguous_selection() {
    let straight = wire(
        &[("temporary", "Text", "local"), ("result", "Text", "output")],
        vec![
            trim_step("make", text(" one "), "temporary"),
            log_step("say", from("temporary")),
            trim_step("replace", text(" two "), "temporary"),
            trim_step("publish", from("temporary"), "result"),
            log_step("done", from("result")),
        ],
    );
    extract_oracle(straight, 0, Terminal::Succeeded);

    for condition in [false, true] {
        let branches = vec![
            json!({"id":"choose","kind":"if","condition":literal("Boolean",json!(condition)),
                "then":[trim_step("then-set", text("yes"), "picked"), log_step("then-say", from("picked"))],
                "else":[trim_step("else-set", text("no"), "picked"), log_step("else-say", from("picked"))]}),
            trim_step("publish", from("picked"), "result"),
        ];
        extract_oracle(
            wire(
                &[("picked", "Text", "local"), ("result", "Text", "output")],
                branches,
            ),
            0,
            Terminal::Succeeded,
        );
        extract_oracle(
            wire(
                &[("value", "Text", "local")],
                vec![
                    step(
                        "seed",
                        "var.set",
                        json!({"value":text("before")}),
                        json!({"value":"value"}),
                    ),
                    json!({"id":"choose","kind":"if","condition":literal("Boolean",json!(condition)),
                        "then":[trim_step("replace", text("after"), "value")],"else":[]}),
                    log_step("say", from("value")),
                ],
            ),
            0,
            Terminal::Succeeded,
        );
    }

    let mut rows = each(
        "rows",
        "orders",
        "row",
        vec![
            log_step("number", from("row")),
            log_step("name", from("customer")),
        ],
    );
    rows["version"] = json!(2);
    rows["cells"] = json!([{"column":{"table_id":"orders","provider_id":"p","schema_id":"s",
        "schema_revision":"r","column_id":"column_p_0000000000000001:Customer"},"item":"customer"}]);
    let tables = wire(
        &[
            ("orders", "DataTable", "output"),
            ("row", "Text", "local"),
            ("customer", "Text", "local"),
            ("unread", "DataTable", "local"),
        ],
        vec![
            read("load", "a.csv", "orders"),
            rows,
            read("unread-load", "b.csv", "unread"),
        ],
    );
    extract_oracle(tables.clone(), 0, Terminal::Succeeded);
    let failed = run(&tables, &{
        let host = Files::default();
        host.fail.set(1);
        host
    });
    assert_ne!(failed.terminal, Terminal::Succeeded);
    assert_eq!(failed.rejected_node, Some(id("load")));
    extract_oracle(tables, 1, failed.terminal);

    let attempts = vec![
        json!({"id":"retry","kind":"try","version":1,"attempts":1,"wait_seconds":0,
        "body":[read("read", "a.csv", "orders")],
        "catch":[read("fallback", "b.csv", "orders"), log_step("caught",text("fallback"))]}),
        log_step("done", text("done")),
    ];
    let retried = wire(&[("orders", "DataTable", "output")], attempts);
    extract_oracle(retried.clone(), 0, Terminal::Succeeded);
    extract_oracle(retried, 1, Terminal::Succeeded);

    let nested = subflow(
        "outer",
        &[
            ("outer-path", "FilePath", "input"),
            ("outer-orders", "DataTable", "output"),
        ],
        json!([
            log_step("starting", text("starting")),
            call(
                "inner",
                "month",
                json!({"path":from("outer-path")}),
                json!({"orders":"outer-orders"})
            ),
        ]),
    );
    let called = flow(
        json!([month(), nested]),
        &[("result", "DataTable", "output")],
        vec![
            call(
                "make",
                "outer",
                json!({"outer-path":file("a.csv")}),
                json!({"outer-orders":"result"}),
            ),
            log_step("done", text("done")),
        ],
    );
    extract_oracle(called, 0, Terminal::Succeeded);
}

#[test]
fn extraction_refuses_seeding_long_text_from_a_file_inside_try() {
    use lensweft_editor::{
        Branch, BranchStep, Command, EditError, SubflowRefusal, SubflowSelection,
    };

    let source = wire(
        &[("value", "Text", "local")],
        vec![
            read_from("load", "file.read_text", file("long.txt"), "value"),
            json!({"id":"guard","kind":"try","version":1,"attempts":1,"wait_seconds":0,
                "body":[
                    {"id":"choose","kind":"if","condition":literal("Boolean",json!(true)),
                        "then":[trim_step("replace", text("new"), "value")],"else":[]},
                    log_step("say", from("value")),
                ],
                "catch":[log_step("caught",text("caught"))]}),
        ],
    );
    let baseline = run(
        &source,
        &Files {
            content: Some(vec![b'x'; 8193]),
            ..Files::default()
        },
    );
    assert_eq!(baseline.terminal, Terminal::Succeeded);
    assert!(baseline.caught.is_empty());
    assert_eq!(baseline.log.entries.len(), 1);
    assert_eq!(baseline.log.entries[0].text, "new");

    let OpenedWorkflow::Editable(mut draft) = decode(&source).unwrap() else {
        panic!("editable fixture");
    };
    let document = draft.editor().document();
    let selection = SubflowSelection {
        workflow: document.id().clone(),
        revision: document.revision(),
        owner: None,
        scope: vec![BranchStep {
            parent: id("guard"),
            branch: Branch::Try,
        }],
        steps: vec![id("choose"), id("say")],
        name: "Choose text".into(),
        call: id("call"),
        subflow: id("extracted"),
    };
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let refusal = EditError::ExtractSubflow(SubflowRefusal::SharedInitialValue(id("value")));
    assert_eq!(draft.preview_subflow(&selection), Err(refusal.clone()));
    assert_eq!(
        draft.dispatch(Command::ExtractSubflow(selection)),
        Err(refusal)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
}

#[test]
fn extraction_reports_call_outputs_in_the_order_they_were_last_written() {
    use lensweft_editor::{Command, SubflowSelection};

    // Both declaration and ID order put the last writer first.
    let source = wire(
        &[
            ("last", "DataTable", "output"),
            ("first", "DataTable", "output"),
        ],
        vec![
            read("first-read", "first.csv", "first"),
            read("last-read", "last.csv", "last"),
        ],
    );
    let baseline = run(&source, &Files::default());
    let OpenedWorkflow::Editable(mut draft) = decode(&source).unwrap() else {
        panic!("editable fixture");
    };
    draft
        .dispatch(Command::ExtractSubflow(SubflowSelection {
            workflow: id("demo"),
            revision: 7,
            owner: None,
            scope: vec![],
            steps: vec![id("first-read"), id("last-read")],
            name: "Tables".into(),
            call: id("call"),
            subflow: id("extracted"),
        }))
        .unwrap();
    let report = run(&draft.to_bytes().unwrap(), &Files::default());
    assert_eq!(report.terminal, Terminal::Succeeded);
    let tables = |report: &RunReport, ids: &[Id]| {
        report
            .tables
            .iter()
            .filter(|table| ids.contains(&table.node))
            .map(|table| table.output.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        tables(&baseline, &[id("first-read"), id("last-read")]),
        [id("first"), id("last")]
    );
    assert_eq!(tables(&report, &[id("call")]), [id("first"), id("last")]);
    for name in ["first", "last"] {
        assert_eq!(output(&report, name), output(&baseline, name));
    }
}

#[test]
fn extraction_rejects_exposing_a_table_previously_written_in_a_loop() {
    use lensweft_editor::{Command, EditError, SubflowRefusal, SubflowSelection};

    let source = wire(
        &[
            ("quiet", "DataTable", "local"),
            ("items", "DataTable", "local"),
            ("row", "Text", "local"),
        ],
        vec![
            read("first", "first.csv", "quiet"),
            read("items-load", "items.csv", "items"),
            each(
                "rows",
                "items",
                "row",
                vec![read("each-load", "other.csv", "quiet")],
            ),
        ],
    );
    let baseline = run(&source, &Files::default());
    assert_eq!(baseline.terminal, Terminal::Succeeded);
    assert!(baseline.outputs.is_empty());
    let OpenedWorkflow::Editable(mut draft) = decode(&source).unwrap() else {
        panic!("editable fixture");
    };
    let selection = SubflowSelection {
        workflow: id("demo"),
        revision: 7,
        owner: None,
        scope: vec![],
        steps: vec![id("rows")],
        name: "Rows".into(),
        call: id("call"),
        subflow: id("extracted"),
    };
    let before = draft.to_bytes().unwrap();
    let refusal = EditError::ExtractSubflow(SubflowRefusal::TableResult(id("quiet")));
    assert_eq!(draft.preview_subflow(&selection), Err(refusal.clone()));
    assert_eq!(
        draft.dispatch(Command::ExtractSubflow(selection)),
        Err(refusal)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
}

#[test]
fn a_workflow_imported_from_file_runs_like_the_original() {
    use lensweft_editor::{
        workflow::{preview_subflow_file, ImportSubflowTarget},
        Command, InsertionSlot, Node,
    };

    let next = subflow(
        "next",
        &[
            ("number", "Integer", "input"),
            ("incremented", "Integer", "output"),
        ],
        json!([set("increment", "[number] + 1", "incremented")]),
    );
    let branch = json!({
        "id":"choice","kind":"if","version":2,"condition":from("enabled"),
        "then":[call("next-count","next",json!({"number":from("count")}),json!({"incremented":"count"}))],
        "else":[log_step("skip",text("skipped"))]
    });
    let source = flow(
        json!([next]),
        &[
            ("enabled", "Boolean", "input"),
            ("count", "Integer", "output"),
            ("pieces", "List", "local"),
            ("piece", "Text", "local"),
        ],
        vec![
            set("reset", "0", "count"),
            step(
                "split",
                "text.split",
                json!({"text":text("a,b,c"),"delimiter":text(",")}),
                json!({"parts":"pieces"}),
            ),
            each("each-piece", "pieces", "piece", vec![branch]),
        ],
    );
    let mut source: Json = serde_json::from_slice(&source).unwrap();
    for enabled in [false, true] {
        source["variables"][0]["default"] = json!({"type":"Boolean","value":enabled});
        let source = serde_json::to_vec(&source).unwrap();
        // The host supplies saved workflow defaults to a standalone run.
        let expected = run_with_inputs(
            &source,
            &Files::default(),
            HashMap::from([(id("enabled"), Value::Boolean(enabled))]),
        );
        assert_eq!(expected.terminal, Terminal::Succeeded);
        assert_eq!(
            number(&expected, "count"),
            Some(if enabled { 3 } else { 0 })
        );

        let dest = wire(&[("result", "Integer", "output")], vec![]);
        let OpenedWorkflow::Editable(mut draft) = decode(&dest).unwrap() else {
            panic!("editable destination");
        };
        let doc = draft.editor().document();
        let target = ImportSubflowTarget {
            owner: None,
            slot: InsertionSlot {
                workflow: doc.id().clone(),
                revision: doc.revision(),
                scope: vec![],
                left: None,
                right: None,
            },
        };
        let preview = preview_subflow_file(&source).unwrap();
        let imported = draft.import_subflow_file(&target, &preview).unwrap();
        let doc = draft.editor().document();
        let output = doc
            .subflow(&imported.subflow)
            .unwrap()
            .document
            .variables()
            .iter()
            .find(|var| var.scope == lensweft_editor::Scope::Output)
            .unwrap()
            .id
            .clone();
        let Node::Call { inputs, .. } = &doc.body()[0] else {
            panic!("expected the imported call");
        };
        draft
            .dispatch(Command::SetCall {
                workflow: doc.id().clone(),
                revision: doc.revision(),
                node_id: imported.call,
                inputs: inputs.clone(),
                outputs: [(output, id("result"))].into(),
            })
            .unwrap();
        let actual = run(&draft.to_bytes().unwrap(), &Files::default());
        assert_eq!(actual.terminal, expected.terminal);
        assert_eq!(number(&actual, "result"), number(&expected, "count"));
        let messages = |report: RunReport| {
            report
                .log
                .entries
                .into_iter()
                .map(|entry| entry.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(messages(actual), messages(expected));
    }
}
