//! Sort and Filter version 2 against simple rules written a second time, on
//! random tables with mixed, empty, padded, huge, negative and wrong cells.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_editor::Date;
use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use regex::Regex;
use serde_json::{json, Value as Json};
use std::{cell::RefCell, cmp::Ordering, collections::HashMap};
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

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }

    fn pick<'a, T: ?Sized>(&mut self, all: &[&'a T]) -> &'a T {
        all[self.below(all.len())]
    }
}

/// The groups of a match; each pattern is compiled once.
fn matched(pattern: &str, cell: &str) -> Option<Vec<String>> {
    thread_local!(static KNOWN: RefCell<HashMap<String, Regex>> = RefCell::default());
    KNOWN.with_borrow_mut(|known| {
        let regex = known
            .entry(pattern.to_owned())
            .or_insert_with(|| Regex::new(pattern).unwrap());
        let groups = regex.captures(cell)?;
        let text = |group: Option<regex::Match<'_>>| group.map_or("", |m| m.as_str()).to_owned();
        Some(groups.iter().map(text).collect())
    })
}

/// The reference for numbers: a pattern, then texts of equal length. It gives
/// the sign and 100 digits, 50 on each side.
fn number_seen(decimal: &str, group: &str, cell: &str) -> Option<(bool, String)> {
    let grouped = match group {
        "" => String::new(),
        sign => format!("|[1-9][0-9]{{0,2}}(?:[{sign}][0-9]{{3}})+"),
    };
    let pattern = format!("^(-?)([0-9]+{grouped})(?:[{decimal}]([0-9]+))?$");
    let parts = matched(&pattern, cell)?;
    let whole = parts[2].replace([',', '.'], "");
    assert!(whole.len() <= 50 && parts[3].len() <= 50);
    let digits = format!("{whole:0>50}{:0<50}", parts[3]);
    let negative = &parts[1] == "-" && digits.contains(|c| c != '0');
    Some((negative, digits))
}

/// A cell as the reference sees it: None when it does not fit.
#[derive(Debug, PartialEq)]
enum Seen {
    Text(String),
    Number(bool, String),
    Date(String),
}

impl Seen {
    fn order(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) | (Self::Date(a), Self::Date(b)) => {
                a.chars().cmp(b.chars())
            }
            (Self::Number(false, a), Self::Number(false, b)) => a.cmp(b),
            (Self::Number(true, a), Self::Number(true, b)) => b.cmp(a),
            (Self::Number(a, _), Self::Number(b, _)) => b.cmp(a),
            _ => panic!("two kinds in one column"),
        }
    }
}

fn day(year: &str, month: &str, day: &str) -> Option<Seen> {
    let numbers = [year, month, day].map(|part| part.parse::<u16>().unwrap());
    let long = [1, 3, 5, 7, 8, 10, 12].contains(&numbers[1]);
    let leap = numbers[0] % 4 == 0 && (numbers[0] % 100 != 0 || numbers[0] % 400 == 0);
    let last = match numbers[1] {
        2 => 28 + u16::from(leap),
        _ => 30 + u16::from(long),
    };
    let exists =
        numbers[0] > 0 && (1..=12).contains(&numbers[1]) && (1..=last).contains(&numbers[2]);
    exists.then(|| Seen::Date(format!("{year}{month}{day}")))
}

fn seen(compare: &Json, cell: &str) -> Option<Seen> {
    let setting = |key: &str| compare[key].as_str().unwrap();
    match setting("kind") {
        "text" if compare["ignore_case"] == true => Some(Seen::Text(
            // Full folding of the letters that the test cells use.
            cell.replace(['ß', 'ẞ'], "ss")
                .to_lowercase()
                .replace('ς', "σ"),
        )),
        "text" => Some(Seen::Text(cell.into())),
        "number" => {
            let (negative, digits) = number_seen(setting("decimal"), setting("group"), cell)?;
            Some(Seen::Number(negative, digits))
        }
        _ => {
            let (pattern, order) = match setting("pattern") {
                "yyyy-MM-dd" => ("^([0-9]{4})-([0-9]{2})-([0-9]{2})$", [1, 2, 3]),
                "dd/MM/yyyy" => ("^([0-9]{2})/([0-9]{2})/([0-9]{4})$", [3, 2, 1]),
                _ => ("^([0-9]{2})/([0-9]{2})/([0-9]{4})$", [3, 1, 2]),
            };
            let parts = matched(pattern, cell)?;
            let [y, m, d] = order.map(|at| parts[at].as_str());
            day(y, m, d)
        }
    }
}

