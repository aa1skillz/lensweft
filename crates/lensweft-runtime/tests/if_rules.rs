//! An If that looks at values itself: the comparisons of a filter, for the
//! variables of the workflow.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use tables::*;

struct Memory;

impl FileHost for Memory {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok("Amount,Town\n\"1.200,5\",Huế\n7,Hà Nội\n,Huế\n".into())
    }
}

fn number() -> Json {
    json!({"kind":"number","decimal":",","group":"."})
}

fn words(ignore_case: bool) -> Json {
    json!({"kind":"text","ignore_case":ignore_case})
}

fn day() -> Json {
    json!({"kind":"date","pattern":"dd/MM/yyyy"})
}

fn rule(source: &str, compare: Json, op: &str, values: &[&str]) -> Json {
    let values = values.iter().map(|value| match value.strip_prefix('$') {
        Some(id) => json!({"kind":"variable","id":id}),
        None => json!({"kind":"literal","value":value}),
    });
    json!({"source":source,"compare":compare,"op":op,"values":values.collect::<Vec<_>>()})
}

fn log(node: &str, message: &str) -> Json {
    step(
        node,
        "system.log",
        json!({"message":literal("Text", json!(message))}),
        json!({}),
    )
}

fn choose(all: bool, rules: &[Json], then: Vec<Json>, other: Vec<Json>) -> Json {
    json!({"id":"if","kind":"if","version":2,"then":then,"else":other,
        "condition":{"kind":"rules","match":if all {"all"} else {"any"},"rules":rules}})
}

fn run(body: Vec<Json>, inputs: &[(&str, Value)]) -> RunReport {
    let variables = [
        ("given", "Text", "input"),
        ("blank", "Text", "input"),
        ("limit", "Integer", "input"),
        ("when", "Date", "input"),
        ("flag", "Boolean", "input"),
        ("raw", "DataTable", "local"),
        ("row", "Text", "local"),
        ("amount", "Text", "local"),
        ("town", "Text", "local"),
        ("made", "Text", "local"),
    ];
    let given = |(name, value): &(&str, Value)| {
        let value = match value {
            Value::Text(text) => Value::Text(text.clone()),
            Value::Integer(number) => Value::Integer(*number),
            Value::Date(date) => Value::Date(*date),
            Value::Boolean(flag) => Value::Boolean(*flag),
            _ => unreachable!(),
        };
        (id(name), value)
    };
    // The host gives what the workflow reads and nothing else.
    let words = serde_json::to_string(&body).unwrap();
    let read = |(name, _): &&(&str, Value)| words.contains(&format!("\"{name}\""));
    Run {
        wire: &wire(&variables, body),
        columns: &[],
        files: &Memory,
        stop: &StopSignal::default(),
        inputs: inputs
            .iter()
            .filter(read)
            .map(given)
            .collect::<HashMap<_, _>>(),
    }
    .report()
}

fn said(report: &RunReport) -> Vec<&str> {
    let entries = report.log.entries.iter();
    entries.map(|entry| entry.text.as_str()).collect()
}

fn inputs() -> Vec<(&'static str, Value)> {
    let date = lensweft_editor::Date::from_wire("2026-12-24").unwrap();
    vec![
        ("given", Value::Text("1.200,5".into())),
        ("blank", Value::Text(String::new())),
        ("limit", Value::Integer(-5)),
        ("when", Value::Date(date)),
        ("flag", Value::Boolean(true)),
    ]
}

fn holds(all: bool, rules: &[Json]) -> Result<bool, Box<RunReport>> {
    let body = vec![choose(
        all,
        rules,
        vec![log("a", "yes")],
        vec![log("b", "no")],
    )];
    let report = run(body, &inputs());
    if report.terminal != Terminal::Succeeded {
        return Err(Box::new(report));
    }
    let answer = said(&report) == ["yes"];
    assert!(answer || said(&report) == ["no"]);
    Ok(answer)
}

#[test]
fn each_kind_of_value_is_read_in_the_way_of_the_rule() {
    for (expected, rule) in [
        (true, rule("given", number(), "gt", &["1200"])),
        (false, rule("given", number(), "gt", &["1200.5"])),
        (true, rule("given", number(), "eq", &["1200.50"])),
        (
            true,
            rule("given", number(), "between", &["$limit", "2000"]),
        ),
        (false, rule("given", words(false), "is_empty", &[])),
        (true, rule("given", words(false), "starts_with", &["1."])),
        (
            true,
            rule("given", words(true), "one_of", &["x", "1.200,5"]),
        ),
        // A whole number and a date are what they are, whatever the rule says
        // about signs and patterns.
        (true, rule("limit", number(), "lt", &["-4.5"])),
        (true, rule("when", day(), "ge", &["2026-12-24"])),
        (false, rule("when", day(), "ne", &["$when"])),
    ] {
        let said = holds(true, std::slice::from_ref(&rule));
        assert_eq!(said.map_err(|r| r.terminal), Ok(expected), "{rule}");
    }
}

