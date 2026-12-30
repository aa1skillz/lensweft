//! Independent review of Compare tables (`data.join` version 3): random tables
//! against rules written a second time from the description of the step. The
//! oracle shares no code with the product. It reads each cell on its own and
//! looks for partners by going through every row. All data is synthetic.
//!
//! One case can be repeated with `COMPARE_SEED=<seed>`; the failure names it.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use tables::*;
use typed::token;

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

/// SplitMix64: every seed gives an unrelated case.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() % limit as u64).unwrap()
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.below(all.len())]
    }

    fn shuffle<T>(&mut self, all: &mut [T]) {
        for n in (1..all.len()).rev() {
            all.swap(n, self.below(n + 1));
        }
    }
}

// ---- The oracle: how one cell is read ------------------------------------

#[derive(Clone, Copy, Debug)]
enum Rule {
    Text {
        case: bool,
        spaces: bool,
        nfc: bool,
        zeros: bool,
    },
    /// The decimal sign and the group sign of each side.
    Number([(char, Option<char>); 2]),
    Date([&'static str; 2]),
}

/// A cell in one plain spelling, or nothing when it has no value of this kind.
type Plain = Option<String>;

fn plain_text(cell: &str, case: bool, spaces: bool) -> Plain {
    let text = if spaces {
        cell.split(char::is_whitespace)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        cell.to_owned()
    };
    // The generator only uses letters whose folding is their small letter.
    let text = if case { text.to_lowercase() } else { text };
    (!text.is_empty()).then_some(text)
}

fn plain_number(cell: &str, (decimal, group): (char, Option<char>)) -> Plain {
    let (minus, rest) = match cell.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, cell),
    };
    let mut halves = rest.splitn(2, decimal);
    let whole = halves.next().unwrap();
    let part = halves.next();
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if part.is_some_and(|part| !digits(part)) {
        return None;
    }
    let whole = match group {
        Some(sign) if whole.contains(sign) => {
            let blocks: Vec<_> = whole.split(sign).collect();
            let first = blocks[0];
            let good = digits(first)
                && first.len() < 4
                && !first.starts_with('0')
                && blocks[1..].iter().all(|b| b.len() == 3 && digits(b));
            if !good {
                return None;
            }
            blocks.concat()
        }
        _ if digits(whole) => whole.to_owned(),
        _ => return None,
    };
    let whole = whole.trim_start_matches('0');
    let part = part.unwrap_or("").trim_end_matches('0');
    let sign = if minus && !(whole.is_empty() && part.is_empty()) {
        "-"
    } else {
        ""
    };
    Some(format!("{sign}{whole}.{part}"))
}

fn plain_date(cell: &str, pattern: &str) -> Plain {
    let (sign, order) = match pattern {
        "yyyy-MM-dd" => ('-', [0, 1, 2]),
        "dd/MM/yyyy" => ('/', [2, 1, 0]),
        _ => ('/', [2, 0, 1]),
    };
    let parts: Vec<_> = cell.split(sign).collect();
    let widths: Vec<_> = pattern.split(sign).map(str::len).collect();
    let fits = parts.len() == 3
        && parts
            .iter()
            .zip(widths)
            .all(|(p, w)| p.len() == w && p.bytes().all(|b| b.is_ascii_digit()));
    if !fits {
        return None;
    }
    let [year, month, day] = order.map(|at| parts[at].parse::<u32>().unwrap());
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        1..=12 => 31,
        _ => return None,
    };
    (year > 0 && (1..=last).contains(&day)).then(|| format!("{year}/{month}/{day}"))
}

impl Rule {
    fn plain(self, side: usize, cell: &str) -> Plain {
        match self {
            Self::Text {
                case,
                spaces,
                nfc,
                zeros,
            } => {
                let mut text = plain_text(cell, case, spaces)?;
                // The generated alphabet has only these decomposed spellings.
                if nfc {
                    text = text.replace("o\u{301}", "ó").replace("O\u{301}", "Ó");
                }
                if zeros {
                    let digits: Vec<_> =
                        text.chars().filter(|&c| "0123456789".contains(c)).collect();
                    if digits.len() == text.len() {
                        let first = digits
                            .iter()
                            .position(|&c| c != '0')
                            .unwrap_or(digits.len() - 1);
                        return Some(digits[first..].iter().collect());
                    }
                }
                Some(text)
            }
            Self::Number(formats) => plain_number(cell, formats[side]),
            Self::Date(patterns) => plain_date(cell, patterns[side]),
        }
    }

