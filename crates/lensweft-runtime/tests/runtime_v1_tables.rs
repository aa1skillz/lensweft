//! The saved table steps, fed by csv.read through a host that holds the bytes.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::{workflow::column_identity::ColumnRef, Scalar};
use lensweft_runtime::{limits::*, runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use tables::*;

/// Paths are names in a map, so these tests open no file.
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

const ORDERS: &str = "city,item,state\nHue,pen,paid\nDa Nang,ink,open\nHue,ink,paid\n\
    Can Tho,pen,paid\nHue,pen,open\n";

/// Runs one step on `ORDERS` in `a` and, for Join, a second file in `b`.
fn run_step(second: &str, body: Vec<Json>, columns: &[(ColumnRef, String)]) -> RunReport {
    let mut steps = vec![read("read_a", "a.csv", "a")];
    let mut variables = vec![
        ("a", "DataTable", "local"),
        ("out", "DataTable", "output"),
        ("rest", "DataTable", "output"),
    ];
    if !second.is_empty() {
        steps.push(read("read_b", "b.csv", "b"));
        variables.push(("b", "DataTable", "local"));
    }
    steps.extend(body);
    Run {
        wire: &wire(&variables, steps),
        columns,
        files: &Memory(vec![("a.csv", ORDERS.into()), ("b.csv", second.into())]),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

fn names(table: &str, columns: &[&str]) -> Vec<(ColumnRef, String)> {
    columns
        .iter()
        .map(|name| (column(table, name), (*name).to_owned()))
        .collect()
}

fn orders() -> Vec<(ColumnRef, String)> {
    names("a", &["city", "item", "state"])
}

#[test]
fn filter_keeps_rows_that_match_every_rule_as_exact_text() {
    let filtered = |rules: &[(&str, &str, &str)]| {
        let report = run_step("", vec![filter("step", "a", rules, "out")], &orders());
        assert_eq!(report.terminal, Terminal::Succeeded);
        output(&report, "out").split_off(1)
    };
    assert_eq!(
        filtered(&[("state", "eq", "paid"), ("city", "ne", "Hue")]),
        ["Can Tho|pen|paid"]
    );
    assert_eq!(
        filtered(&[("city", "starts_with", "Da"), ("item", "contains", "n")]),
        ["Da Nang|ink|open"]
    );
    assert!(filtered(&[("state", "eq", "Paid")]).is_empty());
}

#[test]
fn validate_splits_the_rows_and_loses_none() {
    let step = step(
        "step",
        "data.validate",
        json!({"table":from("a"),"schema":rules("a", &[("state", "eq", "paid")])}),
        json!({"valid":"out","errors":"rest"}),
    );
    let report = run_step("", vec![step], &orders());
    assert_eq!(
        output(&report, "out"),
        [
            "city|item|state",
            "Hue|pen|paid",
            "Hue|ink|paid",
            "Can Tho|pen|paid"
        ]
    );
    assert_eq!(
        output(&report, "rest"),
        ["city|item|state", "Da Nang|ink|open", "Hue|pen|open"]
    );
}

#[test]
fn sort_is_stable_in_both_directions_and_follows_key_order() {
    let sorted = |keys: &[(&str, &str)]| {
        let report = run_step("", vec![sort("step", "a", keys, "out")], &orders());
        output(&report, "out").split_off(1)
    };
    assert_eq!(
        sorted(&[("city", "desc")]),
        [
            "Hue|pen|paid",
            "Hue|ink|paid",
            "Hue|pen|open",
            "Da Nang|ink|open",
            "Can Tho|pen|paid"
        ]
    );
    assert_eq!(
        sorted(&[("item", "asc"), ("state", "desc")]),
        [
            "Hue|ink|paid",
            "Da Nang|ink|open",
            "Hue|pen|paid",
            "Can Tho|pen|paid",
            "Hue|pen|open"
        ]
    );
}

#[test]
fn group_counts_rows_in_first_seen_order_as_integers() {
    let report = run_step(
        "",
        vec![group("step", "a", &["city"], "orders", "out")],
        &orders(),
    );
    assert_eq!(
        output(&report, "out"),
        ["city|orders", "Hue|3", "Da Nang|1", "Can Tho|1"]
    );
    let Value::Table(table) = &report.outputs[0].1 else {
        panic!()
    };
    let types: Vec<_> = table.columns().map(|c| c.ty).collect();
    assert_eq!(types, [Scalar::Text, Scalar::Integer]);
}

#[test]
fn group_refuses_a_count_named_like_a_key() {
    let report = run_step(
        "",
        vec![group("step", "a", &["city"], "city", "out")],
        &orders(),
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::ColumnCollision));
    assert_eq!(report.rejected_node, Some(id("step")));
    assert!(report.outputs.is_empty());
}

#[test]
fn deduplicate_keeps_the_first_row_and_reports_the_others() {
    let step = step(
        "step",
        "data.deduplicate",
        json!({"table":from("a"),"keys":keys("a", &["city", "item"]),
            "policy":literal("Text", json!("keep_first"))}),
        json!({"table":"out","duplicates":"rest"}),
    );
    let report = run_step("", vec![step], &orders());
    assert_eq!(
        output(&report, "out"),
        [
            "city|item|state",
            "Hue|pen|paid",
            "Da Nang|ink|open",
            "Hue|ink|paid",
            "Can Tho|pen|paid"
        ]
    );
    assert_eq!(output(&report, "rest"), ["city|item|state", "Hue|pen|open"]);
}

fn join_orders(second: &str, left: &[&str], right: &[&str]) -> RunReport {
    let named: Vec<_> = left.iter().copied().zip(right.iter().copied()).collect();
    let step = step(
        "step",
        "data.join",
        json!({"left":from("a"),"right":from("b"),"keys":pairs("a", "b", &named),
            "mode":literal("Text", json!("inner")),
            "cardinality":literal("Text", json!("one_to_one"))}),
        json!({"table":"out","unmatched":"rest"}),
    );
    let mut columns = orders();
    columns.extend(names("b", right));
    run_step(second, vec![step], &columns)
}

#[test]
fn join_matches_one_to_one_and_reports_rows_without_a_partner() {
    let report = join_orders(
        "town,thing,status,price\nHue,ink,paid,7\nHue,pen,paid,5\nVinh,pen,paid,9\n",
        &["city", "item", "state"],
        &["town", "thing", "status"],
    );
    assert_eq!(
        output(&report, "out"),
        ["city|item|state|price", "Hue|pen|paid|5", "Hue|ink|paid|7"]
    );
    assert_eq!(
        output(&report, "rest"),
        [
            "side|row_id|reason",
            "left|2|no_match",
            "left|4|no_match",
            "left|5|no_match",
            "right|3|no_match"
        ]
    );
}

#[test]
fn join_refuses_a_repeated_key_and_a_repeated_column_name() {
    let repeated = join_orders("town,price\nHue,1\n", &["city"], &["town"]);
    assert_eq!(repeated.terminal, Terminal::Failed(Failure::DuplicateKey));
    let clash = join_orders(
        "town,thing,status,item\nHue,pen,paid,x\n",
        &["city", "item", "state"],
        &["town", "thing", "status"],
    );
    assert_eq!(clash.terminal, Terminal::Failed(Failure::ColumnCollision));
    for report in [repeated, clash] {
        assert_eq!(report.rejected_node, Some(id("step")));
        assert!(report.outputs.is_empty());
    }
}

#[test]
fn a_column_the_host_cannot_name_refuses_before_any_step() {
    let steps = || vec![filter("step", "a", &[("state", "eq", "paid")], "out")];
    let mut twice = orders();
    twice.push((column("a", "state"), "other".into()));
    for columns in [vec![], names("a", &["city"]), names("b", &["state"]), twice] {
        let report = run_step("", steps(), &columns);
        assert_eq!(report.terminal, Terminal::Rejected(Failure::UnknownColumn));
        assert_eq!(report.rejected_node, Some(id("step")));
        assert!(report.events.is_empty());
    }
}

#[test]
fn a_file_without_the_named_column_fails_at_the_step_that_needs_it() {
    let columns = [(column("a", "state"), "STATE".to_owned())];
    let report = run_step(
        "",
        vec![filter("step", "a", &[("state", "eq", "paid")], "out")],
        &columns,
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    assert_eq!(report.rejected_node, Some(id("step")));
    assert_eq!(report.refused_column.as_deref(), Some("STATE"));
    assert!(report.outputs.is_empty());
}

/// The token that a step saves for a column with this name.
fn named(name: &str) -> String {
    format!("column_p_00000000000000af:{name}")
}

#[test]
fn a_saved_name_runs_without_the_session_that_defined_it() {
    let (city, state) = (named("city"), named("state"));
    let steps = vec![
        filter("filter", "a", &[(&state, "eq", "paid")], "rest"),
        sort("sort", "rest", &[(&city, "asc")], "out"),
    ];
    let report = run_step("", steps, &[]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.refused_column, None);
    assert_eq!(
        output(&report, "out"),
        [
            "city|item|state",
            "Can Tho|pen|paid",
            "Hue|pen|paid",
            "Hue|ink|paid"
        ]
    );
}

#[test]
fn a_saved_name_is_never_replaced_by_a_position_or_a_similar_name() {
    for name in ["State", "state ", "1", "status"] {
        let step = filter("step", "a", &[(&named(name), "eq", "paid")], "out");
        let report = run_step("", vec![step], &[]);
        assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
        assert_eq!(report.rejected_node, Some(id("step")));
        assert_eq!(report.refused_column.as_deref(), Some(name));
        assert!(report.outputs.is_empty());
    }
    // A host that knows another name for the same identity is no tie-breaker.
    let token = named("state");
    let step = filter("step", "a", &[(&token, "eq", "paid")], "out");
    let report = run_step("", vec![step], &[(column("a", &token), "city".into())]);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::UnknownColumn));
}

/// A step with one name too long to save. The other names do not tell which
/// column that is, so nothing runs until the host names it.
#[test]
fn a_step_that_lacks_one_name_is_refused_before_any_step() {
    let (city, bare) = (named("city"), "column_p_00000000000000b0");
    let steps = [
        filter(
            "step",
            "a",
            &[(&city, "eq", "Hue"), (bare, "eq", "paid")],
            "out",
        ),
        sort("step", "a", &[(&city, "asc"), (bare, "asc")], "out"),
        group("step", "a", &[&city, bare], "count", "out"),
        step(
            "step",
            "data.deduplicate",
            json!({"table":from("a"),"keys":keys("a", &[&city, bare]),
                "policy":literal("Text", json!("keep_first"))}),
            json!({"table":"out","duplicates":"rest"}),
        ),
    ];
    for step in steps {
        let report = run_step("", vec![step.clone()], &[]);
        assert_eq!(report.terminal, Terminal::Rejected(Failure::UnknownColumn));
        assert!(report.outputs.is_empty());
        let host = [(column("a", bare), "state".to_owned())];
        assert_eq!(
            run_step("", vec![step], &host).terminal,
            Terminal::Succeeded
        );
    }
    let join = step(
        "step",
        "data.join",
        json!({"left":from("a"),"right":from("b"),"keys":pairs("a", "b", &[(&city, bare)]),
            "mode":literal("Text", json!("inner")),
            "cardinality":literal("Text", json!("one_to_one"))}),
        json!({"table":"out","unmatched":"rest"}),
    );
    let report = run_step("city,zone\nHue,1\n", vec![join], &[]);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::UnknownColumn));
}

