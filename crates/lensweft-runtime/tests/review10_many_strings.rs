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

/// MiB that the shared strings of one file may add while it is read.
const LIMIT: u64 = 200;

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
        // A refusal is fine too, if it comes in time.
        match report.terminal {
            Terminal::Succeeded | Terminal::Failed(Failure::File(_)) => report.terminal,
            other => panic!("{other:?}"),
        }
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
    let started = std::time::Instant::now();
    let end = run(&book);
    let time = started.elapsed();
    let took = review9::memory("VmHWM:") - before;
    println!(
        "{} KiB of file, {took} MiB more, from {before} MiB, {end:?} in {time:?}",
        book.len() >> 10
    );
    assert!(took <= LIMIT, "allowed {LIMIT} MiB more, took {took} MiB");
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

// calamine ignores these places for `<v>` and `</sst>`, and reads on.

#[test]
#[ignore = "run alone by the test below"]
fn after_an_open_value() {
    measure(&format!(
        "<si><v></si>{}",
        "<si/>".repeat(100 * 1024 * 1024 / 5)
    ));
}

#[test]
#[ignore = "run alone by the test below"]
fn after_an_end_inside_a_string() {
    measure(&format!(
        "<si><a></sst></si>{}",
        "<si/>".repeat(100 * 1024 * 1024 / 5)
    ));
}

/// Strings that take 183 MiB, just within the limit.
const STRINGS: usize = 8_000_000;

/// calamine keeps the comments of a text in memory until its end.
#[test]
#[ignore = "run alone by the test below"]
fn comments_in_a_text() {
    let comments = "<!---->".repeat(80 * 1024 * 1024 / 7);
    measure(&format!(
        "{}<si><t>{comments}</t></si>",
        "<si/>".repeat(STRINGS)
    ));
}

/// A string with an escape keeps the room of its longer form.
#[test]
#[ignore = "run alone by the test below"]
fn escaped_letters() {
    let string = format!("<si><t>{}</t></si>", "_x0041_".repeat(64));
    let strings = string.repeat(80 * 1024 * 1024 / string.len());
    measure(&format!("{}{strings}", "<si/>".repeat(STRINGS - 800_000)));
}

#[test]
fn many_shared_strings_add_at_most_200_mib() {
    let mut over = Vec::new();
    let children = [
        "empty",
        "one_letter",
        "forty_letters",
        "long_in_pieces",
        "after_an_open_value",
        "after_an_end_inside_a_string",
        "comments_in_a_text",
        "escaped_letters",
    ]
    .map(|name| {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture", name])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        (name, child)
    });
    for (name, child) in children {
        let child = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        let line = said.lines().find(|line| line.contains("MiB more"));
        println!("{name}: {}", line.expect("the child measured"));
        if !child.status.success() {
            over.push(name);
        }
    }
    assert!(over.is_empty(), "more than {LIMIT} MiB: {over:?}");
}