const TEXTS: [&str; 16] = [
    "",
    " ",
    "a",
    "A",
    "Straße",
    "STRASSE",
    "ẞ",
    "Đà Nẵng",
    "ĐÀ NẴNG",
    "ΟΔΟΣ",
    "οδος",
    "100",
    "9",
    "n/a",
    "a b",
    "é",
];
/// The folded test cells as a Vietnamese dictionary has them.
const DICTIONARY: [&str; 12] = [
    "",
    " ",
    "100",
    "9",
    "a",
    "a b",
    "đà nẵng",
    "é",
    "n/a",
    "ss",
    "strasse",
    "οδοσ",
];
const NUMBERS: [&str; 44] = [
    "",
    " ",
    "0",
    "-0",
    "0.0",
    "-0,00",
    "9",
    "100",
    "25",
    "007",
    "7",
    "7.0",
    "7.10",
    "7,1",
    "7,10",
    "-7",
    "-7.5",
    "-7,5",
    "1,234",
    "1.234",
    "1234",
    "1,234.5",
    "1.234,5",
    "12,34",
    "1,2345",
    "0,123",
    "123456789012345678901234567890",
    "123456789012345678901234567890.5",
    "123,456,789,012,345",
    "-123456789012345678901234567891",
    "9007199254740993",
    "9007199254740992",
    "0.1",
    "0.10000000000000000001",
    "n/a",
    " 5",
    "5 ",
    "+5",
    "1e3",
    ".5",
    "5.",
    "1\u{a0}234",
    "5 đ",
    "٥",
];
const DATES: [&str; 18] = [
    "",
    "2026-01-31",
    "31/01/2026",
    "01/02/2026",
    "02/01/2026",
    "2026-02-01",
    "12/31/2025",
    "2025-12-31",
    "29/02/2024",
    "29/02/2026",
    "2024-02-29",
    "1/2/2026",
    " 01/02/2026",
    "n/a",
    "0001-01-01",
    "9999-12-31",
    "00/01/2026",
    "2026/01/31",
];
const NAMES: [&str; 3] = ["word", "amount", "day"];

