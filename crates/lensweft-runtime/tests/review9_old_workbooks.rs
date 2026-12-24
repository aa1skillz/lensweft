//! Review: hostile .xls files against Stop and against the named limits.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/old_workbook.rs"]
mod old_workbook;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::{limits::*, runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use old_workbook::{compound, number, record, xls};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant},
};
use tables::*;

struct One(Vec<u8>);

impl FileHost for One {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(
        &self,
        _: FileRead<'_>,
        limit: usize,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        assert!(self.0.len() <= limit);
        Ok(self.0.clone())
    }
}

fn read_data(bytes: Vec<u8>, stop: &StopSignal) -> RunReport {
    let path = literal("FilePath", json!("a.xls"));
    Run {
        wire: &wire(
            &[("out", "DataTable", "output")],
            vec![read_from("read", "excel.read_file", path, "out")],
        ),
        columns: &[],
        files: &One(bytes),
        stop,
        inputs: HashMap::new(),
    }
    .report()
}

/// `sheets` sheets that begin one after another and never end, then `records`
/// empty records. The library reads all that follows once for every sheet.
fn open_sheets(sheets: u32, records: usize) -> Vec<u8> {
    let begin = record(0x0809, &[]);
    let globals = |first: u32| {
        let mut all = record(0x0809, &[0, 6, 5, 0]);
        for n in 0..sheets {
            let name = if n == 0 {
                "Data".into()
            } else {
                format!("{n:04}")
            };
            let start = first + n * u32::try_from(begin.len()).unwrap();
            let head = [&start.to_le_bytes()[..], &[0, 0, 4, 0]].concat();
            all.extend(record(0x0085, &[&head, name.as_bytes()].concat()));
        }
        all.extend(record(0x000A, &[]));
        all
    };
    let first = u32::try_from(globals(0).len()).unwrap();
    let mut stream = globals(first);
    stream.extend(begin.repeat(sheets as usize));
    stream.extend(record(0, &[]).repeat(records));
    compound("Workbook", &stream)
}

/// Reads on a thread that is not joined, so that a read without end fails the
/// test and does not hang it. Stop comes `wait` after the start.
fn stopped_after(bytes: Vec<u8>, wait: Duration) -> (Option<Terminal>, Duration) {
    let stop = StopSignal::default();
    let (ended, end) = mpsc::channel();
    let signal = stop.clone();
    std::thread::spawn(move || {
        let _ = ended.send(read_data(bytes, &signal).terminal);
    });
    std::thread::sleep(wait);
    stop.stop();
    let stopped = Instant::now();
    let terminal = end.recv_timeout(Duration::from_secs(10)).ok();
    (terminal, stopped.elapsed())
}

#[test]
fn stop_ends_the_reading_of_sheets_inside_one_another() {
    let whole = |bytes: Vec<u8>| {
        let started = Instant::now();
        let (ended, end) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = ended.send(read_data(bytes, &StopSignal::default()).terminal);
        });
        let terminal = end.recv_timeout(Duration::from_secs(10));
        let empty = Terminal::Failed(Failure::File(ReadError::InvalidHeader));
        assert_eq!(terminal, Ok(empty), "a sheet without cells");
        started.elapsed()
    };
    // The same amount of data in few sheets says how long linear work takes.
    let bytes = open_sheets(4000, 1_000_000);
    let (few, many) = (whole(open_sheets(2, 1_050_000)), whole(bytes.clone()));
    println!("2 sheets {few:?}, 4000 sheets {many:?}");
    assert!(many < few * 3 + Duration::from_millis(200));
    let (terminal, took) = stopped_after(bytes, many / 3);
    println!("{terminal:?} {took:?} after Stop");
    assert_eq!(terminal, Some(Terminal::Stopped));
    assert!(took < Duration::from_secs(1));
}

/// The time that a thread has worked. How long it waited for a processor, on a
/// machine with much else to do, says nothing about Stop.
#[cfg(target_os = "linux")]
fn worked(thread: &std::path::Path) -> Duration {
    let stat =
        std::fs::read_to_string(std::path::Path::new("/proc").join(thread).join("schedstat"));
    let nanoseconds = stat.unwrap().split(' ').next().unwrap().parse().unwrap();
    Duration::from_nanos(nanoseconds)
}

#[cfg(target_os = "linux")]
fn this_thread() -> std::path::PathBuf {
    std::fs::read_link("/proc/thread-self").unwrap()
}

/// Elsewhere all time counts.
#[cfg(not(target_os = "linux"))]
fn worked(_: &std::path::Path) -> Duration {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

#[cfg(not(target_os = "linux"))]
fn this_thread() -> std::path::PathBuf {
    Default::default()
}

/// How long the reader works after Stop, which comes when it has worked for
/// `before`. Without Stop: how long it works for the whole file.
fn worked_after(bytes: &[u8], before: Option<Duration>) -> (Option<Terminal>, Duration) {
    let stop = StopSignal::default();
    let (starts, start) = mpsc::channel();
    let (ended, end) = mpsc::channel();
    let (signal, bytes) = (stop.clone(), bytes.to_vec());
    std::thread::spawn(move || {
        let thread = this_thread();
        starts.send((thread.clone(), worked(&thread))).unwrap();
        let terminal = read_data(bytes, &signal).terminal;
        let _ = ended.send((terminal, worked(&thread)));
        // Until then the other side may still ask for this thread.
        std::thread::sleep(Duration::from_secs(1));
    });
    let (thread, mut from) = start.recv().unwrap();
    if let Some(before) = before {
        let begun = from;
        while from < begun + before {
            std::thread::sleep(Duration::from_millis(1));
            from = worked(&thread);
        }
        stop.stop();
    }
    match end.recv_timeout(Duration::from_secs(20)) {
        Ok((terminal, to)) => (Some(terminal), to.saturating_sub(from)),
        Err(_) => (None, Duration::MAX),
    }
}

/// A full sheet, which takes seconds. Stop comes long before the end.
#[test]
fn stop_ends_a_long_read_of_an_old_workbook() {
    let mut cells = Vec::new();
    for row in 0..=u16::MAX {
        for column in 0..27 {
            let value = f64::from(row) * 100.0 + f64::from(column);
            cells.extend(number(row, column, 0, value));
        }
    }
    let bytes = xls(&[("Data", cells)], &[]);
    let whole = worked_after(&bytes, None);
    assert_eq!(whole.0, Some(Terminal::Succeeded));
    for part in [10, 4, 2] {
        let (terminal, work) = worked_after(&bytes, Some(whole.1 / part));
        println!("whole {:?}, stopped after 1/{part}: {work:?}", whole.1);
        assert_eq!(terminal, Some(Terminal::Stopped));
        assert!(work < whole.1 / 4, "{work:?} of {:?}", whole.1);
    }
}

#[test]
fn too_many_cells_in_an_old_workbook_are_named_with_both_numbers() {
    let corners = [number(0, 0, 0, 1.0), number(9_999, 255, 0, 1.0)].concat();
    let report = read_data(xls(&[("Data", corners)], &[]), &StopSignal::default());
    let excess = Excess {
        what: Quantity::TableCells,
        found: 2_560_000,
        limit: MAX_TABLE_CELLS as u64,
    };
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::File(ReadError::OverLimit(excess)))
    );
}
