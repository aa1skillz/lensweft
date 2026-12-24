//! Group version 2 against simple rules written a second time. What each cell
//! means is written by hand next to it, and the sums are whole numbers of
//! thousandths.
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

struct Memory(String);

impl FileHost for Memory {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok(self.0.clone().into_bytes())
    }
}

fn run(csv: &str, step: Json) -> RunReport {
    let variables = [
        ("raw", "DataTable", "local"),
        ("out", "DataTable", "output"),
    ];
    Run {
        wire: &wire(&variables, vec![read("read", "a.csv", "raw"), step]),
        columns: &[],
        files: &Memory(csv.to_owned()),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }
}

/// Cells of one number are one key when neither case nor spaces count. 0 is
/// empty.
const TOWNS: [(&str, u8); 9] = [
    ("", 0),
    ("  ", 0),
    ("Hà Nội", 1),
    ("HÀ  NỘI", 1),
    (" hà nội", 1),
    ("Huế", 2),
    ("Hue", 3),
    ("Straße", 4),
    ("STRASSE", 4),
];
/// Exact cells.
const KINDS: [(&str, u8); 5] = [("", 0), ("a", 1), ("A", 2), ("a ", 3), (" ", 4)];

/// The value in thousandths and the places after the decimal sign.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Amount {
    Is(i128, usize),
    Empty,
    Unfit,
}
use Amount::{Empty, Is, Unfit};

/// With "," as the decimal sign and "." between thousands.
const AMOUNTS: [(&str, Amount); 14] = [
    ("", Empty),
    ("n/a", Unfit),
    ("1,234.5", Unfit),
    ("5", Is(5_000, 0)),
    ("0", Is(0, 0)),
    ("-0,00", Is(0, 2)),
    ("1.234,5", Is(1_234_500, 1)),
    ("1234,50", Is(1_234_500, 2)),
    ("-7,125", Is(-7_125, 3)),
    ("0,005", Is(5, 3)),
    ("-0,005", Is(-5, 3)),
    ("999.999,99", Is(999_999_990, 2)),
    ("-1.234,5", Is(-1_234_500, 1)),
    ("00012", Is(12_000, 0)),
];
/// Sorted by day; the first two do not count.
const DAYS: [&str; 6] = [
    "",
    "31/02/2026",
    "29/02/2024",
    "31/12/2025",
    "02/01/2026",
    "01/02/2026",
];

/// A number of 1/10^`from` with `places` places, "," as the sign.
fn shown(value: i128, from: usize, places: usize) -> String {
    assert!(places >= from || value % 10_i128.pow((from - places) as u32) == 0);
    let value = if places >= from {
        value * 10_i128.pow((places - from) as u32)
    } else {
        value / 10_i128.pow((from - places) as u32)
    };
    let digits = format!("{:0>1$}", value.unsigned_abs(), places + 1);
    let (whole, part) = digits.split_at(digits.len() - places);
    let sign = if value < 0 { "-" } else { "" };
    let mark = if places > 0 { "," } else { "" };
    format!("{sign}{whole}{mark}{part}")
}

/// Round half away from zero: thousandths by `count`, with `places` places.
fn average(sum: i128, count: i128, places: usize) -> String {
    let top = sum * 10_i128.pow(places as u32);
    let bottom = 1000 * count;
    let size = (2 * top.abs() + bottom) / (2 * bottom);
    shown(if top < 0 { -size } else { size }, places, places)
}