type Rows = Vec<[&'static str; 3]>;

fn rows(random: &mut Random, count: usize) -> Rows {
    (0..count)
        .map(|_| {
            [
                random.pick(&TEXTS),
                random.pick(&NUMBERS),
                random.pick(&DATES),
            ]
        })
        .collect()
}

/// The table with a last column that names each row.
fn csv(rows: &Rows) -> String {
    let mut text = format!("{},id", NAMES.join(","));
    for (n, row) in rows.iter().enumerate() {
        text += &format!("\n\"{}\",{n}", row.join("\",\""));
    }
    text
}

fn some_compare(random: &mut Random, column: usize) -> Json {
    match column {
        0 => text(random.below(2) == 0),
        1 => [
            number(".", ""),
            number(",", ""),
            number(".", ","),
            number(",", "."),
        ][random.below(4)]
        .clone(),
        _ => date(random.pick(&["yyyy-MM-dd", "dd/MM/yyyy", "MM/dd/yyyy"])),
    }
}

/// How many cells are empty, and how many others do not fit.
fn unlike(rows: &Rows, column: usize, compare: &Json) -> (u64, u64) {
    let cells = || rows.iter().map(|row| row[column]);
    let empty = cells().filter(|cell| cell.is_empty()).count();
    let unfit = cells().filter(|cell| !cell.is_empty() && seen(compare, cell).is_none());
    (empty as u64, unfit.count() as u64)
}

fn counted(report: &RunReport, node: &str) -> Vec<(u64, u64)> {
    let step = report.cells.iter().find(|step| step.node.as_str() == node);
    let keys = step.expect("the step has counts").keys.iter();
    keys.map(|key| (key.empty, key.unfit)).collect()
}

fn run(
    variables: &[(&str, &str, &str)],
    inputs: HashMap<lensweft_editor::Id, Value>,
    csv: &str,
    steps: Vec<Json>,
) -> RunReport {
    let mut declared = vec![
        ("raw", "DataTable", "local"),
        ("out", "DataTable", "output"),
    ];
    declared.extend(variables);
    let mut body = vec![read("read", "a.csv", "raw")];
    body.extend(steps);
    Run {
        wire: &wire(&declared, body),
        columns: &[],
        files: &Memory(csv.to_owned()),
        stop: &StopSignal::default(),
        inputs,
    }
    .report()
}

fn ids(report: &RunReport) -> Vec<usize> {
    assert_eq!(report.terminal, Terminal::Succeeded);
    let lines = output(report, "out");
    let id = |line: &String| line.rsplit('|').next().unwrap().parse().unwrap();
    lines[1..].iter().map(id).collect()
}

#[test]
fn sort_agrees_with_simple_rules() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for round in 0..160 {
        let size = [0, 1, 2, 30, 200, 1023, 1025, 2049][round % 8];
        let rows = rows(&mut random, size);
        // One to three keys on different columns, in any order.
        let first = random.below(3);
        let keys: Vec<_> = (0..1 + random.below(3))
            .map(|n| {
                let column = (first + n) % 3;
                let direction = random.pick(&["asc", "desc"]);
                (column, direction, some_compare(&mut random, column))
            })
            .collect();
        let saved: Vec<_> = keys
            .iter()
            .map(|(column, direction, compare)| (NAMES[*column], *direction, compare.clone()))
            .collect();
        let report = run(
            &[],
            HashMap::new(),
            &csv(&rows),
            vec![typed_sort("s", "raw", &saved, "out")],
        );

        let mut expected: Vec<_> = (0..rows.len()).collect();
        let cells: Vec<Vec<_>> = keys
            .iter()
            .map(|(column, _, compare)| {
                let cells = rows.iter().map(|row| seen(compare, row[*column]));
                let folds = compare["ignore_case"] == true;
                cells
                    .map(|cell| match cell {
                        Some(Seen::Text(text)) if folds => {
                            let at = DICTIONARY.iter().position(|one| *one == text);
                            Some(Seen::Text(format!("{:02}", at.expect(&text))))
                        }
                        cell => cell,
                    })
                    .collect()
            })
            .collect();
        expected.sort_by(|&a, &b| {
            for ((_, direction, _), cells) in keys.iter().zip(&cells) {
                let order = match (&cells[a], &cells[b]) {
                    (None, None) => Ordering::Equal,
                    (None, _) => Ordering::Greater,
                    (_, None) => Ordering::Less,
                    (Some(a), Some(b)) if *direction == "asc" => a.order(b),
                    (Some(a), Some(b)) => b.order(a),
                };
                if order.is_ne() {
                    return order;
                }
            }
            Ordering::Equal
        });
        assert_eq!(ids(&report), expected, "{round} {keys:?}");
        let counts: Vec<_> = keys
            .iter()
            .map(|(column, _, compare)| unlike(&rows, *column, compare))
            .collect();
        assert_eq!(counted(&report, "s"), counts, "{round} {keys:?}");
    }
}

fn holds(op: &str, cell: &Seen, values: &[Seen]) -> bool {
    let order = |n: usize| cell.order(&values[n]);
    let texts = || match (cell, &values[0]) {
        (Seen::Text(cell), Seen::Text(part)) => (cell.as_str(), part.as_str()),
        _ => panic!("a part of a text"),
    };
    match op {
        "eq" => order(0).is_eq(),
        "ne" => order(0).is_ne(),
        "lt" => order(0).is_lt(),
        "le" => order(0).is_le(),
        "gt" => order(0).is_gt(),
        "ge" => order(0).is_ge(),
        "between" => order(0).is_ge() && order(1).is_le(),
        "one_of" => (0..values.len()).any(|n| order(n).is_eq()),
        "contains" => texts().0.contains(texts().1),
        "starts_with" => texts().0.starts_with(texts().1),
        "ends_with" => texts().0.ends_with(texts().1),
        _ => panic!("{op}"),
    }
}

