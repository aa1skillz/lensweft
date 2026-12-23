//! Review: what very many short shared strings in an .xlsx file add to a run.
//! Each kind is measured in a process of its own: a heap that was large before
//! would hide what the next kind needs.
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

/// Reads two cells next to these strings, in this process.
fn measure(strings: &str) {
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
    let two: String = (0..2)
        .map(|n| format!(r#"<row><c t="s"><v>{n}</v></c></row>"#))
        .collect();
    run(&workbook::xlsx(&[("Data", &two)], &["Name", "x"]));
    let injected = format!("x</t></si>{strings}<si><t>");
    let book = workbook::xlsx(&[("Data", &two)], &["Name", &injected]);
    drop(injected);
    let before = review9::memory("VmRSS:");
    review9::reset_peak();
    run(&book);
    let took = review9::memory("VmHWM:") - before;
    println!(
        "{} KiB of file, {took} MiB more, from {before} MiB",
        book.len() >> 10
    );
    let table = MAX_TABLE_CELLS * 56 + MAX_TABLE_TEXT + MAX_TABLE_FILE_BYTES;
    let limit = (table >> 20) as u64;
    assert!(took <= limit, "allowed {limit} MiB more, took {took} MiB");
}

/// Tags that the strings can have, next to those of the file around them.
const TAGS: usize = 4 * MAX_TABLE_CELLS - 20;

#[test]
#[ignore = "run alone by the test below"]
fn empty() {
    measure(&"<si/>".repeat(TAGS));
}

#[test]
#[ignore = "run alone by the test below"]
fn one_letter() {
    measure(&"<si><t>a</t></si>".repeat(TAGS / 4));
}

#[test]
#[ignore = "run alone by the test below"]
fn forty_letters() {
    measure(&format!("<si><t>{}</t></si>", "a".repeat(40)).repeat(TAGS / 4));
}

#[test]
#[ignore = "run alone by the test below"]
fn long_in_pieces() {
    let piece = format!("<r><t>{}</t></r>", "a".repeat(MAX_TABLE_TEXT));
    measure(&format!("<si>{}</si>", piece.repeat(3)));
}

#[test]
fn many_shared_strings_add_at_most_one_table() {
    let mut over = Vec::new();
    for name in ["empty", "one_letter", "forty_letters", "long_in_pieces"] {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture", name])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        let line = said.lines().find(|line| line.contains("MiB more"));
        println!("{name}: {}", line.expect("the child measured"));
        if !child.status.success() {
            over.push(name);
        }
    }
    assert!(over.is_empty(), "more than one table: {over:?}");
}
