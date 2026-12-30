//! `script.javascript` version 2 with real processes. This program is also the
//! process that runs the scripts, as the app is, so it has no test harness.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::runtime_v1::*;
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tables::*;

const TESTS: [(&str, fn()); 12] = [
    (
        "the_first_monday_after_a_date_is_worked_out",
        the_first_monday_after_a_date_is_worked_out,
    ),
    (
        "every_type_goes_in_and_comes_back",
        every_type_goes_in_and_comes_back,
    ),
    (
        "a_table_has_the_columns_that_the_step_names",
        a_table_has_the_columns_that_the_step_names,
    ),
    (
        "columns_that_differ_from_the_step_are_refused",
        columns_that_differ_from_the_step_are_refused,
    ),
    (
        "whole_numbers_of_a_table_are_numbers",
        whole_numbers_of_a_table_are_numbers,
    ),
    (
        "what_code_or_a_saved_step_cannot_hold_is_refused",
        what_code_or_a_saved_step_cannot_hold_is_refused,
    ),
    (
        "a_failure_names_its_line_and_keeps_the_console",
        a_failure_names_its_line_and_keeps_the_console,
    ),
    (
        "a_try_goes_on_after_a_script_that_failed",
        a_try_goes_on_after_a_script_that_failed,
    ),
    ("a_stop_ends_a_script_at_once", a_stop_ends_a_script_at_once),
    (
        "the_time_of_the_step_is_its_limit",
        the_time_of_the_step_is_its_limit,
    ),
    (
        "nothing_runs_without_a_runner",
        nothing_runs_without_a_runner,
    ),
    ("a_preview_runs_the_script", a_preview_runs_the_script),
];

fn main() {
    lensweft_script::worker_if_asked();
    // What `cargo test` and the CI runner of `ci/v2/run_tests.py` ask of a harness.
    let mut arguments = std::env::args().skip(1);
    let (mut skipped, mut wanted) = (Vec::new(), Vec::new());
    let (mut lists, mut ignored, mut exact, mut log) = (false, false, false, None);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--skip" => skipped.extend(arguments.next()),
            "--logfile" => log = arguments.next(),
            "--format" | "--test-threads" | "--color" => drop(arguments.next()),
            "--list" => lists = true,
            "--ignored" => ignored = true,
            "--exact" => exact = true,
            other if !other.starts_with('-') => wanted.push(argument),
            _ => {}
        }
    }
    let mut passed = String::new();
    for (name, test) in TESTS {
        let named = |part: &String| match exact {
            true => name == part,
            false => name.contains(part.as_str()),
        };
        // No test here is an ignored one.
        if ignored || skipped.iter().any(named) || !(wanted.is_empty() || wanted.iter().any(named))
        {
            continue;
        }
        if lists {
            println!("{name}: test");
            continue;
        }
        // A test that fails panics, and that ends the program with an error.
        test();
        println!("test {name} ... ok");
        passed += &format!("ok {name}\n");
    }
    if let Some(log) = log {
        std::fs::write(log, passed).unwrap();
    }
}

fn script(
    node: &str,
    code: &str,
    seconds: u32,
    inputs: &[(&str, &str, &str)],
    results: &[(&str, &str, &[&str], &str)],
) -> Json {
    let given = inputs.iter();
    let given = given.map(|(name, id, ty)| json!({"name":name,"id":id,"type":ty}));
    let returned = results.iter().map(|(name, ty, columns, _)| {
        let mut result = json!({"name":name,"type":ty});
        if !columns.is_empty() {
            result["columns"] = json!(columns);
        }
        result
    });
    let setting = json!({
        "code":code,"inputs":given.collect::<Vec<_>>(),
        "results":returned.collect::<Vec<_>>(),"seconds":seconds
    });
    let outputs = results.iter().map(|(name, _, _, to)| (*name, json!(to)));
    let mut step = step(
        node,
        "script.javascript",
        json!({"script":literal("JSON", setting)}),
        Json::Object(outputs.map(|(name, to)| (name.to_owned(), to)).collect()),
    );
    step["version"] = json!(2);
    step
}

fn run_in(
    wire: &[u8],
    inputs: Vec<(&str, Value)>,
    stop: &StopSignal,
    runner: Option<&ScriptRunner>,
) -> RunReport {
    let inputs: HashMap<_, _> = inputs
        .into_iter()
        .map(|(name, value)| (id(name), value))
        .collect();
    let key = run_key(wire);
    let request = Request {
        workflow: wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: key.generation,
        inputs: &inputs,
        control: &stop.control(),
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    };
    // The names of the columns that the table steps of these tests use.
    let columns = [("t", "A"), ("t", "K")].map(|(t, name)| (column(t, name), name.to_owned()));
    let host = Host {
        columns: &columns,
        script: runner,
        ..Host::default()
    };
    run_with_waits(request, host, &|_| {})
}

