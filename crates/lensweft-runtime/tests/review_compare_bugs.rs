//! Independent review of Compare tables (`data.join` version 3) at 5bf569d9:
//! each test states what the step should do and FAILS there. All data is
//! synthetic. See `review_compare_oracle.rs` for what does agree.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use tables::*;
use typed::{date, number, text, token};

struct Files([String; 2]);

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
        Ok(self.0[usize::from(read.path == "r.csv")]
            .clone()
            .into_bytes())
    }
}

fn pair(name: &str, [left, right]: [Json; 2]) -> Json {
    let column = |table: &str| json!({"table_id":table,"provider_id":"p","schema_id":"s","schema_revision":"r","column_id":token(name)});
    json!({"left":column("l"),"right":column("r"),"compare":{"left":left,"right":right,"ignore_spaces":false}})
}

fn value(name: &str, label: &str, rules: [Json; 2]) -> Json {
    let mut value = pair(name, rules);
    value["label"] = json!(label);
    value["left_name"] = json!(format!("{name} left"));
    value["right_name"] = json!(format!("{name} right"));
    value
}

fn exact() -> [Json; 2] {
    [text(false), text(false)]
}

fn run(left: &str, right: &str, values: &[Json], same: &str) -> RunReport {
    let options = json!({"pairs":[pair("k", exact())],"values":values,"rows":"all",
        "status":{"name":"state","only_left":"left","only_right":"right","same":same}});
    let mut node = step(
        "compare",
        "data.join",
        json!({"left":from("l"),"right":from("r"),"options":literal("JSON", options)}),
        json!({"table":"out"}),
    );
    node["version"] = json!(3);
    let wire = wire(
        &["l", "r", "out"].map(|name| (name, "DataTable", "output")),
        vec![
            read("read1", "l.csv", "l"),
            read("read2", "r.csv", "r"),
            node,
        ],
    );
    Run {
        wire: &wire,
        columns: &[],
        files: &Files([left.into(), right.into()]),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

/// The last cell of each row, or nothing if the step was refused as a whole.
fn states(report: &RunReport) -> Option<Vec<String>> {
    if report.terminal != Terminal::Succeeded {
        return None;
    }
    let rows = output(report, "out").into_iter().skip(1);
    Some(
        rows.map(|row| row.rsplit('|').next().unwrap().to_owned())
            .collect(),
    )
}

/// 5bf569d9 refuses a label that reads like another state, but the step also
/// writes several labels in one cell, with ", " between them. Row 1 differs in
/// two columns and row 2 in none; both read "Amount, Date".
#[test]
fn a_row_with_two_differences_never_reads_like_the_same_row() {
    let values = [value("a", "Amount", exact()), value("d", "Date", exact())];
    let report = run(
        "k,a,d\n1,5,x\n2,5,x",
        "k,a,d\n1,6,y\n2,5,x",
        &values,
        "Amount, Date",
    );
    if let Some(states) = states(&report) {
        assert_ne!(
            states[0], states[1],
            "one row is different and one is the same"
        );
    }
}

/// The same with a column whose own name has a comma, such as "Amount, VND".
#[test]
fn two_labels_never_read_like_a_third_one() {
    let values = [
        value("a", "Amount", exact()),
        value("v", "VND", exact()),
        value("t", "Amount, VND", exact()),
    ];
    let report = run(
        "k,a,v,t\n1,5,5,5\n2,5,5,5",
        "k,a,v,t\n1,6,6,5\n2,5,5,6",
        &values,
        "same",
    );
    if let Some(states) = states(&report) {
        assert_ne!(
            states[0], states[1],
            "other columns are different in each row"
        );
    }
}

/// The right column is read as MM/dd/yyyy and "13/05/2026" is no such date, so
/// that cell cannot be read. The accepted limit says that it is different. The
/// row reads "same", is left out of "different" rows, and nothing counts it.
#[test]
fn a_date_that_only_one_side_can_read_is_not_the_same() {
    let rules = [date("dd/MM/yyyy"), date("MM/dd/yyyy")];
    let csv = "k,d\n1,05/06/2026\n2,13/05/2026";
    let report = run(csv, csv, &[value("d", "Date", rules)], "same");
    assert_eq!(states(&report).unwrap(), ["Date", "Date"]);
}

/// The same for numbers: "1.5" is 1.5 on the left, and no number on the right,
/// where a point stands between thousands.
#[test]
fn a_number_that_only_one_side_can_read_is_not_the_same() {
    let rules = [number(".", ","), number(",", ".")];
    let csv = "k,n\n1,1.234\n2,1.5";
    let report = run(csv, csv, &[value("n", "Amount", rules)], "same");
    assert_eq!(states(&report).unwrap(), ["Amount", "Amount"]);
}