#[test]
fn group_agrees_with_simple_rules() {
    const WORKS: [&str; 9] = [
        "count_rows",
        "count_filled",
        "total",
        "average 0",
        "average 2",
        "smallest",
        "largest",
        "smallest day",
        "largest day",
    ];
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let (comma, day) = (number(",", "."), date("dd/MM/yyyy"));
    let (mut refused, mut worked) = (0, 0);
    for round in 0..600 {
        // Few unfit cells in every second round.
        let first = if round % 2 == 0 { 0 } else { 3 };
        let rows: Vec<_> = (0..[0, 1, 5, 40, 90][random.below(5)])
            .map(|_| {
                let amount = first + random.below(AMOUNTS.len() - first);
                (
                    TOWNS[random.below(TOWNS.len())],
                    KINDS[random.below(KINDS.len())],
                    AMOUNTS[amount],
                    if first > 0 { 2 } else { 0 } + random.below(4),
                )
            })
            .collect();
        let mut csv = "Town,Kind,Amount,Day".to_owned();
        for (town, kind, amount, day) in &rows {
            csv += &format!(
                "\n\"{}\",\"{}\",\"{}\",{}",
                town.0, kind.0, amount.0, DAYS[*day]
            );
        }
        let by = [
            &[][..],
            &[("Town", true, true)],
            &[("Kind", false, false)],
            &[("Kind", false, false), ("Town", true, true)],
        ][random.below(4)];
        let empty = ["share", "leave_out"][random.below(2)];
        let unfit = ["refuse", "pass_over"][random.below(2)];
        let works: Vec<_> = (0..1 + random.below(5))
            .map(|_| WORKS[random.below(WORKS.len())])
            .collect();
        let calculations: Vec<_> = works
            .iter()
            .enumerate()
            .map(|(n, name)| {
                let title = format!("c{n}");
                let exact = text(false);
                let (name, of) = match *name {
                    "count_rows" => ("count_rows", None),
                    "count_filled" => ("count_filled", Some(("Amount", &exact))),
                    "smallest day" => ("smallest", Some(("Day", &day))),
                    "largest day" => ("largest", Some(("Day", &day))),
                    name => (name, Some(("Amount", &comma))),
                };
                work("raw", &title, name, of)
            })
            .collect();
        let report = run(
            &csv,
            typed_group("g", "raw", by, [empty, unfit], &calculations, "out"),
        );
        let case = format!("{round} {by:?} {empty} {unfit} {works:?}\n{csv}");

        // Whole columns are counted, also rows that are left out.
        let amounts = |found| rows.iter().filter(|row| row.2 .1 == found).count() as u64;
        let days = |at| rows.iter().filter(|row| row.3 == at).count() as u64;
        let mut counts: Vec<_> = by
            .iter()
            .map(|(name, ..)| {
                let none = rows.iter().filter(|row| match *name {
                    "Town" => row.0 .1 == 0,
                    _ => row.1 .1 == 0,
                });
                (none.count() as u64, 0)
            })
            .collect();
        for name in &works {
            match *name {
                "count_rows" => {}
                "count_filled" => counts.push((amounts(Empty), 0)),
                "smallest day" | "largest day" => counts.push((days(0), days(1))),
                _ => counts.push((amounts(Empty), amounts(Unfit))),
            }
        }
        let step = report.cells.iter().find(|step| step.node == id("g"));
        let keys = step.map(|step| &step.keys[..]).unwrap_or_default();
        let given: Vec<_> = keys.iter().map(|key| (key.empty, key.unfit)).collect();
        assert_eq!(given, counts, "{case}");
        if unfit == "refuse" && counts.iter().any(|(_, unfit)| *unfit > 0) {
            assert_eq!(
                report.terminal,
                Terminal::Failed(Failure::UnfitCell),
                "{case}"
            );
            assert!(report.outputs.is_empty(), "{case}");
            let at = counts.iter().position(|(_, unfit)| *unfit > 0).unwrap();
            assert_eq!(report.refused_column.as_ref(), Some(&keys[at].column));
            refused += 1;
            continue;
        }
        worked += 1;

        let key = |row: &((&str, u8), (&str, u8), _, _)| -> Vec<u8> {
            let class = |name: &str| if name == "Town" { row.0 .1 } else { row.1 .1 };
            by.iter().map(|(name, ..)| class(name)).collect()
        };
        let mut order: Vec<Vec<u8>> = Vec::new();
        let kept = |key: &[u8]| empty == "share" || !key.contains(&0);
        for row in &rows {
            let key = key(row);
            if kept(&key) && !order.contains(&key) {
                order.push(key);
            }
        }
        if by.is_empty() && rows.is_empty() {
            order.push(Vec::new());
        }
        // One number of places for the whole column.
        let places = rows
            .iter()
            .filter(|row| kept(&key(row)))
            .filter_map(|row| match row.2 .1 {
                Is(_, places) => Some(places),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let mut expected = vec![by
            .iter()
            .map(|(name, ..)| (*name).to_owned())
            .chain((0..works.len()).map(|n| format!("c{n}")))
            .collect::<Vec<_>>()
            .join("|")];
        for group in &order {
            let rows: Vec<_> = rows.iter().filter(|row| key(row) == *group).collect();
            let mut line: Vec<String> = by
                .iter()
                .map(|(name, ..)| {
                    let cell = if *name == "Town" {
                        rows[0].0
                    } else {
                        rows[0].1
                    };
                    cell.0.to_owned()
                })
                .collect();
            let numbers: Vec<_> = rows
                .iter()
                .filter_map(|row| match row.2 .1 {
                    Is(value, _) => Some((value, row.2 .0)),
                    _ => None,
                })
                .collect();
            let days: Vec<_> = rows
                .iter()
                .map(|row| row.3)
                .filter(|day| *day > 1)
                .collect();
            let sum: i128 = numbers.iter().map(|(value, _)| value).sum();
            line.extend(works.iter().map(|name| match *name {
                "count_rows" => rows.len().to_string(),
                "count_filled" => {
                    let filled = rows.iter().filter(|row| row.2 .1 != Empty);
                    filled.count().to_string()
                }
                "total" => shown(sum, 3, places),
                "smallest day" => days.iter().min().map_or("", |day| DAYS[*day]).to_owned(),
                "largest day" => days.iter().max().map_or("", |day| DAYS[*day]).to_owned(),
                "smallest" | "largest" => {
                    let better = |a: i128, b: i128| if *name == "smallest" { a < b } else { a > b };
                    let mut best: Option<(i128, &str)> = None;
                    for &(value, cell) in &numbers {
                        if best.is_none_or(|(known, _)| better(value, known)) {
                            best = Some((value, cell));
                        }
                    }
                    best.map_or("", |(_, cell)| cell).to_owned()
                }
                _ if numbers.is_empty() => String::new(),
                name => {
                    let places = name.strip_prefix("average ").unwrap().parse().unwrap();
                    average(sum, numbers.len() as i128, places)
                }
            }));
            expected.push(line.join("|"));
        }
        assert_eq!(output(&report, "out"), expected, "{case}");
    }
    assert!(refused > 60 && worked > 300, "{refused} {worked}");
}

const PASS: [&str; 2] = ["share", "pass_over"];

fn amounts(cells: &[&str], works: &[&str]) -> Vec<String> {
    let csv = format!(
        "Id,Amount\n{}",
        cells.iter().map(|c| format!("x,{c}\n")).collect::<String>()
    );
    let compare = number(".", "");
    let works: Vec<_> = works
        .iter()
        .map(|name| work("raw", name, name, Some(("Amount", &compare))))
        .collect();
    let report = run(&csv, typed_group("g", "raw", &[], PASS, &works, "out"));
    let lines = output(&report, "out");
    assert_eq!(lines.len(), 2);
    lines[1].split('|').map(str::to_owned).collect()
}

/// Never rounded, at any length. The results are worked out by hand.
#[test]
fn totals_are_exact_and_averages_round_half_away_from_zero() {
    let nines = "9".repeat(60);
    let total = format!("1{}", "0".repeat(60));
    assert_eq!(amounts(&[&nines, "1"], &["total"]), [total]);
    assert_eq!(amounts(&[&format!("-{nines}"), &nines], &["total"]), ["0"]);
    // Binary floating point gives 0.30000000000000004 and 0.0 here.
    assert_eq!(amounts(&["0.1", "0.2"], &["total"]), ["0.3"]);
    assert_eq!(
        amounts(
            &["100000000000000000000", "0.01", "-100000000000000000000"],
            &["total"]
        ),
        ["0.01"]
    );
    assert_eq!(amounts(&["1.50", "-1.5"], &["total"]), ["0.00"]);
    assert_eq!(amounts(&["0.004", "-0.01"], &["total"]), ["-0.006"]);
    for (cells, decimals, result) in [
        (&["1", "2"][..], "average 0", "2"),
        (&["-1", "-2"], "average 0", "-2"),
        (&["1", "2"], "average 1", "1.5"),
        (&["2", "2", "1"], "average 2", "1.67"),
        (&["-0.004"], "average 2", "0.00"),
        (&["-0.005"], "average 2", "-0.01"),
        (&["0.0049999999999999999"], "average 2", "0.00"),
        (&["99.995"], "average 2", "100.00"),
        (&["0"], "average 3", "0.000"),
        (&["1", "0", "0"], "average 10", "0.3333333333"),
        (&["n/a", ""], "average 2", ""),
    ] {
        assert_eq!(amounts(cells, &[decimals]), [result], "{cells:?}");
    }
    assert_eq!(amounts(&[], &["total", "largest"]), ["0", ""]);
    // Two calculations of one column.
    assert_eq!(
        amounts(&["1", "2.0"], &["average 1", "total"]),
        ["1.5", "3.0"]
    );
}

#[test]
fn a_result_has_types_and_no_name_twice() {
    let compare = number(".", "");
    let count = work("raw", "Orders", "count_rows", None);
    let total = work("raw", "Total", "total", Some(("Amount", &compare)));
    let csv = "Town,Amount\nHue,1\nHue,2";
    let step =
        |works: &[Json]| typed_group("g", "raw", &[("Town", false, false)], PASS, works, "out");
    let report = run(csv, step(&[count, total]));
    assert_eq!(output(&report, "out"), ["Town|Orders|Total", "Hue|2|3"]);
    let Some((_, Value::Table(table))) = report.outputs.first() else {
        panic!("a table")
    };
    let kinds: Vec<_> = table.columns().map(|column| column.ty).collect();
    assert_eq!(kinds, [Scalar::Text, Scalar::Integer, Scalar::Text]);

    let town = work("raw", "Town", "count_rows", None);
    let report = run(csv, step(&[town]));
    assert_eq!(report.terminal, Terminal::Failed(Failure::ColumnCollision));
    let other = work("raw", "Total", "total", Some(("Price", &compare)));
    let report = run(csv, step(&[other]));
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    assert_eq!(report.refused_column.as_deref(), Some("Price"));

    // Two columns with one name, which one table cannot have.
    let mut same = work("raw", "Same", "total", Some(("Amount", &compare)));
    same["column"]["column_id"] = "column_p_0000000000000001:Amount".into();
    let total = work("raw", "Total", "total", Some(("Amount", &number(",", "."))));
    let report = run(csv, step(&[same, total]));
    assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
}

/// One long number that every calculation shows ends the run as soon as the
/// table is too large.
#[test]
fn a_long_number_is_not_kept_for_every_calculation() {
    let compare = number(".", "");
    let works: Vec<_> = (0..32)
        .map(|n| work("raw", &format!("c{n}"), "total", Some(("Amount", &compare))))
        .collect();
    let csv = format!("Amount\n{}", "7".repeat(8_000_000));
    let report = run(&csv, typed_group("g", "raw", &[], PASS, &works, "out"));
    assert!(matches!(
        report.terminal,
        Terminal::Failed(Failure::OverLimit(_))
    ));
}

/// Refused before the memory for all groups is taken.
#[test]
fn too_many_groups_are_refused_early() {
    let rows = 300_000;
    let mut csv = "Id,Amount".to_owned();
    for n in 0..rows {
        csv += &format!("\n{n},1");
    }
    let compare = number(".", "");
    let works: Vec<_> = (0..32)
        .map(|n| work("raw", &format!("c{n}"), "total", Some(("Amount", &compare))))
        .collect();
    let started = std::time::Instant::now();
    let key = [("Id", false, false)];
    let report = run(&csv, typed_group("g", "raw", &key, PASS, &works, "out"));
    assert!(matches!(
        report.terminal,
        Terminal::Failed(Failure::OverLimit(_))
    ));
    assert!(started.elapsed() < std::time::Duration::from_secs(15));
    // One long number with many places in a table of many groups.
    let long = format!("0.{}", "0".repeat(200_000) + "1");
    let mut csv = format!("Id,Amount\nx,{long}");
    for n in 0..1_000 {
        csv += &format!("\n{n},1");
    }
    let report = run(
        &csv,
        typed_group("g", "raw", &key, PASS, &works[..1], "out"),
    );
    assert!(matches!(
        report.terminal,
        Terminal::Failed(Failure::OverLimit(_))
    ));
}
