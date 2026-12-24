//! What the first version of the table steps does, pinned before a second
//! version exists beside it. The digests were taken from the code as it was
//! then; a change of any wire, cell, order or outcome changes them.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::workflow::{column_identity::saved::decode_for_run, OpenedWorkflow};
use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use tables::*;

struct Memory(String);

impl FileHost for Memory {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok(self.0.clone().into_bytes())
    }
}

const NAMES: [&str; 3] = [
    "column_p_0000000000000001:a",
    "column_p_0000000000000002:b",
    "column_p_0000000000000003:id",
];

fn run(steps: Vec<serde_json::Value>, csv: &str) -> (Vec<u8>, RunReport) {
    let tables = [
        "raw", "kept", "sorted", "valid", "errors", "counted", "once", "again", "joined", "alone",
    ];
    let mut body = vec![read("read", "a.csv", "raw")];
    body.extend(steps);
    let wire = wire(&tables.map(|name| (name, "DataTable", "output")), body);
    let report = Run {
        wire: &wire,
        columns: &[],
        files: &Memory(csv.to_owned()),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    (wire, report)
}

/// The reason for version 2: text order puts 100 before 9.
#[test]
fn version_1_compares_numbers_and_dates_as_text() {
    let csv = "a,b,id\n100,31/01/2026,1\n9,01/02/2026,2\n25,15/12/2025,3\n";
    let (_, report) = run(
        vec![sort("sort", "raw", &[(NAMES[0], "asc")], "sorted")],
        csv,
    );
    assert_eq!(
        output(&report, "sorted"),
        [
            "a|b|id",
            "100|31/01/2026|1",
            "25|15/12/2025|3",
            "9|01/02/2026|2"
        ]
    );
    let (_, report) = run(
        vec![sort("sort", "raw", &[(NAMES[1], "asc")], "sorted")],
        csv,
    );
    assert_eq!(
        output(&report, "sorted"),
        [
            "a|b|id",
            "9|01/02/2026|2",
            "25|15/12/2025|3",
            "100|31/01/2026|1"
        ]
    );
    // An amount written in another way is another text.
    let (_, report) = run(
        vec![filter("filter", "raw", &[(NAMES[0], "eq", "9.0")], "kept")],
        csv,
    );
    assert_eq!(output(&report, "kept"), ["a|b|id"]);
}

const CELLS: [&str; 16] = [
    "", " ", "a", "A", "á", "a,b", "10", "9", "100", "-1", "1.5", "1,5", "n/a", "Ｋ", "ss", "ß",
];

fn hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn version_1_wires_and_results_are_what_they_were() {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 11).unwrap() % limit
    };
    let (mut wires, mut results) = (Sha256::new(), Sha256::new());
    for size in [0, 1, 2, 40, 1023, 1025, 3000] {
        let mut csv = "a,b,id\n".to_owned();
        for n in 0..size {
            let (a, b) = (CELLS[below(16)], CELLS[below(16)]);
            csv += &format!("\"{a}\",\"{b}\",{n}\n");
        }
        for round in 0..4 {
            let way = ["asc", "desc"];
            let op = ["eq", "ne", "contains", "starts_with"][round];
            let some = CELLS[1 + below(15)];
            let clauses = [(NAMES[0], op, some), (NAMES[1], "ne", CELLS[below(16)])];
            let one = |name| keys("raw", &[name]);
            let steps = vec![
                sort(
                    "sort",
                    "raw",
                    &[(NAMES[0], way[round % 2]), (NAMES[1], way[round / 2])],
                    "sorted",
                ),
                filter("filter", "raw", &clauses, "kept"),
                step(
                    "validate",
                    "data.validate",
                    json!({"table":from("raw"),"schema":rules("raw", &clauses)}),
                    json!({"valid":"valid","errors":"errors"}),
                ),
                group("group", "raw", &[NAMES[1], NAMES[0]], "n", "counted"),
                step(
                    "dedupe",
                    "data.deduplicate",
                    json!({"table":from("raw"),"keys":one(NAMES[round % 2]),
                        "policy":literal("Text", json!("keep_first"))}),
                    json!({"table":"once","duplicates":"again"}),
                ),
                step(
                    "join",
                    "data.join",
                    json!({"left":from("raw"),"right":from("once"),
                        "keys":pairs("raw", "once", &[(NAMES[2], NAMES[2])]),
                        "mode":literal("Text", json!("inner")),
                        "cardinality":literal("Text", json!("one_to_one"))}),
                    json!({"table":"joined","unmatched":"alone"}),
                ),
            ];
            let (wire, report) = run(steps, &csv);
            // The editor opens these steps and saves the same bytes.
            let OpenedWorkflow::Editable(draft) = decode_for_run(&wire).unwrap() else {
                panic!("a saved table step reopens")
            };
            wires.update(draft.to_bytes().unwrap());
            results.update(format!("{size} {round} {:?}\n", report.terminal));
            let mut outputs: Vec<_> = report.outputs.iter().collect();
            outputs.sort_by_key(|(name, _)| name.as_str());
            for (name, value) in outputs {
                let Value::Table(table) = value else {
                    panic!("only tables")
                };
                results.update(format!("{}\n{:?}\n", name.as_str(), show(table)));
            }
        }
    }
    assert_eq!(
        [hex(wires.finalize()), hex(results.finalize())],
        [
            "42607df1a411f26518f7b49241cf75247f5d0276dda7a7840ed720399bd24450",
            "4d96f9fea0e0475e63e8e323bd8abcb1ed33f7f2ca5c4f3d3c8af2e7d359887a",
        ]
    );
}
