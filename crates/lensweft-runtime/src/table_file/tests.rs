use super::*;
use crate::{
    csv::{parse_file, Row},
    file_encoding::FileEncoding,
    workbook,
};
use calamine::{Data, Reader as _, Xlsx};
use lensweft_editor::Scalar;
use std::{cell::Cell, io::Cursor};

fn table(kinds: &[Scalar], header: &[&str], rows: &[&[&str]]) -> DataTable {
    let owned = |cells: &[&str]| cells.iter().map(|text| (*text).to_owned()).collect();
    DataTable {
        columns: owned(header),
        kinds: kinds.to_vec(),
        rows: rows
            .iter()
            .enumerate()
            .map(|(at, cells)| Row {
                line: at + 2,
                cells: owned(cells).into(),
            })
            .collect(),
    }
}

fn texts(header: &[&str], rows: &[&[&str]]) -> DataTable {
    table(&vec![Scalar::Text; header.len()], header, rows)
}

fn cells(table: &DataTable) -> Vec<Vec<String>> {
    let rows = table.rows.iter().map(|row| row.cells.to_vec());
    std::iter::once(table.columns.clone()).chain(rows).collect()
}

fn workbook(table: &DataTable, kinds: &[CellKind], sheet: &str) -> (Vec<u8>, usize) {
    let mut out = Cursor::new(Vec::new());
    let unfit = write_workbook(table, kinds, sheet, &mut out, &|| Ok(())).unwrap();
    (out.into_inner(), unfit)
}

fn refused(table: &DataTable, sheet: &str) -> SheetError {
    let kinds = vec![CellKind::Text; table.columns.len()];
    let mut out = Cursor::new(Vec::new());
    let error = write_workbook(table, &kinds, sheet, &mut out, &|| Ok(())).unwrap_err();
    assert!(
        out.into_inner().is_empty(),
        "Excel limits are checked before writing"
    );
    error
}

/// Texts that a file can lose, change or run.
const HARD: [&str; 26] = [
    "",
    " ",
    "  two  ",
    "a,b;c\td|e",
    "\"",
    "say \"hi\"",
    "one\ntwo",
    "one\r\ntwo",
    "one\rtwo",
    "\n",
    "=1+2",
    "+cmd|x",
    "@SUM(A1)",
    "007",
    "-5",
    "12.50",
    "<b>&amp;</b>",
    "Đơn hàng 🐦",
    "\u{202e}יمין",
    "_x0041_",
    "_x005F_x0041_",
    "_x0041",
    "_x0041\u{1}_",
    "nul\0and\u{1f}",
    "\u{feff}mark",
    "\u{fffe}\u{ffff}",
];

#[test]
fn a_csv_file_reads_back_the_same_with_every_delimiter() {
    let rows: Vec<_> = HARD.iter().map(|text| [*text, "end"]).collect();
    let rows: Vec<_> = rows.iter().map(|row| &row[..]).collect();
    let single: Vec<_> = HARD.iter().map(std::slice::from_ref).collect();
    for source in [
        texts(&["Tên, \"mã\"", "b"], &rows),
        texts(&["one;only"], &single),
        texts(&["a", "b"], &[]),
    ] {
        for delimiter in Delimiter::ALL {
            let mut out = Vec::new();
            write_csv(&source, delimiter, &mut out, &|| Ok(())).unwrap();
            let encoding = FileEncoding::default();
            let again = parse_file(&out, Some(delimiter), encoding, &|| Ok(())).unwrap();
            assert_eq!(cells(&again), cells(&source), "{delimiter:?}");
        }
    }
}

#[test]
fn a_workbook_reads_back_the_same_text() {
    let rows: Vec<_> = HARD.iter().map(|text| [*text, "end"]).collect();
    let rows: Vec<_> = rows.iter().map(|row| &row[..]).collect();
    let source = texts(&["=Tên", "_x0042_"], &rows);
    let (bytes, unfit) = workbook(&source, &[CellKind::Text; 2], "Đơn <hàng> & \"1\"");
    assert_eq!(unfit, 0);
    let again = workbook::sheet(&bytes, "Đơn <hàng> & \"1\"", None, &|| Ok(())).unwrap();
    assert_eq!(cells(&again), cells(&source));
    // The library has no part in the writing and finds no formula either.
    let mut library = Xlsx::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(library.sheet_names(), ["Đơn <hàng> & \"1\""]);
    let formulas = library.worksheet_formula("Đơn <hàng> & \"1\"").unwrap();
    assert!(formulas.used_cells().next().is_none());
    assert_eq!(
        workbook(&source, &[CellKind::Text; 2], "Đơn <hàng> & \"1\"").0,
        bytes
    );
}