    fn json(self) -> Json {
        let (sides, spaces) = match self {
            Self::Text { case, spaces, .. } => ([typed::text(case), typed::text(case)], spaces),
            Self::Number(formats) => (
                formats.map(|(d, g)| {
                    typed::number(&d.to_string(), &g.map_or(String::new(), |g| g.to_string()))
                }),
                false,
            ),
            Self::Date(patterns) => (patterns.map(typed::date), false),
        };
        let mut value = json!({"left":sides[0],"right":sides[1],"ignore_spaces":spaces});
        if let Self::Text { nfc, zeros, .. } = self {
            if nfc {
                value["normalize_nfc"] = json!(true);
            }
            if zeros {
                value["ignore_leading_zeros"] = json!(true);
            }
        }
        value
    }

    /// Two value cells of one pair. A cell that cannot be read is different,
    /// but two such cells with the same characters are the same.
    fn same(self, left: &str, right: &str) -> bool {
        match (self.plain(0, left), self.plain(1, right)) {
            (Some(a), Some(b)) => a == b,
            (None, None) => left == right || matches!(self, Self::Text { .. }),
            _ => false,
        }
    }
}

// ---- The generator -------------------------------------------------------

fn random_rule(r: &mut Random, key: bool) -> Rule {
    let format =
        |r: &mut Random| [('.', None), (',', None), ('.', Some(',')), (',', Some('.'))][r.below(4)];
    let pattern = |r: &mut Random| ["yyyy-MM-dd", "dd/MM/yyyy", "MM/dd/yyyy"][r.below(3)];
    match r.below(3) {
        0 => Rule::Text {
            case: r.one_in(2),
            spaces: r.one_in(2),
            nfc: key && r.one_in(2),
            zeros: key && r.one_in(2),
        },
        1 => Rule::Number([format(r), format(r)]),
        _ => Rule::Date([pattern(r), pattern(r)]),
    }
}

/// One of many spellings of value number `n`, and sometimes no such value.
fn spelled(r: &mut Random, rule: Rule, side: usize, n: usize) -> String {
    if r.one_in(30) {
        return r
            .pick(&[
                "",
                " ",
                "?",
                "31/02/2026",
                "1e3",
                "+5",
                "1,00",
                "1.00.0",
                "-",
            ])
            .into();
    }
    match rule {
        Rule::Text {
            case,
            spaces,
            nfc,
            zeros,
        } => {
            if zeros && r.one_in(2) {
                let padding = "0".repeat(r.below(4));
                let suffix = r.pick(&["", "", "", "A", ".0"]);
                return format!("{padding}{n}{suffix}");
            }
            let word = ["Đơn", "ƠN", "ab", "Mai", "hóa"][n % 5];
            // Mostly spellings that this rule takes as one, sometimes others.
            let stray = r.one_in(20);
            let word = match r.below(3) {
                0 if case || stray => word.to_lowercase(),
                1 if case || stray => word.to_uppercase(),
                _ => word.to_owned(),
            };
            let word = if nfc && r.one_in(2) {
                word.replace('ó', "o\u{301}").replace('Ó', "O\u{301}")
            } else {
                word
            };
            let (mut gap, mut before, mut after) = (" ", "", "");
            if spaces || stray {
                gap = r.pick(&[" ", "  ", "\u{a0}", "\t"]);
                (before, after) = (r.pick(&["", " "]), r.pick(&["", "  "]));
            }
            let extra = ["", ",", "\"", "|"][n / 5 % 4];
            format!("{before}{word}{gap}{:03}{extra}{after}", n / 5)
        }
        Rule::Number(formats) => {
            let (decimal, group) = formats[side];
            let whole = [0, 7, 999, 1000, 1234, 12_000, 9_007_199_254_740_992][n % 7] + n / 7;
            let mut text = whole.to_string();
            if let (Some(sign), true) = (group, r.one_in(2)) {
                let mut at = text.len();
                while at > 3 {
                    at -= 3;
                    text.insert(at, sign);
                }
            } else if r.one_in(4) {
                text.insert_str(0, "00");
            }
            if n.is_multiple_of(3) {
                text += &format!("{decimal}5");
            } else if r.one_in(4) {
                text += &format!("{decimal}0");
            }
            if n.is_multiple_of(3) && r.one_in(3) {
                text.push('0');
            }
            if n % 4 == 1 {
                text.insert(0, '-');
            }
            text
        }
        Rule::Date(patterns) => {
            let (year, month, day) = (2023 + n / 300, 1 + n % 12, 1 + n / 12 % 28);
            match patterns[side] {
                "yyyy-MM-dd" => format!("{year}-{month:02}-{day:02}"),
                "dd/MM/yyyy" => format!("{day:02}/{month:02}/{year}"),
                _ => format!("{month:02}/{day:02}/{year}"),
            }
        }
    }
}