fn run(wire: &[u8], inputs: Vec<(&str, Value)>) -> RunReport {
    let runner = ScriptRunner::this_program().unwrap();
    run_in(wire, inputs, &StopSignal::default(), Some(&runner))
}

fn day(text: &str) -> Value {
    Value::Date(lensweft_editor::Date::from_wire(text).unwrap())
}

fn failed(report: &RunReport) -> &ScriptProblem {
    assert_eq!(report.terminal, Terminal::Failed(Failure::Script));
    assert_eq!(report.rejected_node, Some(id("js")));
    assert!(report.outputs.is_empty());
    report.script_problem.as_ref().unwrap()
}

fn table(code: &str, columns: &[&str]) -> RunReport {
    let step = script("js", code, 10, &[], &[("t", "DataTable", columns, "t")]);
    run(&wire(&[("t", "DataTable", "output")], vec![step]), vec![])
}

/// The settings of a report say from when to when: the last day is the first
/// Monday of August 2027.
fn the_first_monday_after_a_date_is_worked_out() {
    let code = "\
const day = new Date(Date.UTC(input.year, input.month - 1, 1));
while (day.getUTCDay() !== 1) day.setUTCDate(day.getUTCDate() + 1);
const label = `${input.start} → ${day.toISOString().slice(0, 10)}`;
console.log(label);
return { until: day, label };";
    let step = script(
        "js",
        code,
        10,
        &[
            ("start", "from", "Date"),
            ("year", "year", "Integer"),
            ("month", "month", "Integer"),
        ],
        &[("until", "Date", &[], "end"), ("label", "Text", &[], "say")],
    );
    let variables = [
        ("from", "Date", "input"),
        ("year", "Integer", "input"),
        ("month", "Integer", "input"),
        ("end", "Date", "output"),
        ("say", "Text", "output"),
    ];
    let inputs = vec![
        ("from", day("2026-01-01")),
        ("year", Value::Integer(2027)),
        ("month", Value::Integer(8)),
    ];
    let report = run(&wire(&variables, vec![step]), inputs);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let [(end, Value::Date(until)), (say, Value::Text(label))] = &report.outputs[..] else {
        panic!("a day and a text");
    };
    assert_eq!((end.as_str(), say.as_str()), ("end", "say"));
    assert_eq!(until.to_string(), "2027-08-02");
    assert_eq!(label, "2026-01-01 → 2027-08-02");
    let log = &report.log.entries;
    assert_eq!(log.len(), 1);
    assert_eq!((&log[0].text, &log[0].node), (label, &id("js")));
}

