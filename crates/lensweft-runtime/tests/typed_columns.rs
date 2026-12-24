//! Map columns version 2 against simple rules written a second time. What each
//! cell means is written by hand next to it, in whole thousandths.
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
use tables::*;
use typed::{calculation as calculated, *};

struct Memory(String);

impl FileHost for Memory {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok(self.0.clone().into_bytes())
    }
}

fn run_given(csv: &str, step: Json, count: i64, word: &str) -> RunReport {
    let variables = [
        ("raw", "DataTable", "local"),
        ("count", "Integer", "input"),
        ("word", "Text", "input"),
        ("out", "DataTable", "output"),
    ];
    Run {
        wire: &wire(&variables, vec![read("read", "a.csv", "raw"), step.clone()]),
        columns: &[],
        files: &Memory(csv.to_owned()),
        stop: &StopSignal::default(),
        // A run takes only the values that its steps read.
        inputs: [
            (from("count"), "count", Value::Integer(count)),
            (from("word"), "word", Value::Text(word.to_owned())),
        ]
        .into_iter()
        .filter(|(used, ..)| step.to_string().contains(&used.to_string()))
        .map(|(_, name, value)| (id(name), value))
        .collect(),
    }
    .report()
}

fn run(csv: &str, step: Json) -> RunReport {
    run_given(csv, step, 0, "")
}

fn put(modes: [&str; 2], columns: &[(&str, Json)]) -> Json {
    typed_columns("m", "raw", modes, columns, "out")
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Amount {
    Is(i128),
    Empty,
    Unfit,
}
use Amount::{Empty, Is, Unfit};

/// With "," as the decimal sign and "." between thousands.
const COMMA: [(&str, Amount); 11] = [
    ("", Empty),
    ("n/a", Unfit),
    ("1,234.5", Unfit),
    ("5", Is(5_000)),
    ("0", Is(0)),
    ("-0,00", Is(0)),
    ("1.234,5", Is(1_234_500)),
    ("-7,125", Is(-7_125)),
    ("0,005", Is(5)),
    ("999.999,99", Is(999_999_990)),
    ("00012", Is(12_000)),
];
/// The plain form.
const POINT: [(&str, Amount); 9] = [
    ("", Empty),
    ("1,5", Unfit),
    ("3", Is(3_000)),
    ("0.000", Is(0)),
    ("-2", Is(-2_000)),
    ("0.7", Is(700)),
    ("-0.125", Is(-125)),
    ("1000", Is(1_000_000)),
    ("6.10", Is(6_100)),
];

/// `top` / `bottom` rounded half away from zero, "," as the sign.
fn rounded(top: i128, bottom: i128, places: usize) -> String {
    let (top, bottom) = (top * bottom.signum(), bottom.abs());
    let size = (2 * top.abs() * 10_i128.pow(places as u32) + bottom) / (2 * bottom);
    let digits = format!("{:0>1$}", size, places + 1);
    let (whole, part) = digits.split_at(digits.len() - places);
    let sign = if top < 0 && size > 0 { "-" } else { "" };
    let mark = if places > 0 { "," } else { "" };
    format!("{sign}{whole}{mark}{part}")
}

#[test]
fn calculations_agree_with_simple_rules() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let (comma, point) = (number(",", "."), number(".", ""));
    let (left, right) = (
        number_cell("raw", "Left", &comma),
        number_cell("raw", "Right", &point),
    );
    let (mut refused, mut worked) = (0, 0);
    for round in 0..500 {
        // Every second round has only numbers that divide.
        let clean = round % 2 == 0;
        let rows: Vec<_> = (0..[0, 1, 6, 40][random.below(4)])
            .map(|_| loop {
                let row = (
                    COMMA[random.below(COMMA.len())],
                    POINT[random.below(POINT.len())],
                );
                if !clean || (row.0 .1 != Unfit && !matches!(row.1 .1, Unfit | Is(0))) {
                    break row;
                }
            })
            .collect();
        let mut csv = "Left,Right".to_owned();
        for (left, right) in &rows {
            csv += &format!("\n\"{}\",\"{}\"", left.0, right.0);
        }
        let operator = ["add", "subtract", "multiply", "divide"][random.below(4)];
        let places = match random.below(5) {
            0 if operator != "divide" => None,
            n => Some([0, 1, 2, 7, 10][n]),
        };
        let unfit = ["refuse", "empty"][random.below(2)];
        let decimals = places.map_or(String::new(), |n: usize| n.to_string());
        let sum = calculated([&left, &right], operator, &decimals);
        let report = run(&csv, put(["leave_out", unfit], &[("Result", sum)]));
        let case = format!("{operator} {places:?} {unfit}\n{csv}");

        let mut counts = [(0, 0); 2];
        let mut expected = vec!["Result".to_owned()];
        for (left, right) in &rows {
            for (count, value) in counts.iter_mut().zip([left.1, right.1]) {
                count.0 += u64::from(value == Empty);
                count.1 += u64::from(value == Unfit);
            }
            let (Is(a), Is(b)) = (left.1, right.1) else {
                expected.push(String::new());
                continue;
            };
            let (top, bottom) = match operator {
                "add" => (a + b, 1_000),
                "subtract" => (a - b, 1_000),
                "multiply" => (a * b, 1_000_000),
                _ => (a, b),
            };
            if bottom == 0 {
                counts[1].1 += 1;
                expected.push(String::new());
                continue;
            }
            expected.push(match places {
                Some(places) => rounded(top, bottom, places),
                None => {
                    let all = rounded(top, bottom, 6);
                    all.trim_end_matches('0').trim_end_matches(',').to_owned()
                }
            });
        }
        let step = report.cells.iter().find(|step| step.node == id("m"));
        let keys = step.map(|step| &step.keys[..]).unwrap_or_default();
        let given: Vec<_> = keys.iter().map(|key| (key.empty, key.unfit)).collect();
        assert_eq!(given, counts, "{case}");
        if let Some(at) = counts.iter().position(|count| count.1 > 0) {
            if unfit == "refuse" {
                let failed = Terminal::Failed(Failure::UnfitCell);
                assert_eq!(report.terminal, failed, "{case}");
                assert!(report.outputs.is_empty(), "{case}");
                assert_eq!(report.refused_column.as_ref(), Some(&keys[at].column));
                refused += 1;
                continue;
            }
        }
        worked += 1;
        assert_eq!(output(&report, "out"), expected, "{case}");
    }
    assert!(refused > 60 && worked > 250, "{refused} {worked}");
}

