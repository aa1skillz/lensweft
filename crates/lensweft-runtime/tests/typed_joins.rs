//! Join version 2 against two simple nested loops, on random tables. Which
//! cells belong together is written by hand here, next to each cell.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_editor::Scalar;
use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::Value as Json;
use std::collections::HashMap;
use tables::*;
use typed::*;

struct Files(HashMap<&'static str, String>);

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
        Ok(self.0[read.path].clone().into_bytes())
    }
}

/// Read both files, then run these steps.
fn run(left: &str, right: &str, steps: Vec<Json>) -> RunReport {
    let table = |name, scope| (name, "DataTable", scope);
    let variables = [
        table("orders", "local"),
        table("customers", "local"),
        table("counted", "local"),
        table("out", "output"),
        table("rest", "output"),
        table("later", "output"),
    ];
    // Every output has a value, whatever the steps are.
    let mut body = vec![
        read("read1", "orders.csv", "orders"),
        read("read2", "customers.csv", "customers"),
        read("read3", "orders.csv", "later"),
    ];
    body.extend(steps);
    Run {
        wire: &wire(&variables, body),
        columns: &[],
        files: &Files(HashMap::from([
            ("orders.csv", left.to_owned()),
            ("customers.csv", right.to_owned()),
        ])),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

const TABLES: [&str; 2] = ["orders", "customers"];
const RESULTS: [&str; 2] = ["out", "rest"];

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }
}

/// Why a cell has no partner anywhere.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Class {
    /// Cells of one number belong together.
    Of(u8),
    Empty,
    Unfit,
}
use Class::{Empty, Of, Unfit};

type Cells = &'static [(&'static str, Class)];

/// One way to compare, with cells for each side.
struct Way {
    compare: [Json; 2],
    ignore_spaces: bool,
    cells: [Cells; 2],
}

fn ways() -> Vec<Way> {
    const EXACT: Cells = &[
        ("", Empty),
        (" ", Of(1)),
        ("Mai", Of(2)),
        ("mai", Of(3)),
        ("Mai ", Of(4)),
        ("7", Of(5)),
        ("7.0", Of(6)),
    ];
    const LOOSE: Cells = &[
        ("", Empty),
        (" \u{a0} ", Empty),
        ("Mai Anh", Of(1)),
        (" mai  ANH", Of(1)),
        ("MAI\u{a0}ANH ", Of(1)),
        ("MaiAnh", Of(2)),
        ("Straße", Of(3)),
        ("STRASSE", Of(3)),
        ("Đà Nẵng", Of(4)),
        ("ĐÀ  NẴNG", Of(4)),
        ("Da Nang", Of(5)),
    ];
    const SPACES: Cells = &[
        ("  ", Empty),
        ("Mai  Anh", Of(1)),
        ("Mai Anh", Of(1)),
        ("mai anh", Of(2)),
    ];
    const DOT: Cells = &[
        ("", Empty),
        ("n/a", Unfit),
        (" 7", Unfit),
        ("7", Of(1)),
        ("007.00", Of(1)),
        ("-0", Of(2)),
        ("0.0", Of(2)),
        ("1,234.5", Of(3)),
        ("1234.50", Of(3)),
        ("-7", Of(4)),
        ("9007199254740993", Of(5)),
        ("9007199254740992", Of(6)),
        ("1.234", Of(7)),
    ];
    const COMMA: Cells = &[
        ("", Empty),
        ("0.5", Unfit),
        ("7,0", Of(1)),
        ("0", Of(2)),
        ("1.234,5", Of(3)),
        ("-7", Of(4)),
        ("9.007.199.254.740.993", Of(5)),
        ("9007199254740992,0", Of(6)),
        ("1.234", Of(8)),
    ];
    const ISO: Cells = &[
        ("", Empty),
        ("31/01/2026", Unfit),
        ("2026-02-30", Unfit),
        ("2026-02-01", Of(1)),
        ("2026-01-02", Of(2)),
        ("2024-02-29", Of(3)),
    ];
    const DAY_FIRST: Cells = &[
        ("", Empty),
        ("2026-02-01", Unfit),
        ("01/02/2026", Of(1)),
        ("02/01/2026", Of(2)),
        ("29/02/2024", Of(3)),
    ];
    let way = |compare, ignore_spaces, cells| Way {
        compare,
        ignore_spaces,
        cells,
    };
    vec![
        way([text(false), text(false)], false, [EXACT, EXACT]),
        way([text(true), text(true)], true, [LOOSE, LOOSE]),
        way([text(false), text(false)], true, [SPACES, SPACES]),
        way([number(".", ","), number(",", ".")], false, [DOT, COMMA]),
        way(
            [date("yyyy-MM-dd"), date("dd/MM/yyyy")],
            false,
            [ISO, DAY_FIRST],
        ),
    ]
}

/// A row: its cells, and the class of each of its keys.
type Rows = Vec<(Vec<String>, Vec<Class>)>;