fn every_type_goes_in_and_comes_back() {
    let make = script(
        "make",
        "return { text: 'đ', n: -7, yes: true, day: '2026-02-28', list: ['a', ''], \
         rows: [{ A: 1 }], json: { a: [1, null] } };",
        10,
        &[],
        &[
            ("text", "Text", &[], "text"),
            ("n", "Integer", &[], "n"),
            ("yes", "Boolean", &[], "yes"),
            ("day", "Date", &[], "day"),
            ("list", "List", &[], "list"),
            ("rows", "DataTable", &[], "rows"),
            ("json", "JSON", &[], "json"),
        ],
    );
    let look = script(
        "js",
        "const { json, rows, ...rest } = input;\n\
         return { all: JSON.stringify([rest, json.a, rows]), left: input.n < 0 };",
        10,
        &[
            ("text", "text", "Text"),
            ("n", "n", "Integer"),
            ("yes", "yes", "Boolean"),
            ("day", "day", "Date"),
            ("list", "list", "List"),
            ("rows", "rows", "DataTable"),
            ("json", "json", "JSON"),
        ],
        &[
            ("all", "Text", &[], "all"),
            ("left", "Boolean", &[], "left"),
        ],
    );
    // A yes or no of a script decides an If like every other.
    let say = |node: &str, text: &str| {
        let code = format!("return {{ said: '{text}' }}");
        script(node, &code, 10, &[], &[("said", "Text", &[], "said")])
    };
    let decide = json!({"id":"if","kind":"if","version":2,"condition":{"kind":"variable","id":"left"},
        "then":[say("then", "yes")],"else":[say("else", "no")]});
    let variables = [
        ("text", "Text", "local"),
        ("n", "Integer", "local"),
        ("yes", "Boolean", "local"),
        ("day", "Date", "local"),
        ("list", "List", "local"),
        ("rows", "DataTable", "local"),
        ("json", "JSON", "local"),
        ("left", "Boolean", "output"),
        ("all", "Text", "output"),
        ("said", "Text", "output"),
    ];
    let report = run(&wire(&variables, vec![make, look, decide]), vec![]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let [(_, Value::Boolean(true)), (_, Value::Text(all)), (_, Value::Text(said))] =
        &report.outputs[..]
    else {
        panic!("yes and two texts");
    };
    assert_eq!(said, "yes");
    let all: Json = serde_json::from_str(all).unwrap();
    assert_eq!(
        all,
        json!([
            {"text":"đ","n":-7,"yes":true,"day":"2026-02-28","list":["a",""]},
            [1, null],
            [{"A":"1"}]
        ])
    );
}

fn a_table_has_the_columns_that_the_step_names() {
    let rows = "[{ B: 2, A: 'x' }, { A: true, B: null }]";
    let shown = |report: &RunReport| output(report, "t");
    let some = table(&format!("return {{ t: {rows} }}"), &["A", "B"]);
    assert_eq!(shown(&some), ["A|B", "x|2", "true|"]);
    let free = table(&format!("return {{ t: {rows} }}"), &[]);
    assert_eq!(shown(&free), ["B|A", "2|x", "|true"]);
    let none = table("return { t: [] }", &["A", "B"]);
    assert_eq!(shown(&none), ["A|B"]);
    assert_eq!((none.tables[0].rows, none.tables[0].columns), (0, 2));

    // The next step finds its column also when there is no row.
    let steps = vec![
        script(
            "js",
            "return { t: [] }",
            10,
            &[],
            &[("t", "DataTable", &["A"], "t")],
        ),
        filter("keep", "t", &[("A", "eq", "x")], "kept"),
    ];
    let variables = [("t", "DataTable", "local"), ("kept", "DataTable", "output")];
    let report = run(&wire(&variables, steps), vec![]);
    assert_eq!(output(&report, "kept"), ["A"]);
}

fn columns_that_differ_from_the_step_are_refused() {
    let named = |column: &str| ("t".to_owned(), column.to_owned());
    let (result, column) = named("B");
    assert_eq!(
        failed(&table("return { t: [{ A: 1 }] }", &["A", "B"])),
        &ScriptProblem::MissingColumn { result, column }
    );
    assert_eq!(
        failed(&table("return { t: [{ A: 1, C: 2 }] }", &["A"])),
        &ScriptProblem::UnknownColumn {
            result: "t".into(),
            column: "<undeclared>".into()
        }
    );
}

fn whole_numbers_of_a_table_are_numbers() {
    let steps = vec![
        script(
            "make",
            "return { t: ['a', 'b', 'a'].map(K => ({ K })) }",
            10,
            &[],
            &[("t", "DataTable", &["K"], "t")],
        ),
        group("count", "t", &["K"], "Rows", "g"),
        script(
            "js",
            "return { sum: input.groups.reduce((sum, row) => sum + row.Rows, 0) }",
            10,
            &[("groups", "g", "DataTable")],
            &[("sum", "Integer", &[], "sum")],
        ),
    ];
    let variables = [
        ("t", "DataTable", "local"),
        ("g", "DataTable", "local"),
        ("sum", "Integer", "output"),
    ];
    let report = run(&wire(&variables, steps), vec![]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(matches!(report.outputs[..], [(_, Value::Integer(3))]));
}

fn what_code_or_a_saved_step_cannot_hold_is_refused() {
    let read = |json: &str| {
        let parse = step(
            "parse",
            "data.parse_json",
            json!({"text":literal("Text", json!(json))}),
            json!({"value":"j"}),
        );
        let code = script(
            "js",
            "return { t: JSON.stringify(input.j) }",
            10,
            &[("j", "j", "JSON")],
            &[("t", "Text", &[], "t")],
        );
        let variables = [("j", "JSON", "local"), ("t", "Text", "output")];
        run(&wire(&variables, vec![parse, code]), vec![])
    };
    for json in [
        r#"{"a":[{"orderId":12345678901234567890}]}"#,
        "9007199254740993",
        "-9007199254740993",
    ] {
        let report = read(json);
        assert_eq!(failed(&report), &ScriptProblem::InexactNumber("j".into()));
    }
    let report = read(r#"{"a":[9007199254740991,-1,1.5,1e3]}"#);
    assert_eq!(report.terminal, Terminal::Succeeded);

    // The step could not be saved with such a column.
    let long = format!("return {{ t: [{{ {}: 1 }}] }}", "x".repeat(81));
    for code in ["return { t: [{ ' ': 1 }] }", &long] {
        let report = table(code, &[]);
        assert_eq!(failed(&report), &ScriptProblem::ColumnName("t".into()));
    }
}

fn a_failure_names_its_line_and_keeps_the_console() {
    let report = table("console.log('before');\n\nnull.x;", &[]);
    let ScriptProblem::Threw { line, .. } = failed(&report) else {
        panic!("{:?}", report.script_problem);
    };
    assert_eq!(*line, Some(3));
    let said: Vec<_> = report.log.entries.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(said, ["before"]);

    let long = script(
        "js",
        "return { j: 'x'.repeat(9000) }",
        10,
        &[],
        &[("j", "JSON", &[], "j")],
    );
    let report = run(&wire(&[("j", "JSON", "local")], vec![long]), vec![]);
    assert_eq!(failed(&report), &ScriptProblem::TooLong("j".into()));
}

fn a_try_goes_on_after_a_script_that_failed() {
    let tried = json!({
        "id":"try","kind":"try","version":1,"attempts":2,"wait_seconds":0,
        "body":[script("js", "console.log('again'); throw new Error('no')", 10, &[],
            &[("x", "Text", &[], "x")])],
        "catch":[]
    });
    let after = script(
        "after",
        "return { y: 'went on' }",
        10,
        &[],
        &[("y", "Text", &[], "y")],
    );
    let variables = [("x", "Text", "local"), ("y", "Text", "output")];
    let report = run(&wire(&variables, vec![tried, after]), vec![]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.log.entries.len(), 2);
    let [caught] = &report.caught[..] else {
        panic!("one Try");
    };
    assert_eq!((caught.failed, caught.gave_up), (2, 1));
    assert_eq!((&caught.step, caught.failure), (&id("js"), Failure::Script));
    assert!(matches!(
        caught.script_problem,
        Some(ScriptProblem::Threw { .. })
    ));
    assert_eq!(report.script_problem, None);
}

fn a_stop_ends_a_script_at_once() {
    let step = script(
        "js",
        "console.log('began'); while (true) {}",
        300,
        &[],
        &[("x", "Text", &[], "x")],
    );
    let wire = wire(&[("x", "Text", "output")], vec![step]);
    let stop = StopSignal::default();
    let runner = ScriptRunner::this_program().unwrap();
    let began = Instant::now();
    let report = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(700));
            stop.stop();
        });
        run_in(&wire, vec![], &stop, Some(&runner))
    });
    assert_eq!(report.terminal, Terminal::Stopped);
    assert_eq!(report.script_problem, None);
    assert_eq!(report.log.entries.len(), 1);
    assert!(began.elapsed() < Duration::from_secs(5));
}

