//! Review of the reader for .xlsx: what hostile files cost, whether Stop ends
//! them, and values against what Excel shows.
#![cfg(target_os = "linux")]
#[path = "support/review9.rs"]
mod review9;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::json;
use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{Cursor, Read},
    time::{Duration, Instant},
};
use tables::*;

/// MiB that one file may add while it is read, also if it is refused.
const LIMIT: u64 = 200;
const ROOM: usize = 127 * 1024 * 1024;
const TWO: &str = "<row><c><v>1</v></c></row><row><c><v>2</v></c></row>";

fn run(bytes: &[u8], sheet: &str, stop: &StopSignal) -> RunReport {
    let path = literal("FilePath", json!("a.xlsx"));
    let mut read = read_from("read", "excel.read_file", path, "out");
    if sheet != "Data" {
        let text = serde_json::to_string(&read).unwrap();
        assert!(text.contains("\"Data\""));
        read = serde_json::from_str(&text.replace("\"Data\"", &format!("\"{sheet}\""))).unwrap();
    }
    Run {
        wire: &wire(&[("out", "DataTable", "output")], vec![read]),
        columns: &[],
        files: &review9::Keeping::new(vec![("a.xlsx", bytes)]),
        stop,
        inputs: HashMap::new(),
    }
    .report()
}

/// The same workbook with one part changed.
fn with(book: &[u8], part: &str, change: impl Fn(String) -> String) -> Vec<u8> {
    let mut old = zip::ZipArchive::new(Cursor::new(book)).unwrap();
    let mut parts = Vec::new();
    for n in 0..old.len() {
        let mut file = old.by_index(n).unwrap();
        let name = file.name().unwrap().into_owned();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        if name == part {
            text = change(text);
        }
        parts.push((name, text));
    }
    let parts: Vec<_> = parts
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_bytes()))
        .collect();
    workbook::archive(&parts)
}

fn in_strings(more: &str) -> Vec<u8> {
    with(
        &workbook::xlsx(&[("Data", TWO)], &["x"]),
        "xl/sharedStrings.xml",
        |text| text.replace("</sst>", &format!("{more}</sst>")),
    )
}

fn before_cells(more: &str) -> Vec<u8> {
    with(
        &workbook::xlsx(&[("Data", TWO)], &["x"]),
        "xl/worksheets/sheet1.xml",
        |text| text.replace("<sheetData>", &format!("{more}<sheetData>")),
    )
}

/// Attributes with names of their own.
fn attributes(size: usize) -> String {
    let mut all = String::with_capacity(size + 32);
    for n in 0_u32.. {
        if all.len() > size {
            break;
        }
        write!(all, " a{n:x}=''").unwrap();
    }
    all
}

fn nested(depth: usize) -> String {
    format!("<extLst>{}", "<a>".repeat(depth))
}

/// The parts with this name say that they unpack into `size` bytes.
fn claims(mut book: Vec<u8>, name: &str, size: u32) -> Vec<u8> {
    for (sign, at_size, at_name) in [(b"PK\x03\x04", 22, 30), (b"PK\x01\x02", 24, 46)] {
        let at = (0..book.len() - at_name - name.len())
            .find(|&at| {
                book[at..].starts_with(sign) && book[at + at_name..].starts_with(name.as_bytes())
            })
            .unwrap();
        book[at + at_size..][..4].copy_from_slice(&size.to_le_bytes());
    }
    book
}

fn measure(book: &[u8]) {
    let small = workbook::xlsx(&[("Data", TWO)], &["x"]);
    assert_eq!(
        run(&small, "Data", &StopSignal::default()).terminal,
        Terminal::Succeeded
    );
    let before = review9::memory("VmRSS:");
    review9::reset_peak();
    let started = Instant::now();
    let end = run(book, "Data", &StopSignal::default()).terminal;
    let time = started.elapsed();
    let took = review9::memory("VmHWM:") - before;
    println!(
        "{} KiB of file, {took} MiB more, {end:?} in {time:?}",
        book.len() >> 10
    );
    assert!(matches!(
        end,
        Terminal::Succeeded | Terminal::Failed(Failure::File(_))
    ));
    assert!(took <= LIMIT, "{took} MiB");
}

