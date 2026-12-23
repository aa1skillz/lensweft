//! What a run holds when its budget is full, for steps that make rows of their
//! own. That cells of a workbook keep no spare memory is a test in the crate. One test in this file, because the memory of the whole process is
//! measured.
#![cfg(target_os = "linux")]
#[path = "support/review9.rs"]
mod review9;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::{limits::*, runtime_v1::*};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{cell::Cell, collections::HashMap, time::Duration};
use tables::*;

/// Rows of a long text, a short one and a number.
const ROWS: u16 = 20_000;

fn cells(row: u16) -> [String; 3] {
    [format!("{row:0>600}"), format!("s{row}"), row.to_string()]
}

fn csv() -> String {
    let rows = (0..ROWS).map(|row| cells(row).join(",") + "\n");
    "key,short,number\n".to_owned() + &rows.collect::<String>()
}

fn join(node: &str, to: &str) -> Json {
    step(
        node,
        "data.join",
        json!({"left":from("a"),"right":from("b"),"keys":pairs("a", "b", &[("key", "other")]),
            "mode":literal("Text", json!("inner")),
            "cardinality":literal("Text", json!("one_to_one"))}),
        json!({"table":to,"unmatched":"rest"}),
    )
}

#[test]
fn a_full_budget_holds_what_it_says_whatever_made_the_rows() {
    let csv = csv();
    let other = "other\n".to_owned()
        + &(0..ROWS)
            .map(|row| cells(row)[0].clone() + "\n")
            .collect::<String>();
    let files = [("a.csv", csv.as_bytes()), ("b.csv", other.as_bytes())];
    let names: Vec<_> = (0..40).map(|n| format!("t{n}")).collect();
    let columns: Vec<_> = [("a", "key"), ("a", "short"), ("b", "other")]
        .map(|(table, name)| (column(table, name), name.to_owned()))
        .into();
    type Make<'a> = &'a dyn Fn(&str) -> Json;
    let makers: [(&str, Make<'_>); 3] = [
        ("csv", &|to| read(to, "a.csv", to)),
        ("group", &|to| {
            group(to, "a", &["key", "short"], "count", to)
        }),
        ("join", &|to| join(to, to)),
    ];
    let limit = (MAX_RUN_DATA / (1024 * 1024)) as u64;
    // Without the code of the program, which is loaded while it runs. Memory
    // that is free again after one run is used by the next.
    let before = review9::memory("RssAnon:");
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
