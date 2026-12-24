//! Lookup version 2 in whole runs.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use tables::*;
use typed::*;

struct Memory(String);

impl FileHost for Memory {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok(self.0.clone().into_bytes())
    }
}

const PRICES: &str = "Code,Price,Note\nA1,\"1.200,5\",first\nb2,30,\nC3,x,third\nB2,45,again\n";

fn run(csv: &str, steps: Vec<Json>, wanted: Option<&str>) -> RunReport {
    let mut body = vec![read("read", "a.csv", "raw")];
    body.extend(steps);
    let mut variables = vec![
        ("raw", "DataTable", "local"),
        ("groups", "DataTable", "local"),
        ("found", "Text", "output"),
    ];
    if wanted.is_some() {
        variables.push(("wanted", "Text", "input"));
    }
    Run {
        wire: &wire(&variables, body),
        columns: &[],
        files: &Memory(csv.to_owned()),
        stop: &StopSignal::default(),
        inputs: wanted
            .map(|text| (id("wanted"), Value::Text(text.to_owned())))
            .into_iter()
            .collect(),
    }
    .report()
}

fn found(report: &RunReport) -> &str {
    assert_eq!(report.terminal, Terminal::Succeeded);
    match &report.outputs[..] {
        [(name, Value::Text(text))] if *name == id("found") => text,
        _ => panic!("one text"),
    }
}

fn by_code(value: Json, ignore_case: bool, ends: (&str, Option<&str>, &str)) -> Json {
    let rules = [rule("raw", "Code", &text(ignore_case), "eq", &[value])];
    typed_lookup("look", "raw", "all", &rules, ends, "found")
}

#[test]
fn a_lookup_gives_the_cell_of_the_row_that_fits() {
    let wanted = || from("wanted");
    let cases = [
        ("A1", false, ("Price", None, "refuse"), Ok("1.200,5")),
        ("a1", false, ("Price", None, "refuse"), Err(Failure::NoRow)),
        ("a1", false, ("Price", Some("0"), "refuse"), Ok("0")),
        ("a1", false, ("Price", Some(""), "refuse"), Ok("")),
        ("a1", true, ("Price", None, "refuse"), Ok("1.200,5")),
        (
            "b2",
            true,
            ("Price", None, "refuse"),
            Err(Failure::SeveralRows),
        ),
        // An empty cell of the row that fits is the answer, not "no row".
        ("b2", true, ("Note", Some("0"), "first"), Ok("")),
        ("b2", false, ("Price", None, "refuse"), Ok("30")),
        ("B2", false, ("Price", None, "refuse"), Ok("45")),
    ];
    for (code, ignore_case, ends, expected) in cases {
        let report = run(
            PRICES,
            vec![by_code(wanted(), ignore_case, ends)],
            Some(code),
        );
        match expected {
            Ok(text) => assert_eq!(found(&report), text, "{code} {ends:?}"),
            Err(failure) => {
                assert_eq!(
                    report.terminal,
                    Terminal::Failed(failure),
                    "{code} {ends:?}"
                );
                assert_eq!(report.rejected_node, Some(id("look")));
                assert!(report.outputs.is_empty());
            }
        }
    }
}

#[test]
fn rules_compare_numbers_and_count_the_cells_that_do_not_fit() {
    let price = number(",", ".");
    let rules = [
        rule("raw", "Price", &price, "gt", &[typed("100")]),
        rule("raw", "Code", &text(false), "eq", &[typed("C3")]),
    ];
    for (rule_match, ends, expected) in [
        ("any", ("Code", None, "first"), Some("A1")),
        ("any", ("Code", None, "refuse"), None),
        ("all", ("Code", Some("-"), "refuse"), Some("-")),
    ] {
        let step = typed_lookup("look", "raw", rule_match, &rules, ends, "found");
        let report = run(PRICES, vec![step], None);
        match expected {
            Some(text) => assert_eq!(found(&report), text),
            None => assert_eq!(report.terminal, Terminal::Failed(Failure::SeveralRows)),
        }
        if expected.is_some() {
            let cells = &report.cells[0].keys;
            let counts: Vec<_> = cells
                .iter()
                .map(|key| (key.column.as_str(), key.empty, key.unfit))
                .collect();
            assert_eq!(counts, [("Price", 0, 1), ("Code", 0, 0)]);
        }
    }
}

#[test]
fn a_whole_number_of_a_group_can_be_given_and_used_again() {
    let count = work("raw", "Rows", "count_rows", None);
    let group = typed_group(
        "group",
        "raw",
        &[("Code", true, false)],
        ["share", "refuse"],
        &[count],
        "groups",
    );
    let rules = [rule("groups", "Code", &text(true), "eq", &[typed("B2")])];
    let look = typed_lookup(
        "look",
        "groups",
        "all",
        &rules,
        ("Rows", None, "refuse"),
        "found",
    );
    assert_eq!(found(&run(PRICES, vec![group, look], None)), "2");
}

#[test]
fn a_missing_column_and_a_long_cell_are_named() {
    let first = |ends| by_code(typed("A1"), false, ends);
    let report = run(
        "Code,Other\nA1,1\n",
        vec![first(("Price", None, "refuse"))],
        None,
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    assert_eq!(report.refused_column.as_deref(), Some("Price"));
    for (length, ended) in [
        (8192, Terminal::Succeeded),
        (8193, Terminal::Failed(Failure::Limit)),
    ] {
        let csv = format!("Code,Price\nA1,{}\n", "x".repeat(length));
        let report = run(&csv, vec![first(("Price", None, "refuse"))], None);
        assert_eq!(report.terminal, ended, "{length}");
    }
    let empty = run("Code,Price\n", vec![first(("Price", None, "first"))], None);
    assert_eq!(empty.terminal, Terminal::Failed(Failure::NoRow));
}

#[test]
fn a_text_that_was_found_is_a_value_of_the_next_step() {
    let mut look = by_code(typed("C3"), false, ("Note", None, "refuse"));
    look["outputs"]["value"] = json!("note");
    let trim = step(
        "trim",
        "text.case",
        json!({"text": from("note"), "mode": literal("Text", json!("upper"))}),
        json!({"text": "found"}),
    );
    let variables = [
        ("raw", "DataTable", "local"),
        ("note", "Text", "local"),
        ("found", "Text", "output"),
    ];
    let report = Run {
        wire: &wire(&variables, vec![read("read", "a.csv", "raw"), look, trim]),
        columns: &[],
        files: &Memory(PRICES.to_owned()),
        stop: &StopSignal::default(),
        inputs: [].into(),
    }
    .report();
    assert_eq!(found(&report), "THIRD");
}