/// The results are worked out by hand.
#[test]
fn a_calculation_is_exact_at_any_length() {
    let point = number(".", "");
    let (a, b) = (
        number_cell("raw", "A", &point),
        number_cell("raw", "B", &point),
    );
    let one = |left: &str, operator, right: &str, decimals| {
        let sum = calculated([&a, &b], operator, decimals);
        let step = put(["leave_out", "empty"], &[("R", sum)]);
        let report = run(&format!("A,B\n{left},{right}"), step);
        output(&report, "out").remove(1)
    };
    // Binary floating point gives 0.30000000000000004 here.
    assert_eq!(one("0.1", "add", "0.2", ""), "0.3");
    assert_eq!(one("1.50", "subtract", "1.5", ""), "0");
    assert_eq!(one("1.50", "subtract", "1.5", "2"), "0.00");
    assert_eq!(one("1.005", "multiply", "1", "2"), "1.01");
    assert_eq!(one("-0.004", "multiply", "1", "2"), "0.00");
    assert_eq!(one("2", "divide", "3", "10"), "0.6666666667");
    assert_eq!(one("-1", "divide", "8", "2"), "-0.13");
    assert_eq!(one("0", "divide", "-8", "2"), "0.00");
    let nines = "9".repeat(60);
    let square = format!("{}8{}1", "9".repeat(59), "0".repeat(59));
    assert_eq!(one(&nines, "multiply", &nines, ""), square);
    assert_eq!(one(&square, "divide", &nines, "0"), nines);
    // 200 digits are a number to calculate with, 201 are not.
    let long = "9".repeat(200);
    let one_more = format!("1{}", "0".repeat(200));
    assert_eq!(one(&long, "add", "1", ""), one_more);
    assert_eq!(one(&one_more, "add", "1", ""), "");
}