#[test]
fn filter_agrees_with_simple_rules() {
    const OPS: [&str; 13] = [
        "eq",
        "ne",
        "lt",
        "le",
        "gt",
        "ge",
        "between",
        "one_of",
        "is_empty",
        "is_not_empty",
        "contains",
        "starts_with",
        "ends_with",
    ];
    // Values in the plain form of a step, in order.
    const PLAIN_NUMBERS: [&str; 8] = [
        "-123456789012345678901234567891",
        "-7.5",
        "0",
        "7",
        "7.1",
        "1234.50",
        "9007199254740993",
        "123456789012345678901234567890.5",
    ];
    const PLAIN_DATES: [&str; 5] = [
        "0001-01-01",
        "2024-02-29",
        "2026-01-02",
        "2026-02-01",
        "9999-12-31",
    ];
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let mut used = std::collections::HashSet::new();
    for round in 0..400 {
        let rows = rows(&mut random, [0, 1, 60, 300][round % 4]);
        let ways = [
            random.pick(&["all", "any"]),
            random.pick(&["keep", "remove"]),
        ];
        let rules: Vec<_> = (0..1 + random.below(3))
            .map(|_| {
                let column = random.below(3);
                let compare = some_compare(&mut random, column);
                let op = OPS[random.below(if column == 0 { 13 } else { 10 })];
                let (list, plain): (&[&str], Json) = match column {
                    0 => (&TEXTS[1..], compare.clone()),
                    1 => (&PLAIN_NUMBERS, number(".", "")),
                    _ => (&PLAIN_DATES, date("yyyy-MM-dd")),
                };
                let count = match op {
                    "is_empty" | "is_not_empty" => 0,
                    "between" => 2,
                    "one_of" => 1 + random.below(4),
                    _ => 1,
                };
                let mut at: Vec<_> = (0..count).map(|_| random.below(list.len())).collect();
                if op == "between" {
                    at.sort_unstable();
                }
                used.insert((column, op));
                (
                    column,
                    compare,
                    plain,
                    op,
                    at.iter().map(|&n| list[n]).collect::<Vec<_>>(),
                )
            })
            .collect();
        let saved: Vec<_> = rules
            .iter()
            .map(|(column, compare, _, op, values)| {
                let values: Vec<_> = values.iter().map(|v| typed(v)).collect();
                rule("raw", NAMES[*column], compare, op, &values)
            })
            .collect();
        let step = typed_filter("f", "raw", ways, &saved, "out");
        let report = run(&[], HashMap::new(), &csv(&rows), vec![step]);

        let mut expected = Vec::new();
        for (n, row) in rows.iter().enumerate() {
            let results: Vec<_> = rules
                .iter()
                .map(|(column, compare, plain, op, values)| {
                    let cell = row[*column];
                    match *op {
                        "is_empty" => cell.is_empty(),
                        "is_not_empty" => !cell.is_empty(),
                        _ => {
                            let values: Vec<_> =
                                values.iter().map(|v| seen(plain, v).unwrap()).collect();
                            seen(compare, cell).is_some_and(|cell| holds(op, &cell, &values))
                        }
                    }
                })
                .collect();
            let matches = match ways[0] {
                "all" => !results.contains(&false),
                _ => results.contains(&true),
            };
            if matches == (ways[1] == "keep") {
                expected.push(n);
            }
        }
        assert_eq!(ids(&report), expected, "{round} {ways:?} {rules:?}");
        let counts: Vec<_> = rules
            .iter()
            .map(|(column, compare, _, op, _)| {
                let (empty, unfit) = unlike(&rows, *column, compare);
                (empty, if op.contains("empty") { 0 } else { unfit })
            })
            .collect();
        assert_eq!(counted(&report, "f"), counts, "{round} {rules:?}");
    }
    assert_eq!(used.len(), 13 + 10 + 10, "every operator on every kind");
}

#[test]
fn nine_stands_before_a_hundred_and_wrong_cells_stand_last() {
    let table = "word,amount,id\nx,100,0\nx,n/a,1\nx,9,2\nx,,3\nx,25,4\nx,oops,5\n";
    for (direction, expected) in [("asc", [2, 4, 0, 1, 3, 5]), ("desc", [0, 4, 2, 1, 3, 5])] {
        let keys = [("amount", direction, number(".", ","))];
        let report = run(
            &[],
            HashMap::new(),
            table,
            vec![typed_sort("s", "raw", &keys, "out")],
        );
        assert_eq!(ids(&report), expected);
        assert_eq!(report.cells[0].keys[0].column, "amount");
        assert_eq!(counted(&report, "s"), [(1, 2)]);
    }
    // "Is not 9" is not true for a cell that is no number.
    let rules = [rule(
        "raw",
        "amount",
        &number(".", ","),
        "ne",
        &[typed("9")],
    )];
    let kept = run(
        &[],
        HashMap::new(),
        table,
        vec![typed_filter("f", "raw", ["all", "keep"], &rules, "out")],
    );
    assert_eq!(ids(&kept), [0, 4]);
}

