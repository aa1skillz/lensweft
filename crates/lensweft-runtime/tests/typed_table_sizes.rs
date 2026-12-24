//! Sort and Filter version 2 at the limit of 2,000,000 cells: time beside
//! version 1, memory of the step alone, and Stop. One test in this file,
//! because the memory of the whole process is measured.
#![cfg(target_os = "linux")]
#[path = "support/review9.rs"]
mod review9;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{limits::*, runtime_v1::*};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::Value as Json;
use std::{
    cell::Cell,
    collections::HashMap,
    fmt::Write as _,
    time::{Duration, Instant},
};
use tables::*;
use typed::*;

const ROWS: usize = MAX_TABLE_CELLS / 2 - 1;

/// Rows in no order; one of 50 has no value and one of 50 a wrong one.
fn table(value: impl Fn(usize) -> String) -> Vec<u8> {
    let mut csv = "key,id\n".to_owned();
    for n in 0..ROWS {
        let mixed = n * 7919 % ROWS;
        match mixed % 50 {
            0 => writeln!(csv, ",{n}"),
            1 => writeln!(csv, "n/a,{n}"),
            _ => writeln!(csv, "\"{}\",{n}", value(mixed)),
        }
        .unwrap();
    }
    assert!(csv.len() <= MAX_TABLE_FILE_BYTES);
    csv.into_bytes()
}

struct Measured {
    report: RunReport,
    step: Duration,
    memory: u64,
    stopped_after: Duration,
}

/// Run the step alone after its read. With `stop_after`, Stop is pressed that
/// long after the step began.
fn measure(csv: &[u8], step: Json, stop_after: Option<Duration>) -> Measured {
    let variables = [
        ("raw", "DataTable", "local"),
        ("out", "DataTable", "output"),
    ];
    let wire = wire(&variables, vec![read("read", "a.csv", "raw"), step]);
    let key = run_key(&wire);
    let (began, took, before, most) = (
        Cell::new(Instant::now()),
        Cell::new(Duration::ZERO),
        Cell::new(0),
        Cell::new(0),
    );
    let stop = StopSignal::default();
    let files = review9::Keeping::new(vec![("a.csv", csv)]);
    let report = std::thread::scope(|threads| {
        let deliver = |update: StepUpdate| {
            if update.event.node.as_str() != "step" {
                return;
            }
            if update.event.phase == Phase::Started {
                review9::reset_peak();
                before.set(review9::memory("VmRSS:"));
                began.set(Instant::now());
                if let Some(after) = stop_after {
                    let stop = &stop;
                    threads.spawn(move || {
                        std::thread::sleep(after);
                        stop.stop();
                    });
                }
            } else {
                took.set(began.get().elapsed());
                most.set(review9::memory("VmHWM:"));
            }
        };
        run_with(
            Request {
                workflow: &wire,
                workflow_id: &key.workflow_id,
                revision: key.revision,
                revision_hash: key.revision_hash,
                generation: key.generation,
                inputs: &HashMap::new(),
                control: &stop.control(),
                deadline: Deadline::after(Duration::from_secs(29)).unwrap(),
            },
            Host {
                columns: &[],
                files: &files,
                ..Host::default()
            },
            &deliver,
        )
    });
    Measured {
        report,
        step: took.get(),
        memory: most.get().saturating_sub(before.get()),
        stopped_after: began
            .get()
            .elapsed()
            .saturating_sub(stop_after.unwrap_or_default()),
    }
}

/// A name, the file and the steps to measure on it.
type Shape<'a> = (&'a str, Vec<u8>, Vec<(&'a str, Json)>);

#[test]
fn two_million_cells_stay_within_time_memory_and_stop() {
    let name = token("key");
    let amount = |n: usize| {
        format!(
            "{},{:03},{:03}.{:02}",
            n % 900 + 1,
            n % 1000,
            n % 997,
            n % 100
        )
    };
    let day = |n: usize| format!("{:02}/{:02}/{:04}", n % 28 + 1, n % 12 + 1, 1000 + n % 9000);
    let word = |n: usize| format!("Khách {:06} Đ", n);
    let one =
        |op, compare: &Json, value: &str| vec![rule("raw", "key", compare, op, &[typed(value)])];
    let many = |compare: &Json| {
        let values: Vec<_> = (0..1000).map(|n| typed(&(n * 1000).to_string())).collect();
        vec![rule("raw", "key", compare, "one_of", &values)]
    };
    let (exact, folded) = (text(false), text(true));
    let (numbers, dates) = (number(".", ","), date("dd/MM/yyyy"));
    let sorted = |by: &Json| typed_sort("step", "raw", &[("key", "desc", by.clone())], "out");
    let kept = |rules: Vec<Json>| typed_filter("step", "raw", ["all", "keep"], &rules, "out");
    let shapes: [Shape; 3] = [
        (
            "numbers",
            table(amount),
            vec![
                ("sort 1", sort("step", "raw", &[(&name, "desc")], "out")),
                ("sort 2", sorted(&numbers)),
                (
                    "filter 1",
                    filter("step", "raw", &[(&name, "ne", "5")], "out"),
                ),
                ("filter 2", kept(one("ge", &numbers, "1000000"))),
                ("filter 2, one of 1000", kept(many(&numbers))),
            ],
        ),
        (
            "dates",
            table(day),
            vec![
                ("sort 2", sorted(&dates)),
                ("filter 2", kept(one("ge", &dates, "2026-01-01"))),
            ],
        ),
        (
            "text",
            table(word),
            vec![
                ("sort 1", sort("step", "raw", &[(&name, "desc")], "out")),
                ("sort 2", sorted(&exact)),
                ("sort 2, ignoring case", sorted(&folded)),
                (
                    "filter 2, ignoring case",
                    kept(one("contains", &folded, "KHÁCH 0")),
                ),
            ],
        ),
    ];
    let mut late = Vec::new();
    for (shape, csv, steps) in shapes {
        for (label, step) in steps {
            let typed_step = step["version"] == 2;
            let whole = measure(&csv, step.clone(), None);
            let half = whole.step / 2;
            let stopped = measure(&csv, step, Some(half));
            println!(
                "{shape}, {label}: {:?} in {:?}, {} MiB more; Stop after {half:?} took {:?} ({:?})",
                whole.report.terminal,
                whole.step,
                whole.memory,
                stopped.stopped_after,
                stopped.report.terminal
            );
            assert_eq!(whole.report.terminal, Terminal::Succeeded);
            if typed_step {
                let key = &whole.report.cells[0].keys[0];
                let wrong = if shape == "text" {
                    0
                } else {
                    ROWS.div_ceil(50) as u64
                };
                assert!(key.empty.abs_diff(ROWS as u64 / 50) <= 1, "{key:?}");
                assert!(key.unfit.abs_diff(wrong) <= 1, "{key:?}");
            }
            // The rows of a result are the rows of its source: what a step
            // adds is only two lists of them.
            assert!(whole.memory <= 64, "{shape}, {label}: {} MiB", whole.memory);
            if stopped.stopped_after > Duration::from_secs(2) {
                late.push((shape, label, stopped.stopped_after));
            }
        }
    }
    assert!(late.is_empty(), "{late:?}");
}