const CSV: &str = "Id,Town,Price,Note\n1,Hue,\"1,5\",\n2,Hanoi,\"2,25\",late\n3,,,x";

#[test]
fn columns_are_chosen_renamed_and_put_together() {
    let comma = number(",", "");
    let price = number_cell("raw", "Price", &comma);
    let count = from("count");
    let columns = [
        ("Place", cell("raw", "Town")),
        ("", cell("raw", "Id")),
        (
            "Label",
            serde_json::json!({"kind":"text","parts":[cell("raw", "Id"), typed(" - "),
                cell("raw", "Town"), from("word"), cell("raw", "Note")]}),
        ),
        ("Double", calculated([&price, &typed("2")], "multiply", "")),
        ("Share", calculated([&count, &price], "divide", "1")),
    ];
    let only = put(["leave_out", "empty"], &columns);
    let report = run_given(CSV, only.clone(), 3, "/");
    assert_eq!(
        output(&report, "out"),
        [
            "Place|Id|Label|Double|Share",
            "Hue|1|1 - Hue/|3|2,0",
            "Hanoi|2|2 - Hanoi/late|4,5|1,3",
            "|3|3 - /x||",
        ]
    );
    let report = run_given(CSV, put(["keep", "empty"], &columns), 3, "/");
    assert_eq!(
        output(&report, "out"),
        [
            "Id|Place|Price|Note|Label|Double|Share",
            "1|Hue|1,5||1 - Hue/|3|2,0",
            "2|Hanoi|2,25|late|2 - Hanoi/late|4,5|1,3",
            "3|||x|3 - /x||",
        ]
    );
    let Some((_, Value::Table(table))) = report.outputs.first() else {
        panic!("a table")
    };
    assert!(table.columns().all(|column| column.ty == Scalar::Text));
    // No rows are no error, and the columns are there.
    let report = run_given("Id,Town,Price,Note", only, 0, "/");
    assert_eq!(output(&report, "out"), ["Place|Id|Label|Double|Share"]);

    // Two columns change their names with each other.
    let swap = [("Town", cell("raw", "Id")), ("Id", cell("raw", "Town"))];
    let report = run("Id,Town\n1,Hue", put(["keep", "empty"], &swap));
    assert_eq!(output(&report, "out"), ["Town|Id", "1|Hue"]);
}

#[test]
fn errors_name_what_was_wrong() {
    let price = number_cell("raw", "Price", &number(",", ""));
    let divided = calculated([&price, &from("count")], "divide", "1");
    let step = |unfit| put(["leave_out", unfit], &[("Share", divided.clone())]);
    let report = run_given(CSV, step("refuse"), 0, "");
    assert_eq!(report.terminal, Terminal::Failed(Failure::ZeroDivisor));
    assert_eq!(report.refused_variable, Some(id("count")));
    assert_eq!(report.rejected_node, Some(id("m")));
    let report = run_given(CSV, step("empty"), 0, "");
    assert_eq!(output(&report, "out"), ["Share", "", "", ""]);

    // A new name that another column has.
    let twice = [("Note", cell("raw", "Town"))];
    let report = run(CSV, put(["keep", "empty"], &twice));
    assert_eq!(report.terminal, Terminal::Failed(Failure::ColumnCollision));
    let report = run(CSV, put(["leave_out", "empty"], &twice));
    assert_eq!(output(&report, "out")[..2], ["Note", "Hue"]);

    let missing = [("", cell("raw", "Street"))];
    let report = run(CSV, put(["leave_out", "empty"], &missing));
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    assert_eq!(report.refused_column.as_deref(), Some("Street"));
}

/// The result of one step is bounded before it is put together.
#[test]
fn a_long_text_stops_at_the_limit() {
    let csv = format!("A\n{}", format!("{}\n", "x".repeat(7_000)).repeat(900));
    let parts = vec![cell("raw", "A"); 16];
    let long = serde_json::json!({"kind":"text","parts":parts});
    let report = run(&csv, put(["leave_out", "empty"], &[("Long", long)]));
    let over = matches!(report.terminal, Terminal::Failed(Failure::OverLimit(_)));
    assert!(over, "{:?}", report.terminal);
    assert!(report.outputs.is_empty());
}