/// The keys, then the number of the row and one more column.
fn rows(random: &mut Random, count: usize, side: usize, ways: &[&Way]) -> Rows {
    (0..count)
        .map(|n| {
            let keys = ways.iter().map(|way| {
                let cells = way.cells[side];
                // Sometimes only a few cells, so that keys repeat.
                cells[random.below(cells.len())]
            });
            let (mut cells, classes): (Vec<_>, Vec<_>) =
                keys.map(|(cell, class)| (cell.to_owned(), class)).unzip();
            cells.push(n.to_string());
            cells.push(format!("{side}-{}", random.below(9)));
            (cells, classes)
        })
        .collect()
}

fn csv(names: &[&str], rows: &Rows) -> String {
    let mut text = names.join(",");
    for (cells, _) in rows {
        text += &format!("\n\"{}\"", cells.join("\",\""));
    }
    text
}

#[test]
fn join_agrees_with_two_nested_loops() {
    let ways = ways();
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let (mut refused, mut joined) = (0, 0);
    for round in 0..600 {
        let used: Vec<&Way> = (0..1 + random.below(2))
            .map(|_| &ways[random.below(ways.len())])
            .collect();
        let sizes = [0, 1, 4, 20, 60];
        let left = rows(&mut random, sizes[round % 5], 0, &used);
        let right_rows = sizes[random.below(5)];
        let right = rows(&mut random, right_rows, 1, &used);
        let left_names = &["K1", "K2", "Order", "Note"][2 - used.len()..];
        let right_names = &["J1", "J2", "Nr", "City"][2 - used.len()..];
        let pairs: Vec<Pair<'_>> = used
            .iter()
            .enumerate()
            .map(|(n, way)| {
                let names = [left_names[n], right_names[n]];
                (names, way.compare.clone(), way.ignore_spaces)
            })
            .collect();
        let alone = ["keep", "leave_out"][random.below(2)];
        let several = ["refuse", "first", "every"][random.below(3)];
        let last_key = right_names[used.len() - 1];
        let chosen: Option<Vec<&str>> = match random.below(4) {
            0 => Some(vec![]),
            // In an order of its own, and a key.
            1 => Some(vec!["City", last_key]),
            _ => None,
        };
        let step = typed_join(
            "join",
            TABLES,
            &pairs,
            [alone, several],
            chosen.as_deref(),
            RESULTS,
        );
        let report = run(
            &csv(left_names, &left),
            &csv(right_names, &right),
            vec![step],
        );
        let case = format!("{round} {alone} {several} {chosen:?}");

        // The simple rules.
        let agree = |a: &[Class], b: &[Class]| {
            let mut pairs = a.iter().zip(b);
            pairs.all(|(a, b)| matches!(a, Of(_)) && a == b)
        };
        let added: Vec<usize> = match &chosen {
            Some(names) => names
                .iter()
                .map(|name| right_names.iter().position(|other| other == name).unwrap())
                .collect(),
            None => vec![used.len(), used.len() + 1],
        };
        let line = |row: &[String], partner: Option<&[String]>| {
            let mut cells = row.to_vec();
            for &column in &added {
                cells.push(partner.map_or(String::new(), |partner| partner[column].clone()));
            }
            cells.join("|")
        };
        let header = |added: &[usize]| {
            let added = added.iter().map(|&column| right_names[column]);
            let names: Vec<_> = left_names.iter().copied().chain(added).collect();
            names.join("|")
        };
        let (mut table, mut rest) = (vec![header(&added)], vec![header(&[])]);
        let mut twice = false;
        for (cells, key) in &left {
            let mut partners: Vec<_> = right
                .iter()
                .filter(|(_, other)| agree(key, other))
                .collect();
            twice |= partners.len() > 1;
            if partners.is_empty() {
                rest.push(cells.join("|"));
                if alone == "keep" {
                    table.push(line(cells, None));
                }
            }
            if several == "first" {
                partners.truncate(1);
            }
            for (partner, _) in partners {
                table.push(line(cells, Some(partner)));
            }
        }
        if several == "refuse" && twice {
            assert_eq!(
                report.terminal,
                Terminal::Failed(Failure::DuplicateKey),
                "{case}"
            );
            assert!(report.outputs.is_empty(), "{case}");
            refused += 1;
            continue;
        }
        joined += 1;
        assert_eq!(report.terminal, Terminal::Succeeded, "{case}");
        assert_eq!(output(&report, "out"), table, "{case}");
        assert_eq!(output(&report, "rest"), rest, "{case}");
        let alone = right
            .iter()
            .filter(|(_, key)| !left.iter().any(|(_, other)| agree(other, key)));
        let alone = Some(alone.count());
        let tables = report
            .tables
            .iter()
            .filter(|table| table.node == id("join"));
        assert_eq!(tables.clone().count(), 2);
        for table in tables {
            assert_eq!(table.source_rows, [left.len(), right.len()], "{case}");
            assert_eq!(table.right_alone, alone, "{case}");
        }
        let step = report.cells.iter().find(|step| step.node == id("join"));
        let counts: Vec<_> = step
            .unwrap()
            .keys
            .iter()
            .map(|key| (key.empty, key.unfit))
            .collect();
        let count = |rows: &Rows, key: usize, class| {
            rows.iter().filter(|(_, keys)| keys[key] == class).count() as u64
        };
        let expected: Vec<_> = (0..used.len())
            .flat_map(|key| {
                [&left, &right].map(|rows| (count(rows, key, Empty), count(rows, key, Unfit)))
            })
            .collect();
        // A text of spaces is empty when spaces do not count.
        assert_eq!(counts, expected, "{case}");
    }
    assert!(refused > 40 && joined > 300, "{refused} {joined}");
}

