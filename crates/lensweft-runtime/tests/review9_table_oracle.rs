//! Review: the table steps against simple rules written a second time, on
//! random tables, with sizes at the borders of the sorted runs.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use std::collections::{HashMap, HashSet};
use tables::*;

type Rows = Vec<[String; 4]>;

struct Memory(Vec<(&'static str, String)>);

impl FileHost for Memory {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(
        &self,
        read: FileRead<'_>,
        _: usize,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        let file = self.0.iter().find(|(path, _)| *path == read.path);
        Ok(file.ok_or(ReadError::Denied)?.1.clone().into_bytes())
    }
}

/// A small fixed generator, so that a failure can be repeated.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }
}

const WORDS: [&str; 9] = ["", " ", "a", "A", "á", "a,b", "\"q\"", "10", "9"];

/// Few different values, so that most keys repeat; the last cell is unique.
fn random_rows(random: &mut Random, count: usize) -> Rows {
    (0..count)
        .map(|n| {
            let word = |random: &mut Random, most| WORDS[random.below(most)].to_owned();
            [
                word(random, 4),
                word(random, 9),
                word(random, 7),
                format!("row {n}"),
            ]
        })
        .collect()
}

fn csv(names: [&str; 4], rows: &Rows) -> String {
    let mut text = names.join(",");
    for row in rows {
        let cells = row
            .each_ref()
            .map(|c| format!("\"{}\"", c.replace('"', "\"\"")));
        text += "\n";
        text += &cells.join(",");
    }
    text
}

fn shown(names: &str, rows: impl IntoIterator<Item = String>) -> Vec<String> {
    std::iter::once(names.to_owned()).chain(rows).collect()
}

fn columns(
    tables: &[(&str, &[&str])],
) -> Vec<(
    lensweft_editor::workflow::column_identity::ColumnRef,
    String,
)> {
    tables
        .iter()
        .flat_map(|(table, names)| names.iter().map(|n| (column(table, n), (*n).to_owned())))
        .collect()
}

const SIZES: [usize; 11] = [0, 1, 2, 1023, 1024, 1025, 2047, 2048, 2049, 3073, 5000];

#[test]
fn filter_sort_group_and_deduplicate_agree_with_simple_rules() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for size in SIZES {
        let rows = random_rows(&mut random, size);
        let table = |name: &'static str| (name, "DataTable", "output");
        let dedupe = step(
            "dedupe",
            "data.deduplicate",
            serde_json::json!({"table":from("raw"),"keys":keys("raw", &["b", "c"]),
                "policy":literal("Text", serde_json::json!("keep_first"))}),
            serde_json::json!({"table":"once","duplicates":"again"}),
        );
        let wire = wire(
            &["raw", "kept", "sorted", "counted", "once", "again"].map(table),
            vec![
                read("read", "a.csv", "raw"),
                filter(
                    "filter",
                    "raw",
                    &[("a", "ne", "a"), ("b", "contains", "a")],
                    "kept",
                ),
                sort(
                    "sort",
                    "raw",
                    &[("a", "desc"), ("b", "asc"), ("c", "desc")],
                    "sorted",
                ),
                group("group", "raw", &["b", "a"], "n", "counted"),
                dedupe,
            ],
        );
        let report = Run {
            wire: &wire,
            columns: &columns(&[("raw", &["a", "b", "c"])]),
            files: &Memory(vec![("a.csv", csv(["a", "b", "c", "id"], &rows))]),
            stop: &StopSignal::default(),
            inputs: HashMap::new(),
        }
        .report();
        assert_eq!(report.terminal, Terminal::Succeeded, "{size}");
        let line = |row: &[String; 4]| row.join("|");
        let header = "a|b|c|id";

        let kept = rows.iter().filter(|r| r[0] != "a" && r[1].contains('a'));
        assert_eq!(
            output(&report, "kept"),
            shown(header, kept.map(line)),
            "{size}"
        );

        // Insert each row after all that are not larger: slow and stable.
        let mut sorted: Vec<&[String; 4]> = Vec::new();
        for row in &rows {
            let rank = |r: &[String; 4]| {
                let down = |s: &str| s.bytes().map(|b| 255 - b).chain([255]).collect::<Vec<_>>();
                (down(&r[0]), r[1].clone(), down(&r[2]))
            };
            let mine = rank(row);
            let at = sorted.partition_point(|other| rank(other) <= mine);
            sorted.insert(at, row);
        }
        assert_eq!(
            output(&report, "sorted"),
            shown(header, sorted.into_iter().map(line)),
            "{size}"
        );

        let mut counts: Vec<(String, usize)> = Vec::new();
        for row in &rows {
            let key = format!("{}|{}", row[1], row[0]);
            match counts.iter_mut().find(|(known, _)| *known == key) {
                Some((_, count)) => *count += 1,
                None => counts.push((key, 1)),
            }
        }
        let counts = counts.into_iter().map(|(key, n)| format!("{key}|{n}"));
        assert_eq!(output(&report, "counted"), shown("b|a|n", counts), "{size}");

        let mut seen = HashSet::new();
        let (once, again): (Vec<_>, Vec<_>) = rows
            .iter()
            .partition(|r| seen.insert((r[1].clone(), r[2].clone())));
        assert_eq!(
            output(&report, "once"),
            shown(header, once.into_iter().map(line)),
            "{size}"
        );
        assert_eq!(
            output(&report, "again"),
            shown(header, again.into_iter().map(line)),
            "{size}"
        );

        // The rows are shared, so every step must leave them as they were.
        assert_eq!(
            output(&report, "raw"),
            shown(header, rows.iter().map(line)),
            "{size}"
        );
    }
}

