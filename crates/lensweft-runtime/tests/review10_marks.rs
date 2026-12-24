//! Review of very long texts in an .xlsx file. No table can hold them, so the
//! whole file is refused, and no text is ever changed or miscounted for them.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use lensweft_runtime::{limits::*, runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::json;
use std::collections::HashMap;
use tables::*;

const MIB: usize = 1024 * 1024;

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

/// The start of the cells of a table, for a message.
fn starts(report: &RunReport) -> Vec<String> {
    match report.outputs.first() {
        Some((_, Value::Table(table))) => table
            .rows()
            .iter()
            .take(3)
            .map(|row| row.cells()[0].chars().take(20).collect())
            .collect(),
        _ => Vec::new(),
    }
}

#[test]
fn text_that_looks_like_a_mark_is_counted_as_it_is() {
    // Marks once stood for texts that were left out.
    let long = "y".repeat(MAX_TABLE_TEXT + 1);
    let zeros = format!("\u{F8FF}{}\u{F8FF}", "0".repeat(8 * MIB));
    let data = column_of([0].into_iter().chain([1; 20]));
    let found = |strings: &[&str]| {
        let report = read_data(&workbook::xlsx(&[("Data", &data)], strings));
        let found = too_much_text(&report);
        assert!(
            found.is_some(),
            "160 MiB of text ended in {:?}, {:?}",
            report.terminal,
            starts(&report)
        );
        found
    };
    assert_eq!(
        found(&["Name", &zeros]),
        Some((4 + 20 * zeros.len()) as u64)
    );
    // The long text is on no sheet. It alone refuses the file.
    assert_eq!(found(&["Name", &zeros, &long]), Some(long.len() as u64));
}

#[test]
fn a_mark_is_never_shown_as_the_text_of_a_cell() {
    let long = "y".repeat(MAX_TABLE_TEXT + 1);
    // One text in two pieces with their own format; the first is one character.
    let rich = format!("Name</t></si><si><r><t>\u{F8FF}</t></r><r><t>{long}</t></r></si><si><t>");
    let book = workbook::xlsx(&[("Data", &column_of([0, 1]))], &[&rich]);
    let report = read_data(&book);
    assert!(
        too_much_text(&report).is_some(),
        "{:?} with the cell {:?}",
        report.terminal,
        starts(&report)
    );
}

#[test]
fn a_text_that_fits_is_read_however_it_is_written() {
    let mut wrong = Vec::new();
    for (name, raw, text) in [
        ("entities", "&amp;".repeat(7 * MIB), "&".repeat(7 * MIB)),
        (
            "comment",
            format!("ab<!--{}-->c", "-x".repeat(17 * MIB)),
            "abc".to_owned(),
        ),
        (
            "space",
            format!("{}abc", " ".repeat(33 * MIB)),
            "abc".to_owned(),
        ),
    ] {
        let book = workbook::xlsx(&[("Data", &column_of([0, 1]))], &["Name", &raw]);
        let report = read_data(&book);
        if report.terminal != Terminal::Succeeded {
            wrong.push((name, text.len(), report.terminal));
            continue;
        }
        assert!(output(&report, "out")[1] == text, "{name}");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Small texts are as written, and a long one elsewhere refuses the whole file.
#[test]
fn a_long_text_elsewhere_refuses_the_whole_file() {
    let strings = [
        "Name",
        "a &lt;b&gt; &amp; &#x1EBF;&#128039;",
        "<![CDATA[<c> & ]]>d<!-- > <x> -->e",
        "  trimmed  ",
        "x</t></si><si><t xml:space=\"preserve\">  kept \n </t></si><si><t>y",
        "_x000D_ _x005F_x0041_",
        "z</t></si><si><r><rPr><b/></rPr><t>rich</t></r><r><t xml:space=\"preserve\"> text</t></r><rPh><t>no</t></rPh></si><si><t>w",
        "v</t></si><p:si><p:t>other prefix</p:t></p:si><si><t>u",
        "\u{F8FF}12\u{F8FF}",
        "\u{F8FF}",
    ];
    let texts = |strings: &[&str]| {
        let book = workbook::xlsx(&[("Data", &column_of(0..16))], strings);
        let report = read_data(&book);
        assert_eq!(report.terminal, Terminal::Succeeded);
        output(&report, "out")
    };
    let plain = texts(&strings);
    assert_eq!(plain[1], "a <b> & ế🐧");
    assert_eq!(plain[2], "<c> & de");
    assert_eq!(plain[3], "trimmed");
    let long = "y".repeat(MAX_TABLE_TEXT + 1);
    let mut with_long = strings.to_vec();
    with_long.push(&long);
    let book = workbook::xlsx(&[("Data", &column_of(0..16))], &with_long);
    let report = read_data(&book);
    assert_eq!(too_much_text(&report), Some(long.len() as u64));
    assert!(report.outputs.is_empty());
}
