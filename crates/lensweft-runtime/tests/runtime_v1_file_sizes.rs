//! Workflows on files of a normal size: 50,000 rows of 20 columns, the limits
//! themselves, and Stop in the middle of a long step. All data is synthetic.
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
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
    fmt::Write as _,
    time::{Duration, Instant},
};
use tables::*;

/// Paths are names in a map, so these tests need no particular disk.
struct Memory<'a>(Vec<(&'static str, &'a [u8])>);

impl FileHost for Memory<'_> {
    fn grants(&self, _: &RunKey, claim: FileClaim<'_>) -> bool {
        self.0.iter().any(|(path, _)| Some(*path) == claim.path)
    }

    fn content(
        &self,
        read: FileRead<'_>,
        _: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        check()?;
        let file = self.0.iter().find(|(path, _)| *path == read.path);
        Ok(file.ok_or(ReadError::Denied)?.1.to_vec())
    }
}

const ROWS: usize = 50_000;
const COLUMNS: usize = 20;

/// Row `n`: a unique order, one of 1,000 customers, one of 7 states, and text.
fn cell(n: usize, column: usize) -> String {
    match column {
        0 => format!("order-{:06}", n * 7919 % ROWS),
        1 => format!("customer-{:03}", n * 31 % 1000),
        2 => format!("state {}", n % 7),
        _ => format!("{:09}", n * column % 999_983),
    }
}

fn names() -> Vec<String> {
    let mut names = vec!["order".to_owned(), "customer".into(), "state".into()];
    names.extend((3..COLUMNS).map(|column| format!("value {column}")));
    names
}

fn orders() -> String {
    let mut text = names().join(",");
    for n in 0..ROWS {
        text.push('\n');
        for column in 0..COLUMNS {
            let comma = if column == 0 { "" } else { "," };
            write!(text, "{comma}{}", cell(n, column)).unwrap();
        }
    }
    text
}

