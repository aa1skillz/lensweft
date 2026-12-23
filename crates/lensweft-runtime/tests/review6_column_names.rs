//! Review of column names in saved table steps, as a run reads them.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use tables::*;

struct Memory(Vec<(&'static str, String)>);

impl FileHost for Memory {
    fn grants(&self, _: &RunKey, claim: FileClaim<'_>) -> bool {
        self.0.iter().any(|(path, _)| Some(*path) == claim.path)
    }

    fn content(
        &self,
        read: FileRead<'_>,
        _: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        check()?;
        let file = self.0.iter().find(|(path, _)| *path == read.path);
        Ok(file.ok_or(ReadError::Denied)?.1.clone().into_bytes())
    }
}

fn run(first: &str, second: &str, step: Json) -> RunReport {
    let variables = [
        ("a", "DataTable", "local"),
        ("b", "DataTable", "local"),
        ("out", "DataTable", "output"),
        ("rest", "DataTable", "output"),
    ];
    let steps = vec![
        read("read_a", "a.csv", "a"),
        read("read_b", "b.csv", "b"),
        step,
    ];
    Run {
        wire: &wire(&variables, steps),
        columns: &[],
        files: &Memory(vec![("a.csv", first.into()), ("b.csv", second.into())]),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

fn named(serial: u8, name: &str) -> String {
    format!("column_p_{serial:016x}:{name}")
}

fn join(pairs_of: &[(&str, &str)]) -> Json {
    step(
        "step",
        "data.join",
        json!({"left":from("a"),"right":from("b"),"keys":pairs("a", "b", pairs_of),
            "mode":literal("Text", json!("inner")),
            "cardinality":literal("Text", json!("one_to_one"))}),
        json!({"table":"out","unmatched":"rest"}),
    )
}

fn deduplicate(names: &[&str]) -> Json {
    step(
        "step",
        "data.deduplicate",
        json!({"table":from("a"),"keys":keys("a", names),
            "policy":literal("Text", json!("keep_first"))}),
        json!({"table":"out","duplicates":"rest"}),
    )
}

/// One identity of one schema revision has one name. A file that gives it two
/// was changed by hand, and no run can tell which column was meant.
#[test]
fn one_identity_with_two_names_in_a_step_is_refused() {
    let (city, state) = (named(7, "city"), named(7, "state"));
    let (left, right) = (named(8, "city"), named(9, "state"));
    let steps = [
        (
            "filter",
            filter(
                "step",
                "a",
                &[(&city, "eq", "Hue"), (&state, "eq", "paid")],
                "out",
            ),
        ),
        (
            "sort",
            sort("step", "a", &[(&city, "asc"), (&state, "asc")], "out"),
        ),
        (
            "group",
            group("step", "a", &[&city, &state], "count", "out"),
        ),
        ("deduplicate", deduplicate(&[&city, &state])),
        ("join", join(&[(&city, &left), (&state, &right)])),
    ];
    let accepted: Vec<_> = steps
        .into_iter()
        .filter(|(_, step)| {
            let report = run(
                "city,state\nHue,paid\n",
                "city,state\nHue,paid\n",
                step.clone(),
            );
            !matches!(report.terminal, Terminal::Rejected(_))
        })
        .map(|(name, _)| name)
        .collect();
    assert!(
        accepted.is_empty(),
        "ran with two names for one identity: {accepted:?}"
    );
}

/// Every step kind finds exactly the named header, whatever the name holds.
#[test]
fn unusual_names_are_matched_exactly_by_every_step() {
    let longest = "é".repeat(40);
    for name in [
        "a:b",
        ":",
        "::x",
        "say \"hi\"",
        "back\\slash",
        " padded ",
        "a,b",
        "Ngày\u{301}",
        "\u{202e}evil\u{202c}",
        "\u{200b}",
        "column_p_0000000000000007:x",
        &longest,
    ] {
        let header = format!("\"{}\"", name.replace('"', "\"\""));
        let first = format!("{header},left\nk,1\n");
        let second = format!("{header},right\nk,2\n");
        let key = named(7, name);
        for (kind, step) in [
            ("filter", filter("step", "a", &[(&key, "eq", "k")], "out")),
            ("sort", sort("step", "a", &[(&key, "asc")], "out")),
            ("group", group("step", "a", &[&key], "count", "out")),
            ("deduplicate", deduplicate(&[&key])),
            ("join", join(&[(&key, &key)])),
        ] {
            let report = run(&first, &second, step.clone());
            assert_eq!(report.terminal, Terminal::Succeeded, "{kind} {name:?}");
            assert!(
                output(&report, "out")[0].starts_with(name),
                "{kind} {name:?}"
            );
            // The same step on a file with nearly this name.
            let other = format!("{}x\"", &header[..header.len() - 1]);
            let report = run(&format!("{other},left\nk,1\n"), &second, step);
            assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
            assert_eq!(report.refused_column.as_deref(), Some(name));
        }
    }
}

/// Composed and decomposed accents and a change of case are other names.
#[test]
fn names_that_only_look_alike_are_refused() {
    for (saved, header) in [
        ("\u{e9}", "e\u{301}"),
        ("City", "city"),
        ("city", "\u{200b}city"),
    ] {
        let step = sort("step", "a", &[(&named(7, saved), "asc")], "out");
        let report = run(&format!("{header}\nHue\n"), "x\n1\n", step);
        assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
        assert_eq!(report.refused_column.as_deref(), Some(saved));
    }
}

/// Malformed tokens carry no name, so the run asks for the columns again.
#[test]
fn a_damaged_token_is_never_read_as_a_name() {
    for token in [
        "column_p_0000000000000007",
        "column_p_0000000000000007:",
        "column_p_0000000000000007: ",
        "column_p_000000000000000G:city",
        "column_p_00000000000000007:city",
        "column_q_0000000000000007:city",
        "COLUMN_p_0000000000000007:city",
        "city",
        ":city",
    ] {
        let step = sort("step", "a", &[(token, "asc")], "out");
        let report = run("city\nHue\n", "x\n1\n", step);
        assert_eq!(
            report.terminal,
            Terminal::Rejected(Failure::UnknownColumn),
            "{token}"
        );
        assert!(report.outputs.is_empty() && report.refused_column.is_none());
    }
}