type Rows = Vec<Vec<String>>;

struct Case {
    keys: Vec<Rule>,
    values: Vec<Rule>,
    all: bool,
    /// Keys, then values. The files have them in another order.
    rows: [Rows; 2],
}

fn random_case(r: &mut Random, most_rows: usize) -> Case {
    let keys: Vec<_> = (0..1 + r.below(3)).map(|_| random_rule(r, true)).collect();
    let count = [0, 1, 2, 3, 16][r.below(5)];
    let values: Vec<_> = (0..count).map(|_| random_rule(r, false)).collect();
    let may_repeat = r.one_in(5);
    let sizes = [(); 2].map(|()| r.below(most_rows + 1));
    let pool = 2 + sizes[0].max(sizes[1]);
    let mut side = 0;
    let rows = sizes.map(|size| {
        let mut rows: Rows = Vec::new();
        for _ in 0..size {
            // One number for the row, so that whole keys meet often.
            let n = r.below(pool);
            let mut row: Vec<_> = keys.iter().map(|&k| spelled(r, k, side, n)).collect();
            let off = r.one_in(3);
            row.extend(values.iter().map(|&v| {
                let near = if off && r.one_in(2) { n + 1 } else { n };
                spelled(r, v, side, near)
            }));
            let known = plain_key(&keys, side, &row);
            let repeated =
                known.is_some() && rows.iter().any(|o| plain_key(&keys, side, o) == known);
            if may_repeat || !repeated {
                rows.push(row);
            }
        }
        side += 1;
        rows
    });
    Case {
        keys,
        values,
        all: r.one_in(2),
        rows,
    }
}

fn plain_key(keys: &[Rule], side: usize, row: &[String]) -> Option<Vec<String>> {
    let parts = keys
        .iter()
        .zip(row)
        .map(|(key, cell)| key.plain(side, cell));
    parts.collect()
}

// ---- What the oracle expects ---------------------------------------------

#[derive(Debug, Default, Eq, PartialEq)]
struct Expected {
    lines: Vec<String>,
    /// same, different, only left, only right
    counts: [usize; 4],
    changed: Vec<u16>,
    /// Every row of both tables by its place, also the equal ones.
    pairs: Vec<(Option<usize>, Option<usize>, bool)>,
}

/// The table that has a key twice, and the second row with it.
type Repeated = (bool, [Vec<String>; 2]);

