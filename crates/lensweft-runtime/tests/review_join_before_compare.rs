//! Independent review of Compare tables: Join versions 1 and 2 give what they
//! gave before it. The digest was taken at c92e3f8f, where `data.join` had no
//! version 3, with this same file. All data is synthetic.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fmt::Write};
use tables::*;

const BEFORE_COMPARE: &str = "4aec72d814ee08bb0bde813cd95e5bf0c9ded0eeaa0ca18678ccb2efa523acf1";

struct Files([String; 2]);

impl FileHost for Files {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(
        &self,
        read: FileRead<'_>,
        _: usize,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        Ok(self.0[usize::from(read.path == "r.csv")]
            .clone()
            .into_bytes())
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((z ^ (z >> 31)) % limit as u64).unwrap()
    }
}

const CELLS: [&str; 18] = [
    "",
    " ",
    "a",
    "A",
    " a",
    "Đ",
    "đ",
    "1",
    "01",
    "1.0",
    "1,0",
    "1.000",
    "1000",
    "?",
    "01/02/2026",
    "2026-02-01",
    "13/01/2026",
    "02/01/2026",
];

fn csv(r: &mut Random, names: [&str; 3], few: usize) -> String {
    let mut text = names.join(",");
    for n in 0..r.below(8) {
        let [a, b] = [(); 2].map(|()| CELLS[r.below(CELLS.len()) / few]);
        write!(text, "\n\"{a}\",\"{b}\",row {n}").unwrap();
    }
    text
}

fn rule(r: &mut Random) -> ([Json; 2], bool) {
    let sign = |r: &mut Random| [(".", ""), (",", "."), (".", ",")][r.below(3)];
    let day = |r: &mut Random| ["yyyy-MM-dd", "dd/MM/yyyy", "MM/dd/yyyy"][r.below(3)];
    match r.below(4) {
        0 | 1 => {
            let case = r.below(2) == 0;
            ([typed::text(case), typed::text(case)], r.below(2) == 0)
        }
        2 => (
            [(); 2].map(|()| {
                let (d, g) = sign(r);
                typed::number(d, g)
            }),
            false,
        ),
        _ => ([(); 2].map(|()| typed::date(day(r))), false),
    }
}

#[test]
fn random_joins_of_versions_1_and_2_are_unchanged() {
    let (mut seen, mut ended) = (Sha256::new(), HashMap::<String, usize>::new());
    for seed in 0..1500 {
        let r = &mut Random(seed);
        let few = 1 + r.below(3);
        let left = csv(r, ["a", "b", "c"], few);
        let right = csv(r, ["x", "y", "z"], few);
        let both = r.below(2) == 0;
        let join = if seed % 3 == 0 {
            let names: &[_] = if both {
                &[("a", "x"), ("b", "y")]
            } else {
                &[("a", "x")]
            };
            step(
                "join",
                "data.join",
                json!({"left":from("l"),"right":from("r"),"keys":pairs("l", "r", names),
                    "mode":literal("Text", json!("inner")),
                    "cardinality":literal("Text", json!("one_to_one"))}),
                json!({"table":"both","unmatched":"alone"}),
            )
        } else {
            let mut keys = vec![];
            for names in [["a", "x"], ["b", "y"]]
                .into_iter()
                .take(1 + usize::from(both))
            {
                let (sides, spaces) = rule(r);
                keys.push((names, sides, spaces));
            }
            let alone = ["keep", "leave_out"][r.below(2)];
            let several = ["refuse", "first", "every"][r.below(3)];
            let added = [None, Some(&["z"][..]), Some(&[][..])][r.below(3)];
            typed::typed_join(
                "join",
                ["l", "r"],
                &keys,
                [alone, several],
                added,
                ["both", "alone"],
            )
        };
        let wire = wire(
            &["l", "r", "both", "alone"].map(|name| (name, "DataTable", "output")),
            vec![
                read("read1", "l.csv", "l"),
                read("read2", "r.csv", "r"),
                join,
            ],
        );
        let names = [("l", "a"), ("l", "b"), ("r", "x"), ("r", "y")];
        let report = Run {
            wire: &wire,
            columns: &names.map(|(table, name)| (column(table, name), name.to_owned())),
            files: &Files([left, right]),
            stop: &StopSignal::default(),
            inputs: HashMap::new(),
        }
        .report();
        let mut told = format!("{seed} {:?} {:?}", report.terminal, report.refused_column);
        *ended.entry(format!("{:?}", report.terminal)).or_default() += 1;
        if report.terminal == Terminal::Succeeded {
            for name in ["both", "alone"] {
                write!(told, " {:?}", output(&report, name)).unwrap();
            }
        }
        for step in &report.cells {
            write!(told, " {} {:?}", step.runs, step.keys).unwrap();
        }
        for table in &report.tables {
            write!(told, " {table:?}").unwrap();
        }
        seen.update(told);
    }
    let mut digest = String::new();
    for byte in seen.finalize() {
        write!(digest, "{byte:02x}").unwrap();
    }
    println!("{ended:?}");
    assert!(ended.len() > 1 && ended["Succeeded"] > 500, "{ended:?}");
    assert_eq!(digest, BEFORE_COMPARE);
}