#[test]
fn values_come_from_variables_of_a_fitting_type() {
    let table = "word,amount,day,id\nab,5,01/02/2026,0\nAB,50,31/01/2026,1\ncd,500,n/a,2\n";
    let variable = |id: &str| json!({"kind":"variable","id":id});
    let rules = [
        rule("raw", "word", &text(true), "eq", &[variable("name")]),
        rule(
            "raw",
            "amount",
            &number(".", ""),
            "between",
            &[typed("2.5"), variable("most")],
        ),
        rule(
            "raw",
            "day",
            &date("dd/MM/yyyy"),
            "ge",
            &[variable("since")],
        ),
    ];
    let declared = [
        ("name", "Text", "input"),
        ("most", "Integer", "input"),
        ("since", "Date", "input"),
    ];
    let given = |name: &str, most, day| {
        HashMap::from([
            (id("name"), Value::Text(name.into())),
            (id("most"), Value::Integer(most)),
            (id("since"), Value::Date(Date::new(2026, 1, day).unwrap())),
        ])
    };
    let step = |ways| typed_filter("f", "raw", ways, &rules, "out");
    let all = |inputs| ids(&run(&declared, inputs, table, vec![step(["all", "keep"])]));
    assert_eq!(all(given("aB", 50, 31)), [0, 1]);
    assert_eq!(all(given("aB", 49, 31)), [0]);
    // A range from a variable can be empty; then nothing is in it.
    assert_eq!(all(given("aB", 1, 1)), [0_usize; 0]);
    assert_eq!(
        ids(&run(
            &declared,
            given("x", 500, 31),
            table,
            vec![step(["any", "remove"])]
        )),
        [0_usize; 0]
    );

    // A missing or wrong value stops the run before any step.
    let mut missing = given("ab", 5, 1);
    missing.remove(&id("most"));
    let report = run(&declared, missing, table, vec![step(["all", "keep"])]);
    assert!(matches!(
        report.terminal,
        Terminal::Rejected(Failure::MissingValue)
    ));
    assert!(report.events.is_empty() && report.cells.is_empty());

    // An empty text would be part of every cell.
    let part = [rule(
        "raw",
        "word",
        &text(false),
        "contains",
        &[variable("name")],
    )];
    let report = run(
        &declared[..1],
        HashMap::from([(id("name"), Value::Text(String::new()))]),
        table,
        vec![typed_filter("f", "raw", ["all", "keep"], &part, "out")],
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::EmptyPattern));
    assert_eq!(report.rejected_node, Some(id("f")));
}

/// A rule can use the item of a loop, and the counts of all rounds are added.
#[test]
fn a_loop_item_is_a_value_and_the_rounds_are_counted_together() {
    let parts = step(
        "split",
        "text.split",
        json!({"text":literal("Text", json!("a,b,a")),"delimiter":literal("Text", json!(","))}),
        json!({"parts":"parts"}),
    );
    let rules = [
        rule(
            "raw",
            "word",
            &text(false),
            "eq",
            &[json!({"kind":"variable","id":"item"})],
        ),
        rule("raw", "amount", &number(".", ""), "gt", &[typed("0")]),
    ];
    let body = vec![typed_filter("f", "raw", ["all", "keep"], &rules, "out")];
    let report = run(
        &[("parts", "List", "local"), ("item", "Text", "local")],
        HashMap::new(),
        "word,amount,id\na,1,0\nb,2,1\na,x,2\n,,3\n",
        vec![parts, each("each", "parts", "item", body)],
    );
    // A loop proves nothing after it, but an Output keeps its last value.
    assert_eq!(ids(&report), [0]);
    assert_eq!(report.cells.len(), 1);
    assert_eq!(report.cells[0].runs, 3);
    assert_eq!(counted(&report, "f"), [(3, 0), (3, 3)]);
    // The size is that of the last round.
    assert_eq!(sizes(&report)[1..], [("f", "out", 1, 3, vec![4])]);
}

type Size<'r> = (&'r str, &'r str, usize, usize, Vec<usize>);