fn expected(case: &Case) -> Result<Expected, Repeated> {
    let n = case.keys.len();
    let keys = |side: usize| -> Vec<_> {
        let rows = case.rows[side].iter();
        rows.map(|row| plain_key(&case.keys, side, row)).collect()
    };
    let known = [keys(0), keys(1)];
    for side in [1, 0] {
        for (at, key) in known[side].iter().enumerate() {
            if key.is_some() {
                if let Some(first) = known[side][..at]
                    .iter()
                    .position(|candidate| candidate == key)
                {
                    return Err((
                        side == 1,
                        [first, at].map(|row| case.rows[side][row][..n].to_vec()),
                    ));
                }
            }
        }
    }
    let mut out = Expected::default();
    let names = (0..n).map(|i| format!("lk{i}"));
    let names =
        names.chain((0..case.values.len()).flat_map(|i| [format!("a{i}"), format!("b{i}")]));
    out.lines
        .push(names.chain(["state".into()]).collect::<Vec<_>>().join("¦"));
    let line = |key: &[String], a: Option<&[String]>, b: Option<&[String]>, state: String| {
        let mut cells = key.to_vec();
        for i in 0..case.values.len() {
            for side in [a, b] {
                cells.push(side.map_or(String::new(), |row| row[n + i].clone()));
            }
        }
        cells.push(state);
        cells.join("¦")
    };
    for (at, (row, key)) in case.rows[0].iter().zip(&known[0]).enumerate() {
        let partner = key
            .as_ref()
            .and_then(|_| known[1].iter().position(|k| k == key));
        let Some(partner) = partner else {
            out.counts[2] += 1;
            out.pairs.push((Some(at), None, false));
            out.changed.push(0);
            out.lines
                .push(line(&row[..n], Some(row), None, "LEFT".into()));
            continue;
        };
        let other = &case.rows[1][partner];
        let mut mask = 0_u16;
        let mut labels = Vec::new();
        for (i, rule) in case.values.iter().enumerate() {
            if !rule.same(&row[n + i], &other[n + i]) {
                mask += 1 << i;
                labels.push(format!("v{i}"));
            }
        }
        out.counts[usize::from(mask != 0)] += 1;
        out.pairs.push((Some(at), Some(partner), mask != 0));
        if mask == 0 {
            if !case.all {
                continue;
            }
            labels.push("SAME".into());
        }
        out.changed.push(mask);
        out.lines
            .push(line(&row[..n], Some(row), Some(other), labels.join(", ")));
    }
    for (at, (row, key)) in case.rows[1].iter().zip(&known[1]).enumerate() {
        if key.is_none() || !known[0].contains(key) {
            out.counts[3] += 1;
            out.pairs.push((None, Some(at), false));
            out.changed.push(0);
            out.lines
                .push(line(&row[..n], None, Some(row), "RIGHT".into()));
        }
    }
    Ok(out)
}

// ---- The product ----------------------------------------------------------

fn csv(r: &mut Random, prefix: char, case: &Case, side: usize) -> String {
    let n = case.keys.len();
    // Another column that no rule names, and any order of the columns.
    let mut order: Vec<_> = (0..=n + case.values.len()).collect();
    r.shuffle(&mut order);
    let quoted = |cell: &str| format!("\"{}\"", cell.replace('"', "\"\""));
    let name = |at: usize| match at {
        _ if at < n => format!("{prefix}k{at}"),
        _ if at < n + case.values.len() => format!("{prefix}v{}", at - n),
        _ => "note".into(),
    };
    let header: Vec<_> = order.iter().map(|&at| quoted(&name(at))).collect();
    let mut text = header.join(",");
    for row in &case.rows[side] {
        let cells = order
            .iter()
            .map(|&at| quoted(row.get(at).map_or("-", String::as_str)));
        text += "\r\n";
        text += &cells.collect::<Vec<_>>().join(",");
    }
    text
}

fn workflow(case: &Case) -> Vec<u8> {
    let column = |table: &str, name: String| json!({"table_id":table,"provider_id":"p","schema_id":"s","schema_revision":"r","column_id":token(&name)});
    let pair = |kind: char, i: usize, rule: Rule| json!({"left":column("l", format!("l{kind}{i}")),"right":column("r", format!("r{kind}{i}")),"compare":rule.json()});
    let keys = case
        .keys
        .iter()
        .enumerate()
        .map(|(i, &rule)| pair('k', i, rule));
    let values = case.values.iter().enumerate().map(|(i, &rule)| {
        let mut value = pair('v', i, rule);
        value["label"] = json!(format!("v{i}"));
        value["left_name"] = json!(format!("a{i}"));
        value["right_name"] = json!(format!("b{i}"));
        value
    });
    let options = json!({"pairs":keys.collect::<Vec<_>>(),"values":values.collect::<Vec<_>>(),
        "rows":if case.all {"all"} else {"different"},
        "status":{"name":"state","only_left":"LEFT","only_right":"RIGHT","same":"SAME"}});
    let mut node = step(
        "compare",
        "data.join",
        json!({"left":from("l"),"right":from("r"),"options":literal("JSON", options)}),
        json!({"table":"out"}),
    );
    node["version"] = json!(3);
    wire(
        &["l", "r", "out"].map(|name| (name, "DataTable", "output")),
        vec![
            read("read1", "l.csv", "l"),
            read("read2", "r.csv", "r"),
            node,
        ],
    )
}

