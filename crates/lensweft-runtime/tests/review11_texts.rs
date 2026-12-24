//! Review of the count of texts that runs before the library: no text reaches
//! the library that the count did not see. And of the order of cells.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use calamine::Reader;
use lensweft_runtime::{limits::*, runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use tables::*;

struct One<'a>(&'a [u8]);

impl FileHost for One<'_> {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok(self.0.to_vec())
    }
}

fn read_data(bytes: &[u8]) -> RunReport {
    let path = literal("FilePath", json!("a.xlsx"));
    Run {
        wire: &wire(
            &[("out", "DataTable", "output")],
            vec![read_from("read", "excel.read_file", path, "out")],
        ),
        columns: &[],
        files: &One(bytes),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

/// One column that shows these shared strings from the top.
fn column_of(strings: impl IntoIterator<Item = usize>) -> String {
    let cell = |n| format!(r#"<row><c t="s"><v>{n}</v></c></row>"#);
    strings.into_iter().map(cell).collect()
}

fn too_much_text(report: &RunReport) -> Option<u64> {
    match report.terminal {
        Terminal::Failed(Failure::File(ReadError::OverLimit(excess)))
            if excess.what == Quantity::TableText =>
        {
            Some(excess.found)
        }
        _ => None,
    }
}

/// Refused, either for its length or for tags that have no place there. The
/// same long text, on no sheet and on the sheet that is read.
#[test]
fn a_long_text_is_found_wherever_the_library_finds_it() {
    let long = "y".repeat(MAX_TABLE_TEXT + 1);
    let spaces = " ".repeat(MAX_TABLE_TEXT + 1);
    let halves = "_xD83D_".repeat(MAX_TABLE_TEXT / 3 + 1);
    let mut missed = Vec::new();
    for (name, before, index) in [
        ("plain", format!("<si><t>{long}"), 2),
        (
            "after an open value",
            format!("<si><v></si><si><t>{long}"),
            3,
        ),
        ("outside a string", format!("<p:t><si><t>{long}"), 2),
        (
            "after an end in a string",
            format!("<si><a></sst></si><si><t>{long}"),
            3,
        ),
        ("half letters", format!("<si><t>{halves}"), 2),
        (
            "a sign between names",
            format!("<si><t a b=\"\" xml:space=\"preserve\">{spaces}"),
            2,
        ),
    ] {
        let end = |cells: String| {
            let strings = format!("x</t></si>{before}");
            let book = workbook::xlsx(&[("Data", &cells)], &["Name", &strings]);
            let report = read_data(&book);
            // Tags in places where Excel never writes them refuse the file too.
            match report.terminal {
                Terminal::Failed(Failure::File(ReadError::UnknownStructure))
                    if name != "plain" && name != "half letters" =>
                {
                    Ok(0)
                }
                terminal => too_much_text(&report).ok_or(terminal),
            }
        };
        let used = end(column_of([0, 1, index]));
        let unused = end(column_of([0, 1]));
        println!("{name}: used {used:?}, not used {unused:?}");
        if used.is_err() || unused.is_err() {
            missed.push((name, used, unused));
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

/// Cells in any order, some twice, also on both sides of the places where the
/// sort begins a new piece. The last one written counts.
#[test]
fn the_order_of_cells_does_not_change_the_table() {
    const ROWS: usize = 120_000;
    const PIECE: usize = MAX_TABLE_CELLS / 8;
    const COLUMNS: usize = 5;
    let all = ROWS * COLUMNS;
    // A step without a common factor visits every place once.
    let mut places: Vec<usize> = (0..all).map(|n| n * 7919 % all).collect();
    for edge in [PIECE, 2 * PIECE] {
        places[edge] = places[edge - 1];
        places[edge + 1] = places[edge - 2];
        places[edge + 7] = places[3];
    }
    places.extend(places[..1000].to_vec());
    let missing: HashSet<usize> = (0..COLUMNS).collect();
    let known: HashSet<usize> = places.iter().copied().collect();
    let header = missing.difference(&known).copied().collect::<Vec<_>>();
    places.extend(header);
    let mut expected = vec![vec![String::new(); COLUMNS]; ROWS];
    let mut data = String::new();
    for (n, place) in places.iter().enumerate() {
        let (row, column) = (place / COLUMNS, place % COLUMNS);
        let letter = char::from(b'A' + u8::try_from(column).unwrap());
        data += &format!("<c r=\"{letter}{}\"><v>{}</v></c>", row + 1, n + 1);
        expected[row][column] = (n + 1).to_string();
    }
    let data = format!("<row>{data}</row>");
    let report = read_data(&workbook::xlsx(&[("Data", &data)], &[]));
    let Some((_, Value::Table(table))) = report.outputs.first() else {
        panic!("{:?}", report.terminal);
    };
    let names: Vec<_> = table.columns().map(|c| c.name.to_owned()).collect();
    assert_eq!(names, expected[0]);
    assert_eq!(table.rows().len(), ROWS - 1);
    for (n, row) in table.rows().iter().enumerate() {
        assert_eq!(row.cells(), &expected[n + 1][..], "row {n}");
    }
}

/// As in an old workbook, an empty text replaces the value from before.
#[test]
fn an_empty_text_replaces_a_value_in_a_new_workbook_too() {
    let data = r#"<row><c r="A1"><v>1</v></c></row>
        <row><c r="A2"><v>2</v></c><c r="A2" t="str"><v></v></c></row>
        <row><c r="A3"><v>3</v></c></row>"#;
    let book = workbook::xlsx(&[("Data", data)], &[]);
    let mut library = calamine::Xlsx::new(std::io::Cursor::new(&book[..])).unwrap();
    let range = library.worksheet_range("Data").unwrap();
    let theirs = range.get_value((1, 0)).map(ToString::to_string);
    let report = read_data(&book);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(Some(output(&report, "out")[1].clone()), theirs);
}