#[test]
fn numbers_and_dates_are_what_excel_calls_so_and_the_rest_stays_text() {
    let numbers = ["0", "-12.5", "12.50", "0.001", "999999999999999"];
    let no_numbers = [
        "007",
        "-0",
        "-0.0",
        "1,5",
        "1e5",
        "+1",
        ".5",
        "5.",
        " 1",
        "1 000",
        "--1",
        "-",
        "1000000000000000",
        "0.1234567890123456",
        "NaN",
        "=1",
        "1.2.3",
        "١",
    ];
    let dates = [
        ("1900-03-01", 61.0),
        ("1970-01-01", 25_569.0),
        ("2000-02-29", 36_585.0),
        ("2026-12-24", 46_380.0),
        ("9999-12-31", 2_958_465.0),
    ];
    let no_dates = [
        "1900-02-28",
        "0001-01-01",
        "2026-02-30",
        "24/12/2026",
        "2026-12-24 08:00",
    ];
    let mut rows: Vec<[&str; 2]> = Vec::new();
    rows.extend(numbers.map(|text| [text, ""]));
    rows.extend(no_numbers.map(|text| [text, ""]));
    rows.extend(dates.map(|(text, _)| ["", text]));
    rows.extend(no_dates.map(|text| ["", text]));
    let rows: Vec<_> = rows.iter().map(|row| &row[..]).collect();
    let source = texts(&["1", "2026-12-24"], &rows);
    let (bytes, unfit) = workbook(&source, &[CellKind::Number, CellKind::Date], "Data");
    assert_eq!(unfit, no_numbers.len() + no_dates.len());

    let mut library = Xlsx::new(Cursor::new(&bytes)).unwrap();
    let range = library.worksheet_range("Data").unwrap();
    let cell = |row: usize, column: u32| range.get_value((row as u32, column)).unwrap();
    assert_eq!(cell(0, 0), &Data::String("1".into()), "a header is text");
    assert_eq!(cell(0, 1), &Data::String("2026-12-24".into()));
    let mut row = 1;
    for text in numbers {
        assert_eq!(cell(row, 0), &Data::Float(text.parse().unwrap()), "{text}");
        row += 1;
    }
    for text in no_numbers {
        assert_eq!(cell(row, 0), &Data::String(text.into()));
        row += 1;
    }
    for (text, day) in dates {
        let Data::DateTime(found) = cell(row, 1) else {
            panic!("{text} is no date")
        };
        assert_eq!(found.as_f64(), day, "{text}");
        row += 1;
    }
    for text in no_dates {
        assert_eq!(cell(row, 1), &Data::String(text.into()));
        row += 1;
    }
    // A step that reads the file finds the same dates.
    let again = workbook::sheet(&bytes, "Data", None, &|| Ok(())).unwrap();
    let first = 1 + numbers.len() + no_numbers.len();
    for (at, (text, _)) in dates.iter().enumerate() {
        assert_eq!(cells(&again)[first + at][1], *text);
    }
}

#[test]
fn a_column_is_a_number_only_if_the_table_says_so() {
    let kinds = [Scalar::Text, Scalar::Integer, Scalar::Date, Scalar::Boolean].map(CellKind::of);
    let expected = [
        CellKind::Text,
        CellKind::Number,
        CellKind::Date,
        CellKind::Text,
    ];
    assert_eq!(kinds, expected);
}