/// The same table as the only sheet of a workbook, with shared strings for the
/// first three columns as Excel writes them.
fn orders_workbook() -> Vec<u8> {
    let mut shared: Vec<String> = Vec::new();
    let mut known = HashMap::new();
    let mut index = |text: String| {
        *known.entry(text.clone()).or_insert_with(|| {
            shared.push(text);
            shared.len() - 1
        })
    };
    let letter = |column: usize| char::from(b'A' + u8::try_from(column).unwrap());
    let mut sheet = String::from(r#"<row r="1">"#);
    for (column, name) in names().into_iter().enumerate() {
        let at = letter(column);
        write!(sheet, r#"<c r="{at}1" t="s"><v>{}</v></c>"#, index(name)).unwrap();
    }
    sheet += "</row>";
    for n in 0..ROWS {
        let row = n + 2;
        write!(sheet, r#"<row r="{row}">"#).unwrap();
        for column in 0..COLUMNS {
            let (at, text) = (letter(column), cell(n, column));
            if column < 3 {
                let text = index(text);
                write!(sheet, r#"<c r="{at}{row}" t="s"><v>{text}</v></c>"#).unwrap();
            } else {
                let number: usize = text.parse().unwrap();
                write!(sheet, r#"<c r="{at}{row}"><v>{number}</v></c>"#).unwrap();
            }
        }
        sheet += "</row>";
    }
    let shared: Vec<_> = shared.iter().map(String::as_str).collect();
    workbook::xlsx(&[("Data", &sheet)], &shared)
}

/// One line per customer, except every tenth.
fn customers() -> String {
    let mut text = "name,town\n".to_owned();
    for n in (0..1000).filter(|n| n % 10 != 0) {
        writeln!(text, "customer-{n:03},town {}", n % 13).unwrap();
    }
    text
}

fn join(node: &str, sides: [&str; 2], keys: &[(&str, &str)], to: [&str; 2]) -> Json {
    step(
        node,
        "data.join",
        json!({"left":from(sides[0]),"right":from(sides[1]),
            "keys":pairs(sides[0], sides[1], keys),
            "mode":literal("Text", json!("inner")),
            "cardinality":literal("Text", json!("one_to_one"))}),
        json!({"table":to[0],"unmatched":to[1]}),
    )
}

fn excel(node: &str, path: &str, to: &str) -> Json {
    read_from(
        node,
        "excel.read_file",
        literal("FilePath", json!(path)),
        to,
    )
}

/// The goal journey: read, filter, sort, group and join.
fn journey(first: Json) -> Vec<u8> {
    let table = |name: &'static str, scope: &'static str| (name, "DataTable", scope);
    wire(
        &[
            table("raw", "local"),
            table("kept", "local"),
            table("sorted", "output"),
            table("counted", "local"),
            table("people", "local"),
            table("joined", "output"),
            table("alone", "output"),
        ],
        vec![
            first,
            filter("filter", "raw", &[("state", "ne", "state 3")], "kept"),
            sort(
                "sort",
                "kept",
                &[("customer", "desc"), ("order", "asc")],
                "sorted",
            ),
            group("group", "sorted", &["customer"], "orders", "counted"),
            read("people", "people.csv", "people"),
            join(
                "join",
                ["counted", "people"],
                &[("customer", "name")],
                ["joined", "alone"],
            ),
        ],
    )
}

fn journey_columns() -> Vec<(
    lensweft_editor::workflow::column_identity::ColumnRef,
    String,
)> {
    [
        ("raw", "state"),
        ("kept", "customer"),
        ("kept", "order"),
        ("sorted", "customer"),
        ("counted", "customer"),
        ("people", "name"),
    ]
    .map(|(table, name)| (column(table, name), name.to_owned()))
    .into()
}

fn run_it(
    wire: &[u8],
    columns: &Columns,
    files: &dyn FileHost,
    stop: &StopSignal,
    deliver: &dyn Fn(StepUpdate),
) -> RunReport {
    let key = run_key(wire);
    run_with(
        Request {
            workflow: wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &HashMap::new(),
            control: &stop.control(),
            deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
        },
        Host {
            columns,
            files,
            ..Host::default()
        },
        deliver,
    )
}

/// The most memory this process has had, in MiB, and start counting again.
fn peak() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|line| line.starts_with("VmHWM:"));
    let peak = line.and_then(|line| line.split_whitespace().nth(1)?.parse().ok());
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    peak.unwrap_or(0_u64) / 1024
}

/// Print how long each step took and the peak of the process during it.
fn timed(wire: &[u8], columns: &Columns, files: &dyn FileHost) -> RunReport {
    let last = Cell::new(Instant::now());
    let start = last.get();
    peak();
    let report = run_it(wire, columns, files, &StopSignal::default(), &|update| {
        if update.event.phase == Phase::Completed {
            let node = update.event.node.as_str();
            println!("  {node}: {:?}, peak {} MiB", last.get().elapsed(), peak());
        }
        last.set(Instant::now());
    });
    println!("  whole run: {:?}", start.elapsed());
    report
}

fn check_journey(report: &RunReport, number: impl Fn(String) -> String) {
    assert_eq!(report.terminal, Terminal::Succeeded);
    let mut rows: Vec<usize> = (0..ROWS).filter(|n| n % 7 != 3).collect();
    rows.sort_by_key(|&n| (std::cmp::Reverse(cell(n, 1)), cell(n, 0)));
    let sorted = output(report, "sorted");
    assert_eq!(sorted.len(), rows.len() + 1);
    assert_eq!(sorted[0], names().join("|"));
    for (line, &n) in sorted[1..].iter().zip(&rows) {
        let expected: Vec<_> = (0..COLUMNS)
            .map(|column| {
                let text = cell(n, column);
                if column < 3 {
                    text
                } else {
                    number(text)
                }
            })
            .collect();
        assert_eq!(*line, expected.join("|"));
    }
    let mut counts = BTreeMap::new();
    for &n in &rows {
        *counts.entry(cell(n, 1)).or_insert(0) += 1;
    }
    let (alone, joined): (Vec<_>, Vec<_>) = counts
        .into_iter()
        .rev()
        .partition(|(name, _)| name.ends_with('0'));
    let expected = joined.iter().map(|(name, count)| {
        let town = name["customer-".len()..].parse::<usize>().unwrap() % 13;
        format!("{name}|{count}|town {town}")
    });
    assert!(output(report, "joined")[1..].iter().cloned().eq(expected));
    assert_eq!(output(report, "alone").len(), alone.len() + 1);
}

#[test]
fn a_file_of_50_000_rows_is_filtered_sorted_grouped_and_joined() {
    let (orders, people) = (orders(), customers());
    println!("CSV: {} bytes", orders.len());
    assert!(orders.len() > 9_000_000);
    let files = Memory(vec![
        ("orders.csv", orders.as_bytes()),
        ("people.csv", people.as_bytes()),
    ]);
    let wire = journey(read("read", "orders.csv", "raw"));
    check_journey(&timed(&wire, &journey_columns(), &files), |text| text);
}

#[test]
fn a_workbook_of_50_000_rows_gives_the_same_tables() {
    let (orders, people) = (orders_workbook(), customers());
    println!("xlsx: {} bytes", orders.len());
    let files = Memory(vec![
        ("orders.xlsx", &orders),
        ("people.csv", people.as_bytes()),
    ]);
    let wire = journey(excel("read", "orders.xlsx", "raw"));
    check_journey(&timed(&wire, &journey_columns(), &files), |text| {
        text.parse::<usize>().unwrap().to_string()
    });
}

/// `columns` names and `rows` rows of empty cells. The first column, `key`,
/// holds the row number.
fn grid(prefix: &str, columns: usize, rows: usize) -> Vec<u8> {
    let mut text = "key".to_owned();
    for column in 1..columns {
        write!(text, ",{prefix}{column}").unwrap();
    }
    let empty = ",".repeat(columns - 1);
    for row in 0..rows {
        write!(text, "\n{row}{empty}").unwrap();
    }
    text.into_bytes()
}

/// One step after reading a.csv into `a` and, if given, b.csv into `b`.
fn after_reading(files: &[&[u8]], step: Option<Json>) -> RunReport {
    let mut steps = vec![read("read_a", "a.csv", "a")];
    let mut variables = vec![("a", "DataTable", "output")];
    if files.len() > 1 {
        steps.push(read("read_b", "b.csv", "b"));
        variables.push(("b", "DataTable", "local"));
    }
    if let Some(step) = step {
        steps.push(step);
        variables.extend([
            ("out", "DataTable", "output"),
            ("rest", "DataTable", "output"),
        ]);
    }
    let columns: Vec<_> = ["a", "b"]
        .map(|table| (column(table, "key"), "key".to_owned()))
        .into();
    let files = ["a.csv", "b.csv"].into_iter().zip(files.iter().copied());
    timed(&wire(&variables, steps), &columns, &Memory(files.collect()))
}

fn over(what: Quantity, found: usize, limit: usize) -> Excess {
    let (found, limit) = (found as u64, limit as u64);
    Excess { what, found, limit }
}

fn refused(report: &RunReport, node: &str, failure: Failure) {
    assert_eq!(report.terminal, Terminal::Failed(failure));
    assert_eq!(report.rejected_node, Some(id(node)));
    assert!(report.outputs.is_empty());
}

#[test]
fn a_table_has_at_most_two_million_cells() {
    for rows in [1998, 1999] {
        let report = after_reading(&[&grid("a", 1000, rows)], None);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(output(&report, "a").len(), rows + 1);
    }
    let excess = over(Quantity::TableCells, 2_001_000, MAX_TABLE_CELLS);
    let report = after_reading(&[&grid("a", 1000, 2000)], None);
    refused(
        &report,
        "read_a",
        Failure::File(ReadError::OverLimit(excess)),
    );
}

#[test]
fn a_table_has_at_most_as_many_columns_as_excel() {
    for columns in [MAX_TABLE_COLUMNS - 1, MAX_TABLE_COLUMNS] {
        let report = after_reading(&[&grid("a", columns, 1)], None);
        assert_eq!(report.terminal, Terminal::Succeeded);
    }
    let columns = MAX_TABLE_COLUMNS + 1;
    let excess = over(Quantity::TableColumns, columns, MAX_TABLE_COLUMNS);
    let report = after_reading(&[&grid("a", columns, 1)], None);
    refused(
        &report,
        "read_a",
        Failure::File(ReadError::OverLimit(excess)),
    );
    // One record of 30 million cells is counted, not kept.
    let commas = vec![b','; 30_000_000];
    let excess = over(Quantity::TableColumns, 30_000_001, MAX_TABLE_COLUMNS);
    let report = after_reading(&[&commas], None);
    refused(
        &report,
        "read_a",
        Failure::File(ReadError::OverLimit(excess)),
    );
}

#[test]
fn a_csv_file_has_at_most_32_mebibytes() {
    let mut bytes = b"key\n".to_vec();
    bytes.resize(MAX_TABLE_FILE_BYTES, b'x');
    for size in [MAX_TABLE_FILE_BYTES - 1, MAX_TABLE_FILE_BYTES] {
        let report = after_reading(&[&bytes[..size]], None);
        assert_eq!(report.terminal, Terminal::Succeeded);
    }
    bytes.push(b'x');
    let excess = over(Quantity::FileBytes, bytes.len(), MAX_TABLE_FILE_BYTES);
    let report = after_reading(&[&bytes], None);
    refused(
        &report,
        "read_a",
        Failure::File(ReadError::OverLimit(excess)),
    );
}

#[test]
fn the_result_of_group_has_the_limit_of_a_table() {
    let grouped = |rows| {
        let step = group("step", "a", &["key"], "count", "out");
        after_reading(&[&grid("a", 1, rows)], Some(step))
    };
    for rows in [999_998, 999_999] {
        let report = grouped(rows);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(output(&report, "out").len(), rows + 1);
    }
    let excess = over(Quantity::TableCells, 2_000_002, MAX_TABLE_CELLS);
    refused(&grouped(1_000_000), "step", Failure::OverLimit(excess));
}

fn joined(left: &[u8], right: &[u8]) -> RunReport {
    let step = join("step", ["a", "b"], &[("key", "key")], ["out", "rest"]);
    after_reading(&[left, right], Some(step))
}

#[test]
fn the_result_of_join_has_the_limit_of_a_table() {
    let sides = |rows| (grid("a", 1000, rows), grid("b", 1001, rows));
    for rows in [998, 999] {
        let (left, right) = sides(rows);
        let report = joined(&left, &right);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(output(&report, "out").len(), rows + 1);
    }
    let (left, right) = sides(1000);
    let excess = over(Quantity::TableCells, 2_002_000, MAX_TABLE_CELLS);
    refused(&joined(&left, &right), "step", Failure::OverLimit(excess));

    // The rows without a partner are a table too: three cells for each.
    let left = grid("a", 1, 700_000);
    let excess = over(Quantity::TableCells, 2_100_006, MAX_TABLE_CELLS);
    let report = joined(&left, b"key\nnobody");
    refused(&report, "step", Failure::OverLimit(excess));
}

#[test]
fn the_text_of_a_join_has_the_limit_of_a_table() {
    let half = MAX_TABLE_TEXT / 2;
    let side = |name: &str, text: usize| format!("key,{name}\n1,{}", "x".repeat(text));
    // Header key, a, b and the cell 1 are six bytes.
    let left = side("a", half);
    let report = joined(left.as_bytes(), side("b", half - 6).as_bytes());
    assert_eq!(report.terminal, Terminal::Succeeded);
    let excess = over(Quantity::TableText, MAX_TABLE_TEXT + 1, MAX_TABLE_TEXT);
    let report = joined(left.as_bytes(), side("b", half - 5).as_bytes());
    refused(&report, "step", Failure::OverLimit(excess));
}

/// The largest table of the old format in one sheet: 65,536 rows of 27 columns
/// of numbers, close to the limits for cells and for bytes.
fn old_orders() -> Vec<u8> {
    const COLUMNS: u16 = 27;
    let names: Vec<_> = (0..COLUMNS).map(|n| format!("name {n}")).collect();
    let mut cells = Vec::new();
    for column in 0..COLUMNS {
        cells.extend(old_workbook::shared(0, column, column.into()));
    }
    for row in 1..=u16::MAX {
        for column in 0..COLUMNS {
            cells.extend(old_workbook::number(row, column, 0, row.into()));
        }
    }
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    old_workbook::xls(&[("Data", cells)], &names)
}

#[test]
fn a_full_sheet_of_the_old_format_is_read() {
    let bytes = old_orders();
    println!("xls: {} bytes", bytes.len());
    let wire = wire(
        &[("a", "DataTable", "output")],
        vec![excel("read", "a.xls", "a")],
    );
    let report = timed(&wire, &[], &Memory(vec![("a.xls", &bytes)]));
    assert_eq!(report.terminal, Terminal::Succeeded);
    let rows = output(&report, "a");
    assert_eq!(rows.len(), 65_536);
    assert_eq!(rows[65_535], vec!["65535"; 27].join("|"));
}

/// Stop at several moments of each step. The run must end soon after, whatever
/// the step is doing, and publish nothing.
#[test]
fn stop_ends_every_long_step_soon() {
    let rows = 600_000;
    let long = grid("a", 3, rows);
    let (xlsx, xls) = (orders_workbook(), old_orders());
    let step = |name: &str| match name {
        "read_a" | "xlsx" | "xls" => None,
        "filter" => Some(filter("filter", "a", &[("key", "ne", "x")], "out")),
        "sort" => Some(sort("sort", "a", &[("key", "desc")], "out")),
        "group" => Some(group("group", "a", &["key"], "count", "out")),
        _ => Some(join("join", ["a", "b"], &[("key", "key")], ["out", "rest"])),
    };
    let columns: Vec<_> = ["a", "b"]
        .map(|table| (column(table, "key"), "key".to_owned()))
        .into();
    for name in ["read_a", "xlsx", "xls", "filter", "sort", "group", "join"] {
        let mut steps = vec![match name {
            "xlsx" | "xls" => excel(name, name, "a"),
            _ => read("read_a", "a.csv", "a"),
        }];
        let mut files = vec![("a.csv", &long[..]), ("xlsx", &xlsx), ("xls", &xls)];
        if name == "join" {
            steps.push(read("read_b", "b.csv", "b"));
            files.push(("b.csv", b"key\n1"));
        }
        steps.extend(step(name));
        let wire = wire(
            &[
                ("a", "DataTable", "local"),
                ("b", "DataTable", "local"),
                ("out", "DataTable", "output"),
                ("rest", "DataTable", "output"),
            ],
            steps,
        );
        for wait in [0, 5, 40, 400] {
            let stop = StopSignal::default();
            let (started, begins) = std::sync::mpsc::channel();
            let signal = &stop;
            let (report, took) = std::thread::scope(|threads| {
                let stopper = threads.spawn(move || {
                    begins.recv().unwrap();
                    std::thread::sleep(Duration::from_millis(wait));
                    signal.stop();
                    Instant::now()
                });
                let report = run_it(&wire, &columns, &Memory(files.clone()), &stop, &|update| {
                    if update.event.node.as_str() == name && update.event.phase == Phase::Started {
                        started.send(()).unwrap();
                    }
                });
                let ended = Instant::now();
                (
                    report,
                    ended.saturating_duration_since(stopper.join().unwrap()),
                )
            });
            let last = report.events.last().unwrap();
            println!(
                "{name} + {wait} ms: ended {took:?} after Stop in {}",
                last.node.as_str()
            );
            assert!(took < Duration::from_secs(2), "{name}: {took:?}");
            // A fast machine can finish the last step first.
            if report.terminal != Terminal::Succeeded {
                assert_eq!(report.terminal, Terminal::Stopped, "{name}");
                assert!(report.outputs.is_empty());
            }
        }
    }
}
