//! Review: Stop inside files that are allowed, but shaped to keep a library or
//! a sort busy between two checks.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/old_workbook.rs"]
mod old_workbook;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use lensweft_runtime::{limits::*, runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use old_workbook::{compound, record};
use serde_json::json;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tables::*;

struct One<'a>(&'a [u8]);

impl FileHost for One<'_> {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(
        &self,
        _: FileRead<'_>,
        limit: usize,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        assert!(self.0.len() <= limit, "{} bytes", self.0.len());
        Ok(self.0.to_vec())
    }
}

fn run(bytes: &[u8], action: &str, sorted: bool, stop: &StopSignal) -> RunReport {
    let path = literal("FilePath", json!("synthetic"));
    let mut steps = vec![read_from("read", action, path, "a")];
    if sorted {
        steps.push(sort("sort", "a", &[("key", "desc")], "out"));
    }
    let table = |name: &'static str| (name, "DataTable", "output");
    Run {
        wire: &wire(&["a", "out"].map(table), steps),
        columns: &[(column("a", "key"), "key".to_owned())],
        files: &One(bytes),
        stop,
        inputs: HashMap::new(),
    }
    .report()
}

/// One old workbook with these shared strings and this one sheet.
fn old(strings: &[Vec<u8>], cells: &[u8]) -> Vec<u8> {
    let begin = |kind: u8| record(0x0809, &[&[0, 6, kind, 0][..], &[0; 12]].concat());
    let end = record(0x000A, &[]);
    let globals = |start: u32| {
        let name = [&start.to_le_bytes()[..], &[0, 0, 4, 0], b"Data"].concat();
        [
            begin(5),
            record(0x0085, &name),
            strings.concat(),
            end.clone(),
        ]
        .concat()
    };
    let start = u32::try_from(globals(0).len()).unwrap();
    compound(
        "Workbook",
        &[&globals(start)[..], &begin(0x10), cells, &end].concat(),
    )
}

fn shapes() -> Vec<(&'static str, &'static str, Vec<u8>)> {
    let first = record(0x00FC, &[&[0; 8][..], &[1, 0, 0, b'x']].concat());
    let empty = record(0x003C, &[0; 65_535]).repeat(498);
    // Row 1 again and again, 10,000 numbers in one record.
    let mut numbers = vec![1, 0, 0, 0];
    numbers.extend([0, 0, 2, 0, 0, 0].repeat(10_000));
    numbers.extend(9_999_u16.to_le_bytes());
    let numbers = record(0x00BD, &numbers).repeat(530);
    let long = "x".repeat(100 * 1024 * 1024);
    let twice = r#"<row><c t="s"><v>0</v></c></row><row><c t="s"><v>0</v></c></row>"#;
    let same: String = (0..1000)
        .map(|n| format!("\n{}{:03}", "x".repeat(33_000), n * 7 % 1000))
        .collect();
    let mut quotes = b"key\n".to_vec();
    quotes.resize(MAX_TABLE_FILE_BYTES, b'"');
    vec![
        (
            "empty strings",
            "excel.read_file",
            old(&[first, empty], &[]),
        ),
        ("one row of numbers", "excel.read_file", old(&[], &numbers)),
        (
            "empty records",
            "excel.read_file",
            old(&[], &[0; 32_000_000]),
        ),
        (
            "long string",
            "excel.read_file",
            workbook::xlsx(&[("Data", twice)], &[&long]),
        ),
        ("only quotes", "csv.read", quotes),
        ("long equal keys", "sort", format!("key{same}").into_bytes()),
    ]
}

#[test]
fn stop_ends_the_reading_of_unusual_files_soon() {
    let mut worst = Vec::new();
    for (name, action, bytes) in shapes() {
        let sorted = action == "sort";
        let action = if sorted { "csv.read" } else { action };
        let started = Instant::now();
        let whole = run(&bytes, action, sorted, &StopSignal::default());
        println!("{name}: {:?} in {:?}", whole.terminal, started.elapsed());
        if name == "long string" {
            // Counted whole, with the real number, though never kept.
            let excess = Excess {
                what: Quantity::TableText,
                found: 2 * 100 * 1024 * 1024,
                limit: MAX_TABLE_TEXT as u64,
            };
            let failure = Failure::File(ReadError::OverLimit(excess));
            assert_eq!(whole.terminal, Terminal::Failed(failure));
        }
        drop(whole);
        let mut slowest = Duration::ZERO;
        for wait in [20, 100, 250, 500, 900] {
            let stop = StopSignal::default();
            let (report, took) = std::thread::scope(|threads| {
                let stopper = threads.spawn(|| {
                    std::thread::sleep(Duration::from_millis(wait));
                    stop.stop();
                    Instant::now()
                });
                let report = run(&bytes, action, sorted, &stop);
                let ended = Instant::now();
                (
                    report,
                    ended.saturating_duration_since(stopper.join().unwrap()),
                )
            });
            if report.terminal == Terminal::Stopped {
                assert!(report.outputs.is_empty());
                slowest = slowest.max(took);
            }
        }
        println!("{name}: at most {slowest:?} after Stop");
        worst.push((name, slowest));
    }
    for (name, slowest) in worst {
        assert!(slowest < Duration::from_secs(2), "{name}: {slowest:?}");
    }
}

/// What the interface does when the largest result is closed.
#[test]
fn the_largest_table_is_dropped_in_a_moment() {
    let names: Vec<_> = (0..1000).map(|n| format!("name{n}")).collect();
    let csv = names.join(",") + &format!("\n{}", vec!["12345678"; 1000].join(",")).repeat(1999);
    let report = run(csv.as_bytes(), "csv.read", false, &StopSignal::default());
    assert_eq!(report.terminal, Terminal::Succeeded);
    let started = Instant::now();
    drop(report);
    println!("dropped in {:?}", started.elapsed());
    assert!(started.elapsed() < Duration::from_secs(1));
}