/// Undo can bring back a step whose identities were issued a second time after
/// reopening. Each step reads the column its own name says; a host that knows
/// another name for that identity refuses the step.
#[test]
fn two_steps_with_one_identity_each_use_their_own_name() {
    let (item, state) = (named("item"), named("state"));
    let body = || {
        vec![
            filter("one", "a", &[(&item, "eq", "ink")], "out"),
            filter("two", "a", &[(&state, "eq", "open")], "rest"),
        ]
    };
    let report = run_step("", body(), &[]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(
        output(&report, "out")[1..],
        ["Da Nang|ink|open", "Hue|ink|paid"]
    );
    assert_eq!(
        output(&report, "rest")[1..],
        ["Da Nang|ink|open", "Hue|pen|open"]
    );
    let host = [(column("a", &state), "state".to_owned())];
    let report = run_step("", body(), &host);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::UnknownColumn));
}

#[test]
fn join_names_the_missing_column_of_either_side() {
    let second = "city,zone\nHue,centre\n";
    for (left, right, missing) in [("city", "town", "town"), ("town", "city", "town")] {
        let step = step(
            "step",
            "data.join",
            json!({"left":from("a"),"right":from("b"),
                "keys":pairs("a", "b", &[(&named(left), &named(right))]),
                "mode":literal("Text", json!("inner")),
                "cardinality":literal("Text", json!("one_to_one"))}),
            json!({"table":"out","unmatched":"rest"}),
        );
        let report = run_step(second, vec![step], &[]);
        assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
        assert_eq!(report.refused_column.as_deref(), Some(missing));
    }
}

