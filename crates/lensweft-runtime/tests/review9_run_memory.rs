//! Review: what a run that stays within its budget really holds. One test in
//! this file, because the memory of the whole process is measured.
#![cfg(target_os = "linux")]
#[path = "support/review9.rs"]
mod review9;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::{limits::*, runtime_v1::*};
use lensweft_wait::StopSignal;
use std::collections::HashMap;
use tables::*;

/// Six ordinary CSV files of one text column. The estimate says 500 MiB.
#[test]
fn a_run_that_the_budget_accepts_holds_no_more_than_the_budget() {
    let line = format!("{}\n", "x".repeat(129));
    let mut csv = "key\n".to_owned();
    csv.push_str(&line.repeat((MAX_TABLE_FILE_BYTES - 4) / line.len()));
    let names: Vec<_> = (0..6).map(|n| format!("t{n}")).collect();
    let variables: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), "DataTable", "output"))
        .collect();
    let steps = names.iter().map(|name| read(name, "a.csv", name)).collect();
    let wire = wire(&variables, steps);
    let files = review9::Keeping::new(vec![("a.csv", csv.as_bytes())]);
    // Anonymous pages are all that the run allocates. The code of this program,
    // which is loaded on first use, is not part of the claim.
    let before = review9::memory("RssAnon:");
    review9::reset_peak();
    let report = Run {
        wire: &wire,
        columns: &[],
        files: &files,
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    let (peak, held) = (review9::memory("VmHWM:"), review9::memory("RssAnon:"));
    assert_eq!(report.terminal, Terminal::Succeeded);
    let (peak, held) = (peak - before, held - before);
    println!("held after the run {held} MiB, process peak {peak} MiB");
    let limit = MAX_RUN_DATA as u64 / (1024 * 1024);
    assert!(
        held <= limit,
        "the accepted run holds {held} MiB, allowed {limit} MiB"
    );
}
