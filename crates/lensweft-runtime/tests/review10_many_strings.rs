//! Review: what very many short shared strings in an .xlsx file add to a run.
//! One test in this file, because the memory of the whole process is measured.
#![cfg(target_os = "linux")]
#[path = "support/review9.rs"]
mod review9;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use lensweft_runtime::{limits::*, runtime_v1::*};
use lensweft_wait::StopSignal;
use serde_json::json;
use std::collections::HashMap;
use tables::*;

#[test]
fn many_short_strings_add_at_most_one_table() {
    let run = |bytes: &[u8]| {
        let path = literal("FilePath", json!("a.xlsx"));
        let report = Run {
            wire: &wire(
                &[("out", "DataTable", "output")],
                vec![read_from("read", "excel.read_file", path, "out")],
            ),
            columns: &[],
            files: &review9::Keeping::new(vec![("a.xlsx", bytes)]),
            stop: &StopSignal::default(),
            inputs: HashMap::new(),
        }
        .report();
        assert_eq!(report.terminal, Terminal::Succeeded);
    };
    let names = r#"<row><c t="s"><v>0</v></c></row>"#;
    let two = names.to_owned() + r#"<row><c t="s"><v>1</v></c></row>"#;
    // The tags around the names and the two parts of the list need a few.
    let most = 4 * MAX_TABLE_CELLS - 20;
    let runs = "<r><t>abcdefgh</t></r>".repeat(4);
    let shapes = [
        ("empty", "<si/>".repeat(most)),
        ("one letter", "<si><t>a</t></si>".repeat(most / 4)),
        (
            "40 letters",
            format!("<si><t>{}</t></si>", "a".repeat(40)).repeat(most / 4),
        ),
        ("rich", format!("<si>{runs}</si>").repeat(most / 18)),
        (
            "one of 96 MiB in runs",
            format!(
                "<si>{}</si>",
                format!("<r><t>{}</t></r>", "a".repeat(32 << 20)).repeat(3)
            ),
        ),
    ];
    run(&workbook::xlsx(&[("Data", &two)], &["Name", "x"]));
    let table = MAX_TABLE_CELLS * 56 + MAX_TABLE_TEXT + MAX_TABLE_FILE_BYTES;
    let limit = (table >> 20) as u64;
    let mut over = Vec::new();
    for (name, strings) in shapes {
        let injected = format!("x</t></si>{strings}<si><t>");
        let book = workbook::xlsx(&[("Data", &two)], &["Name", &injected]);
        drop((strings, injected));
        let before = review9::memory("RssAnon:");
        let start = review9::memory("VmRSS:");
        review9::reset_peak();
        run(&book);
        let took = review9::memory("VmHWM:") - start;
        println!(
            "{name}: file {} KiB, {took} MiB more (from {before} MiB)",
            book.len() >> 10
        );
        if took > limit {
            over.push((name, took));
        }
    }
    assert!(over.is_empty(), "allowed {limit} MiB more, took {over:?}");
}
