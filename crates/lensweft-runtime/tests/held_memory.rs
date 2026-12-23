//! What a run holds when its budget is full, for each step that makes rows of
//! its own. One test in this file, because the memory of the whole process is
//! measured.
#![cfg(target_os = "linux")]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/old_workbook.rs"]
mod old_workbook;
#[path = "support/review9.rs"]
mod review9;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use lensweft_runtime::{limits::*, runtime_v1::*};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{cell::Cell, collections::HashMap, time::Duration};
use tables::*;

/// Rows of a long text, a short one and a number.
const ROWS: u16 = 60_000;

fn cells(row: u16) -> [String; 3] {
    [format!("{row:0>129}"), format!("s{row}"), row.to_string()]
}

fn csv() -> String {
    let rows = (0..ROWS).map(|row| cells(row).join(",") + "\n");
    "key,short,number\n".to_owned() + &rows.collect::<String>()
}

fn xlsx() -> Vec<u8> {
    let rows = (0..ROWS).map(|row| {
        let [long, short, number] = cells(row);
        format!(
            r#"<row><c t="inlineStr"><is><t>{long}</t></is></c><c t="str"><v>{short}</v></c><c><v>{number}</v></c></row>"#
        )
    });
    let names = workbook::rows(&[&["key", "short", "number"]]);
    workbook::xlsx(&[("Data", &(names + &rows.collect::<String>()))], &[])
}

fn xls() -> Vec<u8> {
    let texts = (0..ROWS).flat_map(|row| {
        let [long, short, _] = cells(row);
        [long, short]
    });
    let texts: Vec<_> = texts.collect();
    let mut strings = vec!["key", "short", "number"];
    strings.extend(texts.iter().map(String::as_str));
    let mut all: Vec<_> = (0..3)
        .flat_map(|n| old_workbook::shared(0, n, n.into()))
        .collect();
    for row in 0..ROWS {
        let text = 3 + 2 * u32::from(row);
        all.extend(old_workbook::shared(row + 1, 0, text));
        all.extend(old_workbook::shared(row + 1, 1, text + 1));
        all.extend(old_workbook::number(row + 1, 2, 0, row.into()));
    }
    old_workbook::xls(&[("Data", all)], &strings)
}

fn join(node: &str, to: &str) -> Json {
    step(
        node,
        "data.join",
        json!({"left":from("a"),"right":from("b"),"keys":pairs("a", "b", &[("key", "other")]),
            "kind":literal("Text", json!("inner"))}),
        json!({"table":to,"unmatched":"rest"}),
    )
}

#[test]
fn a_full_budget_holds_what_it_says_whatever_made_the_rows() {
    let (csv, xlsx, xls) = (csv(), xlsx(), xls());
    let other = "other\n".to_owned()
        + &(0..ROWS)
            .map(|row| cells(row)[0].clone() + "\n")
            .collect::<String>();
    let files = [
        ("a.csv", csv.as_bytes()),
        ("b.csv", other.as_bytes()),
        ("a.xlsx", &xlsx),
        ("a.xls", &xls),
    ];
    let names: Vec<_> = (0..40).map(|n| format!("t{n}")).collect();
    let columns: Vec<_> = [("a", "key"), ("a", "short"), ("b", "other")]
        .map(|(table, name)| (column(table, name), name.to_owned()))
        .into();
    let book = |path: &str, to: &str| {
        read_from(to, "excel.read_file", literal("FilePath", json!(path)), to)
    };
    type Make<'a> = &'a dyn Fn(&str) -> Json;
    let makers: [(&str, Make<'_>); 5] = [
        ("csv", &|to| read(to, "a.csv", to)),
        ("xlsx", &|to| book("a.xlsx", to)),
        ("xls", &|to| book("a.xls", to)),
        ("group", &|to| {
            group(to, "a", &["key", "short"], "count", to)
        }),
        ("join", &|to| join(to, to)),
    ];
    let limit = (MAX_RUN_DATA / (1024 * 1024)) as u64;
    for (name, make) in makers {
        let mut variables: Vec<_> = names
            .iter()
            .map(|to| (to.as_str(), "DataTable", "local"))
            .collect();
        variables.extend(["a", "b", "rest"].map(|id| (id, "DataTable", "local")));
        let mut steps = vec![read("a", "a.csv", "a"), read("b", "b.csv", "b")];
        steps.extend(names.iter().map(|to| make(to)));
        let wire = wire(&variables, steps);
        let key = run_key(&wire);
        let host = review9::Keeping::new(files.to_vec());
        // Without the code of the program, which is loaded while it runs.
        let before = review9::memory("RssAnon:");
        let held = Cell::new(0);
        let report = run_with(
            Request {
                workflow: &wire,
                workflow_id: &key.workflow_id,
                revision: key.revision,
                revision_hash: key.revision_hash,
                generation: key.generation,
                inputs: &HashMap::new(),
                control: &StopSignal::default().control(),
                deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
            },
            Host {
                columns: &columns,
                files: &host,
            },
            &|update| {
                if update.event.phase == Phase::Started {
                    held.set(review9::memory("RssAnon:").saturating_sub(before));
                }
            },
        );
        let Terminal::Failed(Failure::OverLimit(excess)) = report.terminal else {
            panic!("{name}: {:?}", report.terminal);
        };
        assert_eq!(excess.what, Quantity::RunData, "{name}");
        // All that was accepted, seen when the step that is refused began.
        let held = held.get();
        println!("{name}: {held} MiB held before {:?}", report.rejected_node);
        assert!(held <= limit, "{name}: {held} MiB, allowed {limit} MiB");
        assert!(held > limit * 3 / 4, "{name}: only {held} MiB");
    }
}