fn the_time_of_the_step_is_its_limit() {
    let step = script("js", "while (true) {}", 1, &[], &[("x", "Text", &[], "x")]);
    let report = run(&wire(&[("x", "Text", "output")], vec![step]), vec![]);
    assert_eq!(failed(&report), &ScriptProblem::TimeLimit);
}

fn nothing_runs_without_a_runner() {
    let first = script(
        "first",
        "return { x: 'a' }",
        10,
        &[],
        &[("x", "Text", &[], "x")],
    );
    let wire = wire(&[("x", "Text", "output")], vec![first]);
    let report = run_in(&wire, vec![], &StopSignal::default(), None);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::NoScripts));
    assert_eq!(report.rejected_node, Some(id("first")));
    assert!(report.events.is_empty());
    assert!(is_supported("script.javascript", 2) && !is_supported("script.javascript", 1));
    assert!(needs_script("script.javascript", 2) && needs_host("script.javascript", 2));

    let broken = ScriptRunner::new("no-such-program".into());
    let report = run_in(&wire, vec![], &StopSignal::default(), Some(&broken));
    assert_eq!(report.terminal, Terminal::Failed(Failure::Script));
    assert_eq!(report.script_problem, Some(ScriptProblem::CannotStart));
}

/// A script has no rights, so nothing outside changes when a form tries it.
fn a_preview_runs_the_script() {
    let first = script(
        "first",
        "return { x: 'a' }",
        10,
        &[],
        &[("x", "Text", &[], "x")],
    );
    let code = "return { y: input.x + 'b' }";
    let second = script(
        "js",
        code,
        10,
        &[("x", "x", "Text")],
        &[("y", "Text", &[], "y")],
    );
    let wire = wire(
        &[("x", "Text", "local"), ("y", "Text", "output")],
        vec![first, second],
    );
    let key = run_key(&wire);
    let runner = ScriptRunner::this_program().unwrap();
    let host = Host {
        script: Some(&runner),
        ..Host::default()
    };
    let request = Request {
        workflow: &wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: key.generation,
        inputs: &HashMap::new(),
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    };
    let mut kept = StepPreview::default();
    let report = preview_step(request, host, &id("js"), 0, &mut kept, &|_| {}).report;
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(matches!(&report.outputs[..], [(_, Value::Text(y))] if y == "ab"));
}