macro_rules! shapes {
    ($($name:ident: $book:expr;)*) => {
        $(
            #[test]
            #[ignore = "run alone by the test below"]
            fn $name() {
                measure(&$book);
            }
        )*
        const SHAPES: &[&str] = &[$(stringify!($name)),*];
    };
}

shapes! {
    deep_in_strings: in_strings(&nested(ROOM / 3));
    deep_before_cells: before_cells(&nested(ROOM / 3));
    deep_and_closed: before_cells(&format!("<a>{}{}</a>", "<a>".repeat(ROOM / 7), "</a>".repeat(ROOM / 7)));
    a_long_name: in_strings(&format!("<extLst><{}>", "n".repeat(ROOM)));
    attributes_in_strings: in_strings(&format!("<extLst{}/>", attributes(ROOM)));
    attributes_before_cells: before_cells(&format!("<a{}/>", attributes(ROOM)));
    a_false_small_size: claims(in_strings(&format!("<si><t>{}</t></si>", "a".repeat(30 << 20)).repeat(4)), "xl/sharedStrings.xml", 1);
    a_false_large_size: claims(in_strings(""), "xl/sharedStrings.xml", 0xFFFF_FFF0);
    many_sheets: with(&workbook::xlsx(&[("Data", TWO)], &["x"]), "xl/workbook.xml",
        |text| text.replace("</sheets>", &(r#"<sheet name="" r:id="rId1"/>"#.repeat((7 << 20) / 28) + "</sheets>")));
}

#[test]
fn hostile_files_add_at_most_200_mib() {
    let mut over = Vec::new();
    for some in SHAPES.chunks(5) {
        let children: Vec<_> = some
            .iter()
            .map(|name| {
                let child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--ignored", "--exact", "--nocapture", name])
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn();
                (name, child.unwrap())
            })
            .collect();
        for (name, child) in children {
            let child = child.wait_with_output().unwrap();
            let said = String::from_utf8_lossy(&child.stdout);
            let line = said.lines().find(|line| line.contains("MiB more"));
            println!("{name}: {}", line.unwrap_or("not measured"));
            if !child.status.success() {
                over.push(name);
            }
        }
    }
    assert!(over.is_empty(), "more than {LIMIT} MiB: {over:?}");
}

/// Stop at several times while a file with one very large tag, or a very deep
/// one, is read.
#[test]
fn stop_ends_hostile_files_soon() {
    let mut late = Vec::new();
    for (name, book) in [
        (
            "attributes",
            before_cells(&format!("<a{}/>", attributes(ROOM))),
        ),
        ("nesting", before_cells(&nested(ROOM / 12))),
        (
            "one text",
            in_strings(&format!("<si><t>{}</t></si>", "_x0041_".repeat(4_500_000))),
        ),
    ] {
        let started = Instant::now();
        run(&book, "Data", &StopSignal::default());
        let whole = started.elapsed();
        let mut slowest = Duration::ZERO;
        for tenth in [3, 5, 7, 9] {
            let stop = StopSignal::default();
            let took = std::thread::scope(|threads| {
                let stopper = threads.spawn(|| {
                    std::thread::sleep(whole * tenth / 10);
                    stop.stop();
                    Instant::now()
                });
                run(&book, "Data", &stop);
                Instant::now().saturating_duration_since(stopper.join().unwrap())
            });
            slowest = slowest.max(took);
        }
        println!("{name}: whole {whole:?}, at most {slowest:?} after Stop");
        // The program itself is several times slower without optimization.
        if slowest > Duration::from_secs(if cfg!(debug_assertions) { 2 } else { 1 }) {
            late.push((name, slowest));
        }
    }
    assert!(late.is_empty(), "{late:?}");
}

/// Column A of the table, without its name.
fn values(cells: &str, strings: &[&str], from_1904: bool) -> Vec<String> {
    let data = format!("<row r=\"1\"><c t=\"str\"><v>Name</v></c></row>{cells}");
    let mut book = workbook::xlsx(&[("Data", &data)], strings);
    if from_1904 {
        book = with(&book, "xl/workbook.xml", |text| {
            text.replace("<sheets>", "<workbookPr date1904=\"1\"/><sheets>")
        });
    }
    let report = run(&book, "Data", &StopSignal::default());
    let Some((_, Value::Table(table))) = report.outputs.first() else {
        panic!("{cells}: {:?}", report.terminal);
    };
    table
        .rows()
        .iter()
        .map(|row| row.cells().join("|"))
        .collect()
}

#[test]
fn values_are_those_that_excel_shows() {
    let strings = [
        " a ",
        "b</t></si><si><t xml:space=\"preserve\"> c </t></si><si><r><t>d</t></r><r><t xml:space=\"preserve\"> e</t></r><rPh><t>no</t></rPh></si><si/><si><t>f",
        "_x000D_|_x005F_x000D_|_xD83D__xDCF7_",
    ];
    let mut wrong = Vec::new();
    for (cell, expected) in [
        (r#"<c t="s"><v>0</v></c>"#, "a"),
        (r#"<c t="s"><v> 2 </v></c>"#, " c "),
        (r#"<c t="s"><v>3</v></c>"#, "d e"),
        (r#"<c t="s"><v>5</v></c>"#, "f"),
        (r#"<c t="s"><v>6</v></c>"#, "\r|_x000D_|📷"),
        (r#"<c t="inlineStr"><is><t>x &amp; y</t></is></c>"#, "x & y"),
        (
            r#"<c t="inlineStr"><is><r><t>x</t></r><r><t>y</t></r></is></c>"#,
            "xy",
        ),
        (r#"<c t="b"><v>1</v></c>"#, "TRUE"),
        (r#"<c t="b"><f>A1=2</f><v>0</v></c>"#, "FALSE"),
        (r#"<c t="e"><v>#DIV/0!</v></c>"#, "#DIV/0!"),
        (r#"<c t="e"><f>NA()</f><v>#N/A</v></c>"#, "#N/A"),
        (r#"<c t="str"><f>"a"&amp;"b"</f><v> ab </v></c>"#, " ab "),
        ("<c><v>1E3</v></c>", "1000"),
        ("<c><v>1.5e-3</v></c>", "0.0015"),
        ("<c><v>1E+20</v></c>", "100000000000000000000"),
        ("<c><v>-0.30000000000000004</v></c>", "-0.3"),
        ("<c><v>-0</v></c>", "0"),
        (r#"<c s="1"><v>1</v></c>"#, "1900-01-01"),
        (r#"<c s="1"><v>59</v></c>"#, "1900-02-28"),
        (r#"<c s="1"><v>61</v></c>"#, "1900-03-01"),
        (r#"<c s="1"><v>4.6014E4</v></c>"#, "2025-12-23"),
        (r#"<c s="2"><v>46014.5</v></c>"#, "2025-12-23 12:00:00"),
        (r#"<c s="4"><v>1.5</v></c>"#, "36:00:00"),
        (r#"<c s="99"><v>46014</v></c>"#, "46014"),
    ] {
        let found = values(&format!("<row r=\"2\">{cell}</row>"), &strings, false);
        if found != [expected] {
            wrong.push((cell, found, expected));
        }
    }
    let date = values(r#"<row r="2"><c s="1"><v>1</v></c></row>"#, &[], true);
    if date != ["1904-01-02"] {
        wrong.push(("1904", date, "1904-01-02"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    for refused in [
        r#"<c t="s"><v>7</v></c>"#,
        r#"<c t="s"><v>-1</v></c>"#,
        r#"<c t="s"><v>1.0</v></c>"#,
        r#"<c t="b"><v>2</v></c>"#,
        r#"<c t="n"><v>x</v></c>"#,
        r#"<c t="x"><v>1</v></c>"#,
        r#"<c><v>1</v><v>2</v></c>"#,
        r#"<c r="A0"><v>1</v></c>"#,
        r#"<c r="XFE2"><v>1</v></c>"#,
        "<c><v>1<!-- -->2</v></c>",
    ] {
        let data = format!("<row><c t=\"str\"><v>Name</v></c></row><row>{refused}</row>");
        let report = run(
            &workbook::xlsx(&[("Data", &data)], &strings),
            "Data",
            &StopSignal::default(),
        );
        assert!(
            matches!(report.terminal, Terminal::Failed(Failure::File(_))),
            "{refused}: {:?}",
            report.terminal
        );
    }
}

#[test]
fn cells_without_a_place_follow_the_one_before() {
    let head = r#"<row r="3"><c r="B3"><v>1</v></c><c><v>2</v></c><c r="E3"><v>4</v></c><c r="D3"><v>3</v></c></row>"#;
    let data = format!(
        "{head}<row/><row><c r=\"C5\"><v>5</v></c><c><v>6</v></c></row>\
         <row r=\"8\"><c r=\"B8\"><v>8</v></c></row><row r=\"7\"><c r=\"E7\"><v>7</v></c></row><row><c r=\"C8\"><v>9</v></c></row>"
    );
    let report = run(
        &workbook::xlsx(&[("Data", &data)], &[]),
        "Data",
        &StopSignal::default(),
    );
    let Some((_, Value::Table(table))) = report.outputs.first() else {
        panic!("{:?}", report.terminal);
    };
    let names: Vec<_> = table.columns().map(|c| c.name.to_owned()).collect();
    assert_eq!(names, ["1", "2", "3", "4"]);
    let rows: Vec<_> = table
        .rows()
        .iter()
        .map(|row| row.cells().join("|"))
        .collect();
    assert_eq!(rows, ["|||", "|5|6|", "|||", "|||7", "8|9||"]);
}

/// Merged cells have their value in the first; a hidden sheet is read by name;
/// what follows the cells changes nothing.
#[test]
fn merged_cells_and_hidden_sheets_are_read_as_before() {
    let data = r#"<row><c><v>1</v></c><c><v>2</v></c></row><row><c><v>3</v></c><c/></row><row><c/><c><v>4</v></c></row>"#;
    let mut book = workbook::xlsx(&[("Data", TWO), ("Shy", data)], &["x"]);
    book = with(&book, "xl/workbook.xml", |text| {
        text.replace("name=\"Shy\"", "name=\"Shy\" state=\"veryHidden\"")
    });
    let plain = run(&book, "Shy", &StopSignal::default());
    let more = "</sheetData><sheetProtection sheet=\"1\"/><mergeCells count=\"1\"><mergeCell ref=\"A2:B2\"/></mergeCells>\
        <conditionalFormatting><cfRule><formula>1</formula></cfRule></conditionalFormatting>";
    let merged = with(&book, "xl/worksheets/sheet2.xml", |text| {
        text.replace("</sheetData>", more)
    });
    let merged = run(&merged, "Shy", &StopSignal::default());
    for report in [plain, merged] {
        let Some((_, Value::Table(table))) = report.outputs.first() else {
            panic!("{:?}", report.terminal);
        };
        let rows: Vec<_> = table
            .rows()
            .iter()
            .map(|row| row.cells().join("|"))
            .collect();
        assert_eq!(rows, ["3|", "|4"]);
    }
    let missing = run(&book, "shy", &StopSignal::default()).terminal;
    assert_eq!(
        missing,
        Terminal::Failed(Failure::File(ReadError::MissingSheet))
    );
}