/// 1,000 columns and 999 rows of empty cells.
fn many_cells() -> String {
    let names: Vec<_> = (0..1000).map(|n| format!("c{n}")).collect();
    let empty = format!("{}\n", ",".repeat(999));
    format!("{}\n{}", names.join(","), empty.repeat(999))
}

fn on_many_cells(steps: Vec<Json>) -> RunReport {
    Run {
        wire: &wire(
            &[("a", "DataTable", "local"), ("out", "DataTable", "output")],
            steps,
        ),
        columns: &names("a", &["c0"]),
        files: &Memory(vec![("a.csv", many_cells())]),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

#[test]
fn repeated_tables_use_up_the_size_budget_of_the_run() {
    let report = on_many_cells(
        (0..24)
            .map(|i| read(&format!("copy{i}"), "a.csv", "out"))
            .collect(),
    );
    let Terminal::Failed(Failure::OverLimit(excess)) = report.terminal else {
        panic!("{:?}", report.terminal);
    };
    assert_eq!(
        (excess.what, excess.limit),
        (Quantity::RunData, MAX_RUN_DATA as u64)
    );
    // At most one table more than allowed.
    assert!(excess.found > excess.limit && excess.found < excess.limit + 30_000_000);
    assert!(report.rejected_node.unwrap().as_str().starts_with("copy"));
    assert!(report.outputs.is_empty());
}

#[test]
fn a_step_that_only_passes_rows_on_costs_no_second_copy() {
    let mut steps = vec![read("read", "a.csv", "a")];
    steps.extend((0..40).map(|i| filter(&format!("copy{i}"), "a", &[("c0", "ne", "x")], "out")));
    let report = on_many_cells(steps);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(output(&report, "out").len(), 1000);
}
