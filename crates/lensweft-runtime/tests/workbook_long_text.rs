//! What one very long text in an .xlsx file adds to a run. One test in this
//! file, because the memory of the whole process is measured.
#![cfg(target_os = "linux")]
#[path = "support/review9.rs"]
mod review9;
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

fn read_data(bytes: &[u8]) -> RunReport {
    let path = literal("FilePath", json!("a.xlsx"));
    Run {
        wire: &wire(
            &[("out", "DataTable", "output")],
            vec![read_from("read", "excel.read_file", path, "out")],
        ),
        columns: &[],
        files: &review9::Keeping::new(vec![("a.xlsx", bytes)]),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

#[test]
fn one_very_long_text_is_counted_but_never_copied() {
    const MIB: usize = 1024 * 1024;
    // Three copies of it are more than the limit below.
    const LONG: usize = 64 * MIB;
    let cells = |count: usize| {
        let cell = "<row><c t=\"s\"><v>0</v></c></row>";
        cell.repeat(count)
    };
    let names = r#"<row><c t="s"><v>1</v></c></row>"#;
    let long = "y".repeat(LONG);
    // Comments, and what only looks like a tag, do not end a text.
    let split = ["y".repeat(LONG / 2), "y".repeat(LONG / 2)].join("<!-- <a> -->");
    let quoted = format!("<![CDATA[{}<a>{}]]>", &long[..LONG / 2], &long[..LONG / 2]);
    let inline = format!("<row><c t=\"inlineStr\"><is><t>{long}</t></is></c></row>");
    let book = |data: &str, text: &str| workbook::xlsx(&[("Data", data)], &[text, "Name"]);
    let used = |count| [names, &cells(count)].concat();
    let shapes = [
        ("not used", book(&used(0), &long), 0),
        ("used often", book(&used(1000), &long), 1000 * LONG),
        ("with a comment", book(&used(1), &split), LONG),
        ("as it is", book(&used(1), &quoted), LONG),
        ("in the sheet", book(&[names, &inline].concat(), ""), LONG),
    ];
    // The code of the program is loaded before anything is measured.
    let small = workbook::xlsx(&[("Data", names)], &["", "Name"]);
    assert_eq!(read_data(&small).terminal, Terminal::Succeeded);
    let mut worst = 0;
    for (name, bytes, text) in shapes {
        let before = review9::memory("VmRSS:");
        review9::reset_peak();
        let report = read_data(&bytes);
        let took = review9::memory("VmHWM:") - before;
        println!("{name}: {:?}, {took} MiB more", report.terminal);
        worst = worst.max(took);
        let Terminal::Failed(Failure::File(ReadError::OverLimit(excess))) = report.terminal else {
            assert_eq!((report.terminal, text), (Terminal::Succeeded, 0), "{name}");
            continue;
        };
        assert_eq!(excess.what, Quantity::TableText, "{name}");
        // The names, and marks that belong to the file and not to the text.
        assert!(
            excess.found.abs_diff(text as u64) < 100,
            "{name}: {excess:?}"
        );
    }
    // The largest table by the estimate, its text and its file.
    let table = MAX_TABLE_CELLS * 56 + MAX_TABLE_TEXT + MAX_TABLE_FILE_BYTES;
    assert!(worst <= (table / MIB) as u64, "{worst} MiB");
}
