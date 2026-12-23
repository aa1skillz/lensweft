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

#[test]
fn stop_ends_the_reading_of_sheets_inside_one_another() {
    // The same amount of data in few sheets is read well within the wait below.
    let started = Instant::now();
    let few = read_data(open_sheets(2, 1_050_000), &StopSignal::default()).terminal;
    assert_eq!(
        few,
        Terminal::Failed(Failure::File(ReadError::InvalidHeader))
    );
    assert!(started.elapsed() < Duration::from_millis(1500));
    let bytes = open_sheets(4000, 1_000_000);
    println!("{} bytes", bytes.len());
    let stop = StopSignal::default();
    let (ended, end) = mpsc::channel();
    let signal = stop.clone();
    // Not joined: without Stop this work takes far longer than the test.
    std::thread::spawn(move || {
        let _ = ended.send(read_data(bytes, &signal).terminal);
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(end.try_recv().is_err(), "the read is still running");
    stop.stop();
    let stopped = Instant::now();
    let terminal = end.recv_timeout(Duration::from_secs(10));
    println!("{terminal:?} {:?} after Stop", stopped.elapsed());
    assert_eq!(terminal, Ok(Terminal::Stopped), "10 s after Stop");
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