fn check(seed: u64, most_rows: usize) -> Result<Expected, Repeated> {
    let r = &mut Random(seed);
    let mut case = random_case(r, most_rows);
    // Only one of two equal spellings can be read: see `review_compare_bugs.rs`.
    let n = case.keys.len();
    let [left, right] = &mut case.rows;
    for (i, rule) in case.values.iter().enumerate() {
        for a in left.iter() {
            for b in right.iter_mut() {
                let (x, y) = (&a[n + i], &b[n + i]);
                if x == y && rule.plain(0, x).is_some() != rule.plain(1, y).is_some() {
                    b[n + i] = "unreadable".into();
                }
            }
        }
    }
    let wire = workflow(&case);
    let report = Run {
        wire: &wire,
        columns: &[],
        files: &Files(HashMap::from([
            ("l.csv", csv(r, 'l', &case, 0)),
            ("r.csv", csv(r, 'r', &case, 1)),
        ])),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    let wanted = expected(&case);
    match &wanted {
        Err((right, cells)) => {
            assert_eq!(
                report.terminal,
                Terminal::Failed(Failure::DuplicateKey),
                "seed {seed}"
            );
            let (side, shown) = report.first_rows.duplicate_keys(&id("compare")).unwrap();
            assert_eq!(
                (side, shown),
                (*right, cells.each_ref().map(Vec::as_slice)),
                "seed {seed}"
            );
        }
        Ok(wanted) => {
            assert_eq!(report.terminal, Terminal::Succeeded, "seed {seed}");
            let out = report.outputs.iter().find(|(key, _)| key.as_str() == "out");
            let Some((_, Value::Table(out))) = out else {
                panic!("no table, seed {seed}")
            };
            let mut lines = vec![out.columns().map(|c| c.name).collect::<Vec<_>>().join("¦")];
            lines.extend(out.rows().iter().map(|row| row.cells().join("¦")));
            assert_eq!(lines, wanted.lines, "seed {seed}");
            let cells = report
                .cells
                .iter()
                .find(|c| c.node == id("compare"))
                .unwrap();
            let info = cells.compare.as_ref().unwrap();
            assert_eq!(
                [info.same, info.different, info.only_left, info.only_right],
                wanted.counts,
                "seed {seed}"
            );
            assert_eq!(info.changed, wanted.changed, "seed {seed}");
            let places = info.pairs.as_deref().unwrap().iter();
            let places = places.map(|pair| (pair.left(), pair.right(), pair.differs()));
            assert!(places.eq(wanted.pairs.iter().copied()), "seed {seed}");
            // Every row of both tables is counted exactly once.
            let pairs = info.same + info.different;
            assert_eq!(pairs + info.only_left, case.rows[0].len(), "seed {seed}");
            assert_eq!(pairs + info.only_right, case.rows[1].len(), "seed {seed}");
            let table = report
                .tables
                .iter()
                .find(|t| t.node == id("compare"))
                .unwrap();
            assert_eq!(table.right_alone, Some(info.only_right), "seed {seed}");
            assert_eq!(table.source_rows, [case.rows[0].len(), case.rows[1].len()]);
            for (at, counted) in cells.keys.iter().enumerate() {
                let (rule, side) = (case.keys[at / 2], at % 2);
                let column = || case.rows[side].iter().map(|row| row[at / 2].as_str());
                let none = column().filter(|c| rule.plain(side, c).is_none()).count() as u64;
                assert_eq!(counted.empty + counted.unfit, none, "seed {seed}");
                if !matches!(rule, Rule::Text { .. }) {
                    let empty = column().filter(|c| c.is_empty()).count() as u64;
                    assert_eq!(counted.empty, empty, "seed {seed}");
                }
            }
        }
    }
    wanted
}

#[test]
fn random_tables_agree_with_the_oracle() {
    if let Ok(seed) = std::env::var("COMPARE_SEED") {
        let seed = seed.parse().unwrap();
        for most in [6, 40] {
            let _ = check(seed, most);
        }
        return;
    }
    // Also show that the cases reach every outcome.
    let (mut refused, mut empty, mut totals) = ([0; 2], 0, [0; 4]);
    for seed in 0..3000 {
        match check(seed, if seed % 3 == 0 { 40 } else { 6 }) {
            Err((right, _)) => refused[usize::from(right)] += 1,
            Ok(found) => {
                empty += usize::from(found.lines.len() == 1);
                for (total, n) in totals.iter_mut().zip(found.counts) {
                    *total += n;
                }
            }
        }
    }
    println!("refused left/right {refused:?}, empty results {empty}, same/different/left/right {totals:?}");
    assert!(refused.iter().all(|n| *n > 50), "{refused:?}");
    assert!(
        empty > 50 && totals.iter().all(|n| *n > 1000),
        "{empty} {totals:?}"
    );
}

#[test]
fn large_tables_agree_with_the_oracle() {
    for seed in 90_000..90_006 {
        let _ = check(seed, 1500);
    }
}

/// The count of a Group is a whole number and not a text, and one comparison
/// can feed the next.
#[test]
fn a_count_and_an_earlier_result_can_be_compared() {
    let text = Rule::Text {
        case: false,
        spaces: false,
        nfc: false,
        zeros: false,
    };
    let compare = |node: &str,
                   [left, right]: [&str; 2],
                   key: [&str; 2],
                   value: [&str; 2],
                   rule: Rule,
                   to: &str| {
        let column = |table: &str, name: &str| json!({"table_id":table,"provider_id":"p","schema_id":"s","schema_revision":"r","column_id":token(name)});
        let mut step = step(
            node,
            "data.join",
            json!({"left":from(left),"right":from(right),"options":literal("JSON", json!({
                "pairs":[{"left":column(left, key[0]),"right":column(right, key[1]),"compare":text.json()}],
                "values":[{"left":column(left, value[0]),"right":column(right, value[1]),"compare":rule.json(),
                    "label":"n","left_name":"one","right_name":"two"}],
                "rows":"all","status":{"name":"state","only_left":"L","only_right":"R","same":"S"}}))}),
            json!({"table":to}),
        );
        step["version"] = json!(3);
        step
    };
    let plain = Rule::Number([('.', None), ('.', None)]);
    let wire = wire(
        &["l", "r", "counted", "first", "second"].map(|name| (name, "DataTable", "output")),
        vec![
            read("read1", "l.csv", "l"),
            read("read2", "r.csv", "r"),
            group("group", "l", &["k"], "n", "counted"),
            compare(
                "one",
                ["counted", "r"],
                ["k", "k"],
                ["n", "n"],
                plain,
                "first",
            ),
            compare(
                "two",
                ["first", "r"],
                ["k", "k"],
                ["state", "n"],
                text,
                "second",
            ),
        ],
    );
    let report = Run {
        wire: &wire,
        columns: &[(column("l", "k"), "k".into())],
        files: &Files(HashMap::from([
            ("l.csv", "k\na\nb\na".into()),
            ("r.csv", "k,n\nb,2\na,2.0\nc,R".into()),
        ])),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    assert_eq!(
        output(&report, "first"),
        ["k|one|two|state", "a|2|2.0|S", "b|1|2|n", "c||R|R"]
    );
    assert_eq!(
        output(&report, "second"),
        ["k|one|two|state", "a|S|2.0|n", "b|n|2|n", "c|R|R|S"]
    );
}