fn sizes(report: &RunReport) -> Vec<Size<'_>> {
    let tables = report.tables.iter();
    tables
        .map(|table| {
            (
                table.node.as_str(),
                table.output.as_str(),
                table.rows,
                table.columns,
                table.source_rows.clone(),
            )
        })
        .collect()
}

/// A table can be replaced after it was read, and a later step can fail.
#[test]
fn the_sizes_of_the_tables_stay_when_the_run_fails() {
    let csv = "word,amount,id\na,1,0\na,2,1\nb,3,2\n";
    let rules = |table| [rule(table, "word", &text(false), "eq", &[typed("a")])];
    let steps = |last: &str| {
        vec![
            typed_filter("f", "raw", ["all", "keep"], &rules("raw"), "kept"),
            typed_filter("none", "kept", ["all", "remove"], &rules("kept"), "raw"),
            group("g", "kept", &[&token(last)], "n", "out"),
        ]
    };
    let kept = [("kept", "DataTable", "local")];
    let report = run(&kept, HashMap::new(), csv, steps("word"));
    assert_eq!(report.terminal, Terminal::Succeeded);
    let all = [
        ("read", "raw", 3, 3, vec![]),
        ("f", "kept", 2, 3, vec![3]),
        ("none", "raw", 0, 3, vec![2]),
        ("g", "out", 1, 2, vec![2]),
    ];
    assert_eq!(sizes(&report), all);

    let report = run(&kept, HashMap::new(), csv, steps("nothing"));
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    assert!(report.outputs.is_empty());
    assert_eq!(sizes(&report), all[..3]);
    assert_eq!(
        first(&report, "f", "kept"),
        ["word|amount|id", "a|1|0", "a|2|1"]
    );
    assert_eq!(first(&report, "none", "raw"), ["word|amount|id"]);
    assert!(report.first_rows.get(&id("g"), &id("out")).is_none());
}

fn first(report: &RunReport, node: &str, output: &str) -> Vec<String> {
    let step = report.first_rows.get(&id(node), &id(output)).unwrap();
    let line = |cells: &Vec<ShortText>| {
        let cells: Vec<_> = cells.iter().map(|cell| cell.text.as_str()).collect();
        cells.join("|")
    };
    let rows = step.rows.iter().map(line);
    std::iter::once(line(&step.columns)).chain(rows).collect()
}

/// The second round fails in the middle: what the first round gave to that
/// step and to the later one must not stand beside it.
#[test]
fn a_failed_round_shows_nothing_of_the_round_before() {
    let split = step(
        "split",
        "text.split",
        json!({"text":literal("Text", json!("a|")),"delimiter":literal("Text", json!("|"))}),
        json!({"parts":"parts"}),
    );
    let same = |table| [rule(table, "id", &text(false), "ne", &[typed("9")])];
    // An empty item is refused as the part to look for.
    let part = [rule(
        "one",
        "word",
        &text(false),
        "contains",
        &[json!({"kind":"variable","id":"item"})],
    )];
    let ways = ["all", "keep"];
    let body = vec![
        typed_filter("first", "raw", ways, &same("raw"), "one"),
        typed_filter("fails", "one", ways, &part, "two"),
        typed_filter("later", "two", ways, &same("two"), "out"),
    ];
    let report = run(
        &[
            ("parts", "List", "local"),
            ("item", "Text", "local"),
            ("one", "DataTable", "local"),
            ("two", "DataTable", "local"),
        ],
        HashMap::new(),
        "word,amount,id\na,1,0\nb,2,1\n",
        vec![split, each("each", "parts", "item", body)],
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::EmptyPattern));
    let completed = |node: &str| {
        let done = |e: &&Event| e.node.as_str() == node && e.phase == Phase::Completed;
        report.events.iter().filter(done).count()
    };
    assert_eq!(["first", "fails", "later"].map(completed), [2, 1, 1]);
    let left = [
        ("read", "raw", 2, 3, vec![]),
        ("first", "one", 2, 3, vec![2]),
    ];
    assert_eq!(sizes(&report), left);
    assert_eq!(first(&report, "first", "one").len(), 3);
    for (node, output) in [("fails", "two"), ("later", "out")] {
        assert!(report.first_rows.get(&id(node), &id(output)).is_none());
    }
}

