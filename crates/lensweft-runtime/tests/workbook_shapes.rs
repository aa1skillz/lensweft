//! What the largest parts of an .xlsx file add to a run, for every shape that
//! is read. Each is measured in a process of its own: a heap that was large
//! before would hide what the next one needs.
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
use lensweft_wait::{Deadline, StopSignal};
use serde_json::json;
use std::{collections::HashMap, time::Duration};
use tables::*;

/// MiB that one file may add while it is read, the table included.
/// A table of two million rows is 198 of them by itself: 104 bytes for each.
const LIMIT: u64 = 200;
/// Of the 128 MiB that sheets and strings may unpack into.
const ROOM: usize = 127 * 1024 * 1024;
const TEXT: usize = MAX_TABLE_TEXT;
const WIDTH: usize = 64;
const CELLS: usize = MAX_TABLE_CELLS - 2;

fn run(bytes: &[u8]) -> Terminal {
    let path = literal("FilePath", json!("a.xlsx"));
    let wire = wire(
        &[("out", "DataTable", "output")],
        vec![read_from("read", "excel.read_file", path, "out")],
    );
    let key = run_key(&wire);
    let request = Request {
        workflow: &wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: key.generation,
        inputs: &HashMap::new(),
        control: &StopSignal::default().control(),
        // As in Studio. Without optimization some take most of it.
        deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
    };
    let host = Host {
        columns: &Vec::new(),
        files: &review9::Keeping::new(vec![("a.xlsx", bytes)]),
        ..Host::default()
    };
    run_with(request, host, &|_| {}).terminal
}

/// Reads this sheet and these strings, both after a small table.
fn measure(data: &str, strings: &str) {
    let two: String = (0..2)
        .map(|n| format!(r#"<row><c t="s"><v>{n}</v></c></row>"#))
        .collect();
    let small = workbook::xlsx(&[("Data", &two)], &["Name", "x"]);
    assert_eq!(run(&small), Terminal::Succeeded);
    let data = format!("{two}{data}");
    let injected = format!("x</t></si>{strings}<si><t>");
    let book = workbook::xlsx(&[("Data", &data)], &["Name", &injected]);
    drop((data, injected));
    let before = review9::memory("VmRSS:");
    review9::reset_peak();
    let started = std::time::Instant::now();
    let end = run(&book);
    let time = started.elapsed();
    let took = review9::memory("VmHWM:") - before;
    println!("{took} MiB more, {end:?} in {time:?}");
    assert_eq!(end, Terminal::Succeeded);
    assert!(took <= LIMIT, "allowed {LIMIT} MiB more, took {took} MiB");
}

fn fill(text: &str, size: usize) -> String {
    text.repeat(size / text.len())
}

fn letters(length: usize) -> String {
    format!("<si><t>{}</t></si>", "a".repeat(length))
}

/// Almost as many cells as a table may have, in wide rows with a header.
fn rows(cell: &str) -> String {
    let header: String = (0..WIDTH)
        .map(|n| format!(r#"<c t="str"><v>{n}</v></c>"#))
        .collect();
    let row = format!("<row>{}</row>", cell.repeat(WIDTH));
    row.repeat(CELLS / WIDTH - 4) + &format!(r#"<row r="1">{header}</row>"#)
}

macro_rules! shapes {
    ($($name:ident: $data:expr, $strings:expr;)*) => {
        $(
            #[test]
            #[ignore = "run alone by the test below"]
            fn $name() {
                measure(&$data, &$strings);
            }
        )*
        const SHAPES: &[&str] = &[$(stringify!($name)),*];
    };
}

shapes! {
    empty_strings: "", fill("<si/>", ROOM);
    long_strings: "", fill(&letters(TEXT - 30), ROOM);
    pieces: "", format!("<si>{}</si>{}", fill("<r><t>abcdefgh</t></r>", 2 * TEXT), fill("<si/>", ROOM - 2 * TEXT));
    escapes: "", fill(&format!("<si><t>{}</t></si>", fill("_x0041_", TEXT - 30)), ROOM);
    line_ends: "", fill(&format!("<si><t>{}</t></si>", fill("a\r", TEXT - 30)), ROOM);
    entities: "", fill(&format!("<si><t>{}</t></si>", fill("&lt;", TEXT)), ROOM);
    space_before: "", format!("<si><t>{}a</t></si>", " ".repeat(ROOM));
    space_after: "", format!("<si><t>a{}</t></si>", " ".repeat(ROOM));
    one_comment: "", format!("<!--{}-->", "-x".repeat(ROOM / 2));
    comments_in_a_text: "", format!("<si><t>{}</t></si>", fill("<!---->", ROOM));
    long_attributes: "", fill(&format!("<si><t a=\"{}\">a</t></si>", "x".repeat(1_000_000)), ROOM);
    long_phonetic: "", format!("<si><rPh><t>{}</t></rPh></si>", "x".repeat(ROOM));
    long_formula: format!("<row><c><f>{}</f><v>1</v></c></row>", "x".repeat(ROOM)), "";
    strings_and_cells: "<row><c><v>1</v></c></row>".repeat(CELLS), fill("<si/>", ROOM - 27 * CELLS);
    full_table: "<row><c t=\"str\"><v>abcdefghijklmno</v></c></row>".repeat(CELLS), "";
    long_strings_and_cells: rows("<c><v>1</v></c>"), fill(&letters(TEXT / 2), ROOM - 16 * CELLS);
    replaced_cells: rows(r#"<c r="A5"><v>1</v></c>"#), fill(&letters(TEXT / 2), ROOM - 23 * CELLS);
    long_text_and_cells: format!("<row><c t=\"str\"><v>{}</v></c></row>{}",
        "a".repeat(TEXT - CELLS - 100), rows("<c><v>1</v></c>")),
        fill(&letters(TEXT / 8), ROOM - TEXT - 15 * CELLS);
    empty_cells: format!("<row><c r=\"A1048576\"><v>1</v></c></row>{}",
        fill("<row r=\"5\"><c t=\"str\"><v/></c></row>", ROOM - 1000)), "";
}

#[test]
fn every_shape_adds_at_most_200_mib() {
    let mut over = Vec::new();
    // A few at a time: each holds its test data too.
    for some in SHAPES.chunks(4) {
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
    assert!(
        over.is_empty(),
        "more than {LIMIT} MiB, or not read: {over:?}"
    );
}
