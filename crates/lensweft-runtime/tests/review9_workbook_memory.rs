//! Review: what reading one hostile .xls adds to a run. One test in this file,
//! because the memory of the whole process is measured.
#![cfg(target_os = "linux")]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/old_workbook.rs"]
mod old_workbook;
#[path = "support/review9.rs"]
mod review9;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::{limits::*, runtime_v1::*};
use lensweft_wait::StopSignal;
use old_workbook::{compound, record, shared};
use serde_json::json;
use std::collections::HashMap;
use tables::*;

/// One column with one row, and as many empty shared strings as fit: three
/// bytes each in the file, 24 in memory.
fn empty_strings() -> Vec<u8> {
    let begin = |kind: u8| record(0x0809, &[&[0, 6, kind, 0][..], &[0; 12]].concat());
    let mut strings = vec![0; 8];
    strings.extend([1, 0, 0, b'x']);
    let first = record(0x00FC, &strings);
    let more = record(0x003C, &[0; 65_535]).repeat(498);
    let sheet = |start: u32| {
        let name = [&start.to_le_bytes()[..], &[0, 0, 4, 0], b"Data"].concat();
        record(0x0085, &name)
    };
    let globals = |start| {
        [
            begin(5),
            sheet(start),
            first.clone(),
            more.clone(),
            record(0x000A, &[]),
        ]
    };
    let start = globals(0).iter().map(Vec::len).sum::<usize>();
    let cells = [shared(0, 0, 0), shared(1, 0, 0), record(0x000A, &[])].concat();
    let mut stream = globals(u32::try_from(start).unwrap()).concat();
    stream.extend(begin(0x10));
    stream.extend(cells);
    compound("Workbook", &stream)
}

#[test]
fn a_hostile_old_workbook_adds_at_most_one_table_to_the_budget() {
    // Two million cells of eight characters: the estimate is close to the truth.
    let names: Vec<_> = (0..1000).map(|n| format!("name{n:04}")).collect();
    let row = format!("\n{}", vec!["12345678"; 1000].join(","));
    let csv = names.join(",") + &row.repeat(1999);
    let xls = empty_strings();
    assert!(xls.len() <= MAX_TABLE_FILE_BYTES);
    let excel = read_from(
        "book",
        "excel.read_file",
        literal("FilePath", json!("a.xls")),
        "d",
    );
    let wire = wire(
        &["a", "b", "c", "d"].map(|name| (name, "DataTable", "output")),
        vec![
            read("a", "a.csv", "a"),
            read("b", "a.csv", "b"),
            read("c", "a.csv", "c"),
            excel,
        ],
    );
    let files = review9::Keeping::new(vec![("a.csv", csv.as_bytes()), ("a.xls", &xls)]);
    let before = review9::memory("VmRSS:");
    review9::reset_peak();
    let at_book = std::cell::Cell::new(0);
    let key = run_key(&wire);
    let report = run_with(
        Request {
            workflow: &wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &HashMap::new(),
            control: &StopSignal::default().control(),
            deadline: lensweft_wait::Deadline::after(std::time::Duration::from_secs(30)).unwrap(),
        },
        Host {
            columns: &[],
            files: &files,
            ..Host::default()
        },
        &|update| {
            if update.event.node.as_str() == "book" && update.event.phase == Phase::Started {
                at_book.set(review9::memory("VmRSS:"));
                review9::reset_peak();
            }
        },
    );
    let peak = review9::memory("VmHWM:");
    let (tables, book, all) = (at_book.get() - before, peak - at_book.get(), peak - before);
    println!(
        "{:?}: tables {tables} MiB, the workbook {book} MiB more",
        report.terminal
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    // The largest table by the estimate, its text and its file.
    let table = (MAX_TABLE_CELLS * 56 + MAX_TABLE_TEXT + MAX_TABLE_FILE_BYTES) as u64;
    let limit = (MAX_RUN_DATA as u64 + table) / (1024 * 1024);
    assert!(all <= limit, "the run took {all} MiB, allowed {limit} MiB");
}