/// A stop between two rounds, of the outer and of the inner loop: the round that
/// was completed stays, once, and so does the table from before the loops.
#[test]
fn a_run_stopped_between_two_rounds_keeps_the_last_one() {
    let split = step(
        "split",
        "text.split",
        json!({"text":literal("Text", json!("a|b")),"delimiter":literal("Text", json!("|"))}),
        json!({"parts":"parts"}),
    );
    let ways = ["all", "keep"];
    let same = |table| [rule(table, "id", &text(false), "ne", &[typed("9")])];
    let inner = vec![typed_filter("inner", "one", ways, &same("one"), "two")];
    let body = vec![
        typed_filter("first", "raw", ways, &same("raw"), "one"),
        each("again", "parts", "small", inner),
        typed_filter("later", "one", ways, &same("one"), "out"),
    ];
    let wire = wire(
        &[
            ("raw", "DataTable", "local"),
            ("out", "DataTable", "output"),
            ("parts", "List", "local"),
            ("item", "Text", "local"),
            ("small", "Text", "local"),
            ("one", "DataTable", "local"),
            ("two", "DataTable", "local"),
        ],
        vec![
            read("read", "a.csv", "raw"),
            split,
            each("each", "parts", "item", body),
        ],
    );
    let all = [
        ("read", "raw"),
        ("first", "one"),
        ("inner", "two"),
        ("later", "out"),
    ];
    for (node, times, left) in [("later", 1, 4), ("inner", 1, 3), ("inner", 3, 3)] {
        let stop = StopSignal::default();
        let seen = RefCell::new(0);
        let report = Run {
            wire: &wire,
            columns: &[],
            files: &Memory("word,amount,id\na,1,0\n".to_owned()),
            stop: &stop,
            inputs: HashMap::new(),
        }
        .watched(&|update| {
            if update.event.node.as_str() == node && update.event.phase == Phase::Completed {
                *seen.borrow_mut() += 1;
                if *seen.borrow() == times {
                    stop.stop();
                }
            }
        });
        assert_eq!(report.terminal, Terminal::Stopped);
        assert_eq!(*seen.borrow(), times);
        let sizes = sizes(&report);
        let steps: Vec<_> = sizes.iter().map(|size| (size.0, size.1)).collect();
        assert_eq!(steps, all[..left], "{node} {times}");
        for (index, (node, output)) in all.into_iter().enumerate() {
            let rows = report.first_rows.get(&id(node), &id(output));
            assert_eq!(rows.is_some(), index < left, "{node}");
        }
    }
}

/// Group writes whole numbers; only a number comparison reads that column.
#[test]
fn the_count_of_a_group_sorts_as_a_number() {
    let mut table = "word,id\n".to_owned();
    for (word, times) in [("few", 2), ("many", 11), ("some", 9)] {
        for _ in 0..times {
            table += &format!("{word},0\n");
        }
    }
    let count = |compare| {
        run(
            &[("counted", "DataTable", "local")],
            HashMap::new(),
            &table,
            vec![
                group("g", "raw", &[&token("word")], "n", "counted"),
                typed_sort("s", "counted", &[("n", "desc", compare)], "out"),
            ],
        )
    };
    assert_eq!(
        output(&count(number(".", "")), "out"),
        ["word|n", "many|11", "some|9", "few|2"]
    );
    for compare in [text(false), date("yyyy-MM-dd")] {
        let report = count(compare);
        assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
        assert_eq!(report.refused_column.as_deref(), Some("n"));
        assert_eq!(report.rejected_node, Some(id("s")));
    }
}