/// Later rules are not read when an earlier one gave the answer. A value that
/// does not fit is never a quiet No.
#[test]
fn rules_are_read_in_order_until_the_answer_is_clear() {
    let yes = || rule("given", words(false), "is_not_empty", &[]);
    let no = || rule("given", words(false), "is_empty", &[]);
    let unfit = || rule("given", day(), "ge", &["2026-01-01"]);
    let answer =
        |all, rules: &[Json]| holds(all, rules).map_err(|r| (r.terminal, r.refused_variable));
    assert_eq!(answer(true, &[yes(), no()]), Ok(false));
    assert_eq!(answer(false, &[no(), yes()]), Ok(true));
    assert_eq!(answer(false, &[no(), no()]), Ok(false));
    assert_eq!(answer(true, &[yes(), yes()]), Ok(true));
    assert_eq!(answer(true, &[no(), unfit()]), Ok(false));
    assert_eq!(answer(false, &[yes(), unfit()]), Ok(true));
    let ended = Err((Terminal::Failed(Failure::UnfitValue), Some(id("given"))));
    assert_eq!(answer(true, &[yes(), unfit()]), ended);
    assert_eq!(answer(false, &[unfit(), yes()]), ended);
    // An empty text to look for is no answer either.
    let empty = rule("given", words(true), "contains", &["$blank"]);
    let ended = Err((Terminal::Failed(Failure::EmptyPattern), Some(id("blank"))));
    assert_eq!(answer(false, &[no(), empty]), ended);
    let report = holds(true, &[unfit()]).unwrap_err();
    assert_eq!(report.rejected_node, Some(id("if")));
    assert!(said(&report).is_empty());
}

#[test]
fn a_loop_over_rows_takes_another_way_for_some_of_them() {
    let cell = |name: &str, item: &str| {
        json!({"column":{"table_id":"raw","provider_id":"p","schema_id":"s","schema_revision":"r",
            "column_id":format!("column_p_0000000000000001:{name}")},"item":item})
    };
    let rules = [
        rule("amount", words(false), "is_not_empty", &[]),
        rule("amount", number(), "ge", &["7"]),
        rule("town", words(true), "eq", &["HUẾ"]),
    ];
    let mut town = cell("Town", "town");
    town["column"]["column_id"] = json!("column_p_0000000000000002:Town");
    let mut every = each(
        "every",
        "raw",
        "row",
        vec![choose(
            true,
            &rules,
            vec![log("a", "large in Huế")],
            vec![log("b", "other")],
        )],
    );
    every["version"] = json!(2);
    every["cells"] = json!([cell("Amount", "amount"), town]);
    let report = run(vec![read("read", "a.csv", "raw"), every], &inputs());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(said(&report), ["large in Huế", "other", "other"]);
}

#[test]
fn rules_that_cannot_be_read_are_refused_before_the_run() {
    let good = || rule("given", number(), "gt", &["1"]);
    let mut cases = vec![
        vec![],
        vec![good(); 33],
        vec![rule("given", number(), "contains", &["1"])],
        vec![rule("given", number(), "gt", &["1,5"])],
        vec![rule("given", number(), "gt", &[])],
        vec![rule("given", number(), "between", &["2", "1"])],
        vec![rule("given", number(), "gt", &["$given"])],
        // Not made before, of a wrong type, or not there at all.
        vec![rule("made", words(false), "is_empty", &[])],
        vec![rule("given", words(false), "eq", &["$made"])],
        vec![rule("flag", words(false), "is_empty", &[])],
        vec![rule("limit", words(false), "is_empty", &[])],
        vec![rule("when", number(), "gt", &["1"])],
        vec![rule("nothing", words(false), "is_empty", &[])],
    ];
    let mut more = good();
    more["more"] = json!(1);
    cases.push(vec![more]);
    assert!(holds(true, &[good()]).is_ok());
    for (index, rules) in cases.into_iter().enumerate() {
        let report = holds(true, &rules).unwrap_err();
        assert!(matches!(report.terminal, Terminal::Rejected(_)), "{index}");
    }
}
