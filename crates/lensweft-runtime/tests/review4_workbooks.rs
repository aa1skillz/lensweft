//! Review of hostile workbooks: damage at any place ends in a table or a named
//! refusal, never in a crash, and the deadline ends the work inside a library.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/old_workbook.rs"]
mod old_workbook;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::json;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tables::*;

/// Gives these bytes to every step, as a granted file would.
struct Bytes(Vec<u8>);

impl FileHost for Bytes {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(
        &self,
        _: FileRead<'_>,
        limit: usize,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        if self.0.len() > limit {
            return Err(ReadError::TooLarge);
        }
        Ok(self.0.clone())
    }

    fn info(&self, _: FileRead<'_>, _: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
        Err(ReadError::Denied)
    }

    fn exists(&self, _: FileRead<'_>, _: &ReadCheck<'_>) -> Result<bool, ReadError> {
        Err(ReadError::Denied)
    }

    fn list(
        &self,
        _: FileRead<'_>,
        _: &dyn Fn(&str) -> bool,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<String>, ReadError> {
        Err(ReadError::Denied)
    }
}

/// The end of a run that reads sheet Data, and how long it took.
fn read_data(bytes: Vec<u8>, allowed: Duration) -> (Terminal, Duration) {
    let wire = wire(
        &[("out", "DataTable", "output")],
        vec![read_from(
            "read",
            "excel.read_file",
            literal("FilePath", json!("synthetic")),
            "out",
        )],
    );
    let key = run_key(&wire);
    let started = Instant::now();
    let report = run_with(
        Request {
            workflow: &wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &HashMap::new(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(allowed).unwrap(),
        },
        Host {
            columns: &[],
            files: &Bytes(bytes),
            ..Host::default()
        },
        &|_| {},
    );
    (report.terminal, started.elapsed())
}

fn ends_well(bytes: Vec<u8>, what: &str) {
    let (terminal, took) = read_data(bytes, Duration::from_secs(20));
    assert!(
        matches!(
            terminal,
            Terminal::Succeeded | Terminal::Failed(Failure::File(_) | Failure::Limit)
        ),
        "{what}: {terminal:?}"
    );
    assert!(took < Duration::from_secs(5), "{what}: took {took:?}");
}

/// The same sequence every time.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit as u64).unwrap()
    }
}

#[test]
fn a_damaged_old_workbook_ends_in_a_table_or_a_refusal() {
    let cells = (0..12)
        .flat_map(|n| {
            if n < 4 {
                old_workbook::shared(0, n, u32::from(n))
            } else {
                old_workbook::number(n / 4, n % 4, n % 5, f64::from(n) * 1.5)
            }
        })
        .collect();
    let good = old_workbook::xls(&[("Data", cells)], &["a", "b", "c", "d"]);
    let used: Vec<_> = (0..good.len()).filter(|&at| good[at] != 0).collect();
    let mut random = Random(0x5eed_1234_abcd_0001);
    for round in 0..4000 {
        let mut bad = good.clone();
        for _ in 0..=random.below(4) {
            let near = used[random.below(used.len())] + random.below(4);
            let value = [0, 1, 0x7f, 0x80, 0xff, 0xfe][random.below(6)];
            if let Some(byte) = bad.get_mut(near) {
                *byte = value;
            }
        }
        if round % 10 == 0 {
            bad.truncate(random.below(good.len()));
        }
        ends_well(bad, &format!("round {round}"));
    }
}

#[test]
fn a_damaged_sheet_ends_in_a_table_or_a_refusal() {
    let good = concat!(
        r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>b</t></is></c></row>"#,
        r#"<row r="2"><c r="A2" s="1"><v>45000.5</v></c><c r="B2" t="b"><v>1</v></c></row>"#,
        r#"<row r="3"><c r="A3" t="e"><v>#N/A</v></c><c r="B3" t="str"><f>A1</f><v>x</v></c></row>"#,
    );
    let mut random = Random(0x5eed_1234_abcd_0002);
    let parts = [
        "",
        "-1",
        "0",
        "99999999999999999999",
        "1e999",
        "NaN",
        "XFE1",
        "A1048577",
        "<",
        "&",
        "&#0;",
        "\"",
        ">",
        "/",
        "ZZZZZZZZ9",
        "s",
        "<v>",
        "</row>",
    ];
    for round in 0..4000 {
        let mut bad = good.to_owned();
        for _ in 0..=random.below(3) {
            let from = random.below(bad.len());
            let to = (from + random.below(4)).min(bad.len());
            bad.replace_range(from..to, parts[random.below(parts.len())]);
        }
        let bytes = workbook::xlsx(&[("Data", &bad)], &["a"]);
        ends_well(bytes, &format!("round {round}: {bad}"));
    }
}

/// Each expands to several megabytes in memory. A run with little time left
/// must end soon after its deadline.
#[test]
fn the_deadline_ends_the_work_inside_a_library() {
    let many = 7 * 1024 * 1024;
    let fill = |text: &str| text.repeat(many / text.len());
    let long = "x".repeat(many);
    let sheets = [
        ("cells", fill("<row><c/></row>")),
        ("empty rows", fill("<row/>")),
        ("depth", fill("<a>")),
        (
            "one text",
            format!(r#"<row><c t="str"><v>{long}</v></c></row>"#),
        ),
        ("one name", format!("<{long}/>")),
        ("comments", fill("<!---->")),
    ];
    for (what, data) in &sheets {
        let bytes = workbook::xlsx(&[("Data", data)], &[]);
        assert!(bytes.len() < 1024 * 1024, "{what}: {}", bytes.len());
        let (terminal, took) = read_data(bytes, Duration::from_millis(100));
        println!("{what}: {terminal:?} after {took:?}");
        assert!(took < Duration::from_secs(3), "{what}: took {took:?}");
    }
    let strings = vec![""; many / "<si><t></t></si>".len()];
    let bytes = workbook::xlsx(&[("Data", "")], &strings);
    let (terminal, took) = read_data(bytes, Duration::from_millis(100));
    println!("strings: {terminal:?} after {took:?}");
    assert!(took < Duration::from_secs(3), "strings: took {took:?}");
}
