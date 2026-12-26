//! A loop over the rows of a table: the number of the row and the chosen cells
//! are texts for the steps inside.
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

/// `cells` are a column of `table` and the variable that gets it.
fn rows(node: &str, table: &str, item: &str, cells: &[(&str, &str)], body: Vec<Json>) -> Json {
    let mut wire = each(node, table, item, body);
    if !cells.is_empty() {
        let cells = cells.iter().map(|(name, item)| {
            json!({"column":{"table_id":table,"provider_id":"p","schema_id":"s",
                "schema_revision":"r","column_id":token(name)},"item":item})
        });
        wire["version"] = json!(2);
        wire["cells"] = cells.collect();
    }
    wire
}

fn log(node: &str, item: &str) -> Json {
    step(node, "system.log", json!({"message":from(item)}), json!({}))
}

fn run(csv: &str, body: Vec<Json>) -> RunReport {
    let variables = [
        ("raw", "DataTable", "local"),
        ("best", "DataTable", "local"),
        ("row", "Text", "local"),
        ("who", "Text", "local"),
        ("what", "Text", "local"),
        ("inner", "Text", "local"),
    ];
    let body = std::iter::once(read("read", "a.csv", "raw")).chain(body);
    Run {
        wire: &wire(&variables, body.collect()),
        columns: &[],
        files: &Memory(csv.to_owned()),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

fn said(report: &RunReport) -> Vec<&str> {
    let entries = report.log.entries.iter();
    entries.map(|entry| entry.text.as_str()).collect()
}

#[test]
fn each_row_gives_its_number_and_the_chosen_cells() {
    let csv = "Customer,Amount,Town\nAn,10,Huế\n\"Bình, Ltd\",,Hà Nội\nChi,7,Huế\n";
    let cells = [("Town", "what"), ("Customer", "who")];
    let body = vec![log("a", "row"), log("b", "who"), log("c", "what")];
    let report = run(csv, vec![rows("every", "raw", "row", &cells, body)]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let expected = [
        "1",
        "An",
        "Huế",
        "2",
        "Bình, Ltd",
        "Hà Nội",
        "3",
        "Chi",
        "Huế",
    ];
    assert_eq!(said(&report), expected);

    // Without a column there is still the number, and no row is no round.
    let only = |csv| {
        let body = vec![log("a", "row")];
        run(csv, vec![rows("every", "raw", "row", &[], body)])
    };
    assert_eq!(said(&only(csv)), ["1", "2", "3"]);
    let none = only("Customer\n");
    assert_eq!((none.terminal, said(&none).len()), (Terminal::Succeeded, 0));
}

/// A new table in the same variable inside does not change the rounds, and a loop
/// inside goes through its own rows each time.
#[test]
fn the_rows_are_those_from_the_start_of_the_loop() {
    let csv = "Customer,Amount\nAn,1\nBo,2\n";
    let body = vec![
        filter("less", "raw", &[(&token("Customer"), "eq", "Bo")], "best"),
        rows(
            "deep",
            "best",
            "inner",
            &[("Amount", "what")],
            vec![log("b", "what")],
        ),
        log("a", "who"),
    ];
    let report = run(
        csv,
        vec![
            filter("all", "raw", &[(&token("Customer"), "ne", "Chi")], "best"),
            rows("every", "best", "row", &[("Customer", "who")], body),
        ],
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(said(&report), ["2", "An", "2", "Bo"]);
}

#[test]
fn a_missing_column_or_too_many_rows_end_the_run_at_the_loop() {
    let body = || vec![log("a", "row")];
    let report = run(
        "Customer\nAn\n",
        vec![rows("every", "raw", "row", &[("Town", "what")], body())],
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    assert_eq!(report.rejected_node, Some(id("every")));
    assert_eq!(report.refused_column.as_deref(), Some("Town"));

    let csv = |rows: usize| "Customer\n".to_owned() + &"An\n".repeat(rows);
    let every = || vec![rows("every", "raw", "row", &[], body())];
    let report = run(&csv(MAX_LOOP_ITEMS), every());
    assert_eq!(report.terminal, Terminal::Succeeded);
    let report = run(&csv(MAX_LOOP_ITEMS + 1), every());
    assert_eq!(report.terminal, Terminal::Failed(Failure::LoopItemLimit));
    assert_eq!(report.rejected_node, Some(id("every")));
    assert!(said(&report).is_empty(), "nothing has run");
}

/// Nothing outside the loop, and no other table, can use its variables.
#[test]
fn what_a_loop_cannot_give_is_refused_before_the_run() {
    let cells = [("Customer", "who")];
    let fine = rows("every", "raw", "row", &cells, vec![log("a", "who")]);
    let csv = "Customer\nAn\n";
    assert_eq!(run(csv, vec![fine.clone()]).terminal, Terminal::Succeeded);
    let mut cases = vec![
        vec![fine.clone(), log("after", "who")],
        vec![rows("every", "raw", "row", &[("Customer", "row")], vec![])],
        vec![rows("every", "best", "row", &[], vec![])],
        // One column twice.
        vec![rows(
            "every",
            "raw",
            "row",
            &[("Customer", "who"), ("Customer", "what")],
            vec![],
        )],
    ];
    let changes: [&dyn Fn(&mut Json); 6] = [
        &|wire| wire["cells"][0]["column"]["table_id"] = json!("best"),
        &|wire| wire["cells"][0]["item"] = json!("raw"),
        &|wire| wire["cells"][0]["more"] = json!(1),
        &|wire| wire["cells"] = json!([]),
        &|wire| wire["version"] = json!(3),
        &|wire| drop(wire.as_object_mut().unwrap().remove("version")),
    ];
    for change in changes {
        let mut wire = fine.clone();
        change(&mut wire);
        cases.push(vec![wire]);
    }
    for (index, body) in cases.into_iter().enumerate() {
        let report = run(csv, body);
        let refused = matches!(report.terminal, Terminal::Rejected(_));
        assert!(refused, "{index}: {:?}", report.terminal);
    }
}

/// Cells are data of the run, not its texts. They are counted before they are
/// copied, so large ones end the run instead of filling the memory.
#[test]
fn the_cells_count_as_data_of_the_run() {
    let count = || vec![rows("every", "raw", "row", &[("Note", "what")], vec![])];
    let line = |bytes: usize| "x".repeat(bytes) + "\n";
    let usual = "Note\n".to_owned() + &line(200).repeat(MAX_LOOP_ITEMS);
    assert_eq!(run(&usual, count()).terminal, Terminal::Succeeded);

    // One loop inside the other over 100 cells of 100 KB: 10 MB for the outer
    // one, and again for each of its rounds.
    let large = "Note\n".to_owned() + &line(100_000).repeat(100);
    let inner = rows("second", "raw", "inner", &[("Note", "who")], vec![]);
    let outer = rows("every", "raw", "row", &[("Note", "what")], vec![inner]);
    let report = run(&large, vec![outer]);
    let over = matches!(report.terminal, Terminal::Failed(Failure::OverLimit(_)));
    assert!(over, "{:?}", report.terminal);
}

#[test]
fn jumps_through_an_if_only_affect_the_inner_row_loop() {
    for (kind, expected) in [
        ("break", vec!["1", "An", "1", "Bo"]),
        ("continue", vec!["1", "2", "An", "1", "2", "Bo"]),
    ] {
        let branch = json!({"id":"choose","kind":"if","version":2,
            "condition":literal("Boolean",json!(true)),
            "then":[{"id":"jump","kind":kind,"version":1}],"else":[]});
        let inner = rows(
            "innerLoop",
            "raw",
            "inner",
            &[],
            vec![log("visit", "inner"), branch, log("skip", "inner")],
        );
        let outer = rows(
            "outerLoop",
            "raw",
            "row",
            &[("Customer", "who")],
            vec![inner, log("kept", "who")],
        );
        let report = run("Customer\nAn\nBo\n", vec![outer]);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(said(&report), expected);
    }
}