#[test]
fn what_a_sheet_cannot_hold_is_refused() {
    let small = texts(&["a"], &[&["b"]]);
    let long = "n".repeat(32);
    for name in [
        "", " ", "a/b", "a[1]", "'a", "a'", "History", "a\tb", "_x0041_", &long,
    ] {
        assert!(
            matches!(refused(&small, name), SheetError::Name),
            "{name:?}"
        );
    }
    let fits = "ê🐦".repeat(10);
    workbook(&small, &[CellKind::Text], &fits);
    let out = Cursor::new(Vec::new());
    let result = write_workbook(&small, &[], "Data", out, &|| Ok(()));
    assert!(matches!(result, Err(SheetError::Kinds)));

    // The limit counts as Excel does: a bird is two, and a letter with a mark one.
    for (text, fits) in [
        ("ê".repeat(32_767), true),
        ("ê".repeat(32_768), false),
        ("🐦".repeat(16_383), true),
        ("🐦".repeat(16_384), false),
    ] {
        let source = texts(&["a", "b"], &[&["", ""], &["", &text]]);
        if fits {
            let (bytes, _) = workbook(&source, &[CellKind::Text; 2], "Data");
            let again = workbook::sheet(&bytes, "Data", None, &|| Ok(())).unwrap();
            assert_eq!(cells(&again)[2][1], text);
        } else {
            let error = refused(&source, "Data");
            assert!(matches!(error, SheetError::Cell { row: 2, column: 1 }));
        }
    }
    let wide = vec!["a"; 16_385];
    assert!(matches!(
        refused(&texts(&wide, &[]), "Data"),
        SheetError::OverLimit(excess) if excess.what == crate::limits::Quantity::TableColumns
    ));
    let tall = DataTable {
        columns: vec!["a".into()],
        kinds: vec![Scalar::Text],
        rows: vec![
            Row {
                line: 2,
                cells: vec![String::new()].into(),
            };
            1_048_576
        ],
    };
    assert!(matches!(refused(&tall, "Data"), SheetError::Rows { .. }));
}

#[test]
fn the_last_column_has_the_letters_of_excel() {
    let header: Vec<_> = (0..16_384).map(|at| format!("c{at}")).collect();
    let header: Vec<_> = header.iter().map(String::as_str).collect();
    let source = texts(&header, &[]);
    let (bytes, _) = workbook(&source, &vec![CellKind::Text; header.len()], "Data");
    let again = workbook::sheet(&bytes, "Data", None, &|| Ok(())).unwrap();
    assert_eq!(cells(&again), cells(&source));
}

#[test]
fn stop_ends_both_files_at_every_check() {
    let source = texts(&["a", "b"], &[&["1", "2"], &["3", "4"]]);
    let write = |most: usize, csv: bool| {
        let left = Cell::new(most);
        let check = || {
            left.set(
                left.get()
                    .checked_sub(1)
                    .ok_or(io::ErrorKind::Interrupted)?,
            );
            Ok(())
        };
        let mut out = Cursor::new(Vec::new());
        if csv {
            write_csv(&source, Delimiter::Comma, &mut out, &check).map(|_| ())
        } else {
            let kinds = [CellKind::Text; 2];
            match write_workbook(&source, &kinds, "Data", out, &check) {
                Err(SheetError::Io(error)) => Err(error),
                other => {
                    assert_eq!(other.unwrap(), 0);
                    Ok(())
                }
            }
        }
    };
    for csv in [true, false] {
        let checks = (0..).find(|most| write(*most, csv).is_ok()).unwrap();
        assert!(checks >= 4);
        for most in 0..checks {
            let error = write(most, csv).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        }
    }
}

#[test]
fn signed_numbers_are_told_apart_from_expressions() {
    for number in ["-5", "+3.2", "-.5", "-12,50", "-1.000.000", "-1e5", "+2E-3"] {
        assert!(!formula_like(number), "{number:?} is a number");
    }
    for expression in [
        "=1", "@a", "\t1", "\r1", "-", "+", "-1+cmd", "-1-1", "--5", "+-5", "-A1", "-(1)", "-1e",
        "-e5", "-.", "-1 ", "-inf", "-1e5e5", "-1|x",
    ] {
        assert!(formula_like(expression), "{expression:?} may run");
    }
    for text in ["", "5", "3.2", "a=1", " =1"] {
        assert!(!formula_like(text), "{text:?} is text");
    }
}