#[test]
fn join_agrees_with_a_simple_search() {
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    for size in [0, 1, 50, 1024, 2049] {
        // Unique keys on both sides, in random order, that overlap in part.
        let mut side = |offset: usize| {
            let mut rows: Rows = (0..size)
                .map(|n| {
                    let key = n + offset;
                    let word = WORDS[key % 9];
                    [
                        word.into(),
                        format!("k{}", key / 9),
                        "v".into(),
                        format!("{offset}/{n}"),
                    ]
                })
                .collect();
            for n in (1..rows.len()).rev() {
                rows.swap(n, random.below(n + 1));
            }
            rows
        };
        let (left, right) = (side(0), side(size / 3));
        let table = |name: &'static str| (name, "DataTable", "output");
        let wire = wire(
            &["l", "r", "both", "alone"].map(table),
            vec![
                read("left", "l.csv", "l"),
                read("right", "r.csv", "r"),
                step(
                    "join",
                    "data.join",
                    serde_json::json!({"left":from("l"),"right":from("r"),
                        "keys":pairs("l", "r", &[("a", "x"), ("b", "y")]),
                        "mode":literal("Text", serde_json::json!("inner")),
                        "cardinality":literal("Text", serde_json::json!("one_to_one"))}),
                    serde_json::json!({"table":"both","unmatched":"alone"}),
                ),
            ],
        );
        let report = Run {
            wire: &wire,
            columns: &columns(&[("l", &["a", "b"]), ("r", &["x", "y"])]),
            files: &Memory(vec![
                ("l.csv", csv(["a", "b", "c", "id"], &left)),
                ("r.csv", csv(["x", "y", "z", "other"], &right)),
            ]),
            stop: &StopSignal::default(),
            inputs: HashMap::new(),
        }
        .report();
        assert_eq!(report.terminal, Terminal::Succeeded, "{size}");
        let (mut both, mut alone) = (Vec::new(), Vec::new());
        for (n, l) in left.iter().enumerate() {
            match right.iter().find(|r| r[..2] == l[..2]) {
                Some(r) => both.push(format!("{}|{}|{}", l.join("|"), r[2], r[3])),
                None => alone.push(format!("left|{}|no_match", n + 1)),
            }
        }
        for (n, r) in right.iter().enumerate() {
            if !left.iter().any(|l| l[..2] == r[..2]) {
                alone.push(format!("right|{}|no_match", n + 1));
            }
        }
        assert_eq!(
            output(&report, "both"),
            shown("a|b|c|id|z|other", both),
            "{size}"
        );
        assert_eq!(
            output(&report, "alone"),
            shown("side|row_id|reason", alone),
            "{size}"
        );
    }
}