fn exact(left: &'static str, right: &'static str) -> Pair<'static> {
    ([left, right], [text(false), text(false)], false)
}

const KEEP_FIRST: [&str; 2] = ["keep", "first"];

#[test]
fn a_name_that_is_there_twice_or_not_at_all_is_told() {
    let left = "Name,City\nMai,Hue\nAn,Vinh";
    let right = "Name,City,Size\nMai,Hanoi,7";
    let join = |pair, columns: Option<&[&str]>| {
        let step = typed_join("join", TABLES, &[pair], KEEP_FIRST, columns, RESULTS);
        run(left, right, vec![step])
    };
    // The key of the right table is left out by itself; City is not.
    let twice = Terminal::Failed(Failure::ColumnCollision);
    assert_eq!(join(exact("Name", "Name"), None).terminal, twice);
    for columns in [&["City"][..], &["Name"]] {
        assert_eq!(join(exact("Name", "Name"), Some(columns)).terminal, twice);
    }
    let report = join(exact("Name", "Name"), Some(&["Size"]));
    assert_eq!(
        output(&report, "out"),
        ["Name|City|Size", "Mai|Hue|7", "An|Vinh|"]
    );

    for (pair, columns, name) in [
        (exact("Who", "Name"), None, "Who"),
        (exact("Name", "Who"), None, "Who"),
        (exact("Name", "Name"), Some(&["Size", "Age"][..]), "Age"),
    ] {
        let report = join(pair, columns);
        assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
        assert_eq!(report.refused_column.as_deref(), Some(name));
    }
}

/// An empty cell is no whole number, so such a column is Text when rows without
/// a partner stay.
#[test]
fn a_column_of_whole_numbers_that_can_get_empty_cells_becomes_text() {
    let left = "Name\nMai\nAn";
    let right = "Who\nMai\nMai\nBa";
    for (alone, kind, lines) in [
        ("keep", Scalar::Text, &["Name|Orders", "Mai|2", "An|"][..]),
        ("leave_out", Scalar::Integer, &["Name|Orders", "Mai|2"]),
    ] {
        let number = [number(".", ""), number(".", "")];
        let steps = vec![
            group("group", "customers", &[&token("Who")], "Orders", "counted"),
            typed_join(
                "join",
                ["orders", "counted"],
                &[exact("Name", "Who")],
                [alone, "refuse"],
                None,
                RESULTS,
            ),
            // The count is also a number to join by.
            typed_join(
                "again",
                ["out", "counted"],
                &[(["Orders", "Orders"], number, false)],
                ["leave_out", "refuse"],
                Some(&["Who"]),
                ["later", "rest"],
            ),
        ];
        let report = run(left, right, steps);
        assert_eq!(output(&report, "out"), lines);
        assert_eq!(output(&report, "later"), ["Name|Orders|Who", "Mai|2|Mai"]);
        let table = report.outputs.iter().find(|(name, _)| *name == id("out"));
        let Some((_, Value::Table(table))) = table else {
            panic!("a table")
        };
        assert_eq!(table.columns().nth(1).unwrap().ty, kind);
    }
}

/// Every row with every row: refused by its size before a row is copied, and
/// without counting pair by pair.
#[test]
fn a_result_that_is_too_large_is_refused_at_once() {
    let rows = 20_000;
    let left = format!("Name,Nr{}", "\nMai,1".repeat(rows));
    let right = format!("Who,City{}", "\nMai,Hue".repeat(rows));
    let step = |several| {
        let pair = [exact("Name", "Who")];
        vec![typed_join(
            "join",
            TABLES,
            &pair,
            ["keep", several],
            None,
            RESULTS,
        )]
    };
    let started = std::time::Instant::now();
    let report = run(&left, &right, step("every"));
    assert!(
        matches!(report.terminal, Terminal::Failed(Failure::OverLimit(_))),
        "{:?}",
        report.terminal
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    let report = run(&left, &right, step("first"));
    assert_eq!(output(&report, "out").len(), rows + 1);

    // One very wide partner of many rows: its cells are looked at once.
    let names: Vec<_> = (0..16_000).map(|n| format!("c{n}")).collect();
    let right = format!("Who,{}\nMai{}", names.join(","), ",x".repeat(names.len()));
    let left = format!("Name{}", "\nMai".repeat(400_000));
    let started = std::time::Instant::now();
    let report = run(&left, &right, step("first"));
    assert!(matches!(
        report.terminal,
        Terminal::Failed(Failure::OverLimit(_))
    ));
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