#[test]
fn a_damaged_configuration_never_runs() {
    let good = || {
        rule(
            "raw",
            "amount",
            &number(".", ","),
            "between",
            &[typed("1"), typed("2")],
        )
    };
    let change = |path: &str, value: Json| {
        let mut rule = good();
        *rule.pointer_mut(path).unwrap() = value;
        rule
    };
    let mut extra = good();
    extra["note"] = json!("x");
    let bad = [
        extra,
        change("/op", json!("like")),
        change("/op", json!("eq")),
        change("/op", json!("contains")),
        change("/values", json!([])),
        change("/values", json!([typed("1")])),
        change("/values/0", typed("1,000")),
        change("/values/0", typed("")),
        change("/values/0", typed(" 1")),
        change("/values/0", typed("3")),
        change("/values/0", json!({"kind":"expression","value":"1"})),
        change("/values/0", json!({"kind":"literal","value":1})),
        change("/compare", number(".", ".")),
        change("/compare", number(" ", "")),
        change("/compare", number(".", "\u{a0}")),
        change("/compare", number(".", "'")),
        change("/compare", json!({"kind":"number"})),
        change("/compare", json!({"kind":"guess"})),
        change("/compare", date("d/M/yyyy")),
        change("/compare", date("dd/MM/yyyy")),
        change("/compare", json!({"kind":"text"})),
        change("/column/table_id", json!("other")),
    ];
    let filter = |rules: &[Json]| {
        let step = typed_filter("f", "raw", ["all", "keep"], rules, "out");
        run(&[], HashMap::new(), "amount\n1\n", vec![step]).terminal
    };
    assert_eq!(filter(&[good()]), Terminal::Succeeded);
    let invalid = Terminal::Rejected(Failure::InvalidWorkflow);
    for rule in bad {
        assert_eq!(filter(std::slice::from_ref(&rule)), invalid, "{rule}");
    }
    assert_eq!(filter(&[]), invalid);
    assert_eq!(filter(&vec![good(); 33]), invalid);
    // The settings of one version are not those of the other.
    let mut old = tables::filter("f", "raw", &[(&token("amount"), "eq", "1")], "out");
    old["version"] = json!(2);
    let mut new = typed_filter("f", "raw", ["all", "keep"], &[good()], "out");
    new["version"] = json!(1);
    let mut later = typed_filter("f", "raw", ["all", "keep"], &[good()], "out");
    later["version"] = json!(3);
    let key = ("amount", "asc", number(".", ""));
    let twice = typed_sort("s", "raw", &[key.clone(), key.clone()], "out");
    let mut old_sort = tables::sort("s", "raw", &[(&token("amount"), "asc")], "out");
    old_sort["version"] = json!(2);
    let mut new_sort = typed_sort("s", "raw", &[key], "out");
    new_sort["version"] = json!(1);
    for step in [old, new, later, twice, old_sort, new_sort] {
        let report = run(&[], HashMap::new(), "amount\n1\n", vec![step.clone()]);
        assert_eq!(report.terminal, invalid, "{step}");
    }
    // Two keys that name one column by two identities are one key too many.
    let key = ("amount", "asc", number(".", ""));
    let mut twins = typed_sort("s", "raw", &[key.clone(), key], "out");
    let second = "/inputs/columns/value/value/1/value/column/value/column_id/value";
    *twins.pointer_mut(second).unwrap() = json!("column_p_00000000000000ff:amount");
    let report = run(&[], HashMap::new(), "amount\n1\n", vec![twins]);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
}

#[test]
fn a_jump_on_the_last_round_does_not_give_an_earlier_step_the_final_table() {
    for jump in ["break", "continue"] {
        let parts = step(
            "split",
            "text.split",
            json!({"text":literal("Text",json!("a,b")),"delimiter":literal("Text",json!(","))}),
            json!({"parts":"parts"}),
        );
        let branch = json!({"id":"choose","kind":"if","version":2,
            "condition":{"kind":"rules","match":"all","rules":[{"source":"item",
                "compare":text(false),"op":"eq","values":[{"kind":"literal","value":"b"}]}]},
            "then":[{"kind":jump,"id":"jump","version":1}],"else":[]});
        let keep = |node, word| {
            let rules = [rule("raw", "word", &text(false), "eq", &[typed(word)])];
            typed_filter(node, "raw", ["all", "keep"], &rules, "out")
        };
        let body = vec![branch, keep("later", "b")];
        let report = run(
            &[("parts", "List", "local"), ("item", "Text", "local")],
            HashMap::new(),
            "word,id\na,1\nb,2\n",
            vec![
                keep("early", "a"),
                parts,
                each("each", "parts", "item", body),
            ],
        );
        assert_eq!(ids(&report), [2]);
        let out = id("out");
        let early = report
            .tables
            .iter()
            .find(|table| table.node == id("early"))
            .unwrap();
        assert!(early.overwritten_in_loop);
        assert_eq!(
            report.first_rows.get(&early.node, &out).unwrap().rows[0][0].text,
            "a"
        );
        assert!(report.tables.iter().all(|table| table.node != id("later")));
        assert!(report.first_rows.get(&id("later"), &out).is_none());
    }
}
