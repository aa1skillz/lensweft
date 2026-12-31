//! Projection of the exact result and its run-owned comparison snapshot.
use super::sheet::{
    day_number, group_name, is_number, write_sheets, ReadRow, Sheet, SheetCell, MAX_CELL,
};
use super::{CellKind, SheetError};
use crate::{
    csv::DataTable,
    portable_date::runtime_v1::parse_format::Pattern,
    runtime_v1::{
        comparison_snapshot::{ColumnPair, ComparisonSnapshot, Source},
        table::decimal::{difference, number_text},
        CompareSummary,
    },
};
use lensweft_editor::{
    workflow::{
        typed_join::JoinCompare,
        typed_table::{CellCompare, ExactNumber, Separator},
    },
    Date,
};
use std::{
    borrow::Cow,
    io::{self, Seek, Write},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy)]
pub enum WorkbookLanguage {
    English,
    Vietnamese,
}

impl WorkbookLanguage {
    fn say(self, en: &'static str, vi: &'static str) -> &'static str {
        match self {
            Self::English => en,
            Self::Vietnamese => vi,
        }
    }
}

pub struct ComparisonWorkbook<'a> {
    pub names: [&'a str; 2],
    pub started: SystemTime,
    pub earlier: bool,
    pub partial: bool,
    pub language: WorkbookLanguage,
}

/// Write a workbook for a result produced by Compare tables. Missing source
/// rows are disclosed in the first line of Summary.
pub fn write_comparison_workbook(
    table: &DataTable,
    summary: &CompareSummary,
    view: ComparisonWorkbook<'_>,
    out: impl Write + Seek,
    check: &dyn Fn() -> io::Result<()>,
) -> Result<(), SheetError> {
    let snapshot = summary.snapshot.as_deref().ok_or(SheetError::Comparison)?;
    let say = |en, vi| view.language.say(en, vi);
    let [a, b] = view.names;
    let mut names = [Cow::Borrowed(a), Cow::Borrowed(b)];
    if a.to_lowercase() == b.to_lowercase() {
        names = [
            Cow::Owned(format!("{a} (A)")),
            Cow::Owned(format!("{b} (B)")),
        ];
    }
    let only = say("Only in ", "Chỉ có ở ");
    let one = group_name(only, &names[0], "");
    let mut two = group_name(only, &names[1], "");
    if one.to_lowercase() == two.to_lowercase() {
        two = group_name(only, &names[1], " (B)");
        if one.to_lowercase() == two.to_lowercase() {
            two = group_name(only, &names[1], " (2)");
        }
    }

    let counts = [summary.only_left, summary.only_right];
    let alone = [&snapshot.sources[0], &snapshot.sources[1]].map(|s| s.alone.as_deref());
    let cut = alone
        .into_iter()
        .zip(counts)
        .any(|(rows, count)| rows.is_none() && count != 0);
    for (rows, count) in alone.into_iter().zip(counts) {
        if rows.is_some_and(|rows| rows.len() != count) {
            return Err(SheetError::Comparison);
        }
    }
    let width = snapshot.keys + 2 * (snapshot.pairs.len() - snapshot.keys) + 1;
    if table.columns.len() != width || table.rows.len() != summary.changed.len() {
        return Err(SheetError::Comparison);
    }
    let mut different = Vec::with_capacity(summary.different.min(table.rows.len()));
    for (at, &changed) in summary.changed.iter().enumerate() {
        check()?;
        if changed != 0 {
            different.push(at);
        }
    }
    if different.len() != summary.different {
        return Err(SheetError::Comparison);
    }

    let status = [
        view.earlier
            .then_some(say("Earlier result", "Kết quả của lượt chạy trước")),
        view.partial
            .then_some(say("Partial run", "Lượt chạy một phần")),
        cut.then_some(say(
            "Source rows were not retained",
            "Một số dòng nguồn không được giữ lại",
        )),
    ];
    let status = status.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let summary_header = [
        if status.is_empty() {
            say("Field", "Mục").to_owned()
        } else {
            status
        },
        say("Value", "Giá trị").to_owned(),
    ];
    let summary_rows = summary_rows(snapshot, summary, &view, [&names[0], &names[1]]);
    let describe: &ReadRow<'_> = &|at, cells| {
        let (label, cell): &(String, SheetCell<'_>) = &summary_rows[at];
        cells.push(SheetCell::text(label.as_str()));
        cells.push(SheetCell {
            text: Cow::Borrowed(cell.text.as_ref()),
            kind: cell.kind,
            changed: false,
        });
    };
    let mut sheets = vec![Sheet {
        name: say("Summary", "Tổng quan"),
        header: &summary_header,
        rows: summary_rows.len(),
        read: describe,
    }];

    let mut header = table.columns[..snapshot.keys].to_vec();
    let values = &snapshot.pairs[snapshot.keys..];
    for pair in values {
        header.extend(names.iter().map(|name| format!("{} ({name})", pair.label)));
        if matches!(pair.rule, JoinCompare::Number { .. }) {
            let delta = say("Difference (B − A)", "Chênh lệch (B − A)");
            header.push(format!("{} ({delta})", pair.label));
        }
    }
    let differences: &ReadRow<'_> = &|at, cells| {
        let at = different[at];
        let row = &table.rows[at].cells;
        for (text, pair) in row.iter().zip(&snapshot.pairs[..snapshot.keys]) {
            cells.push(typed(text, pair.rule.sides()[0], false));
        }
        for (i, (pair, texts)) in values
            .iter()
            .zip(row[snapshot.keys..].as_chunks::<2>().0)
            .enumerate()
        {
            let changed = summary.changed[at] & (1 << i) != 0;
            let [left, right] = pair.rule.sides();
            cells.push(typed(&texts[0], left, changed));
            cells.push(typed(&texts[1], right, changed));
            if let JoinCompare::Number { left, right } = pair.rule {
                let delta = || {
                    // The original oversized cell is refused by workbook preflight.
                    if texts.iter().any(|text| text.len() > MAX_CELL) {
                        return None;
                    }
                    let a = ExactNumber::parse(left, &texts[0])?;
                    let b = ExactNumber::parse(right, &texts[1])?;
                    Some(difference(&a, &b))
                };
                cells.push(SheetCell {
                    text: Cow::Owned(delta().unwrap_or_default()),
                    kind: CellKind::Number,
                    changed: false,
                });
            }
        }
    };
    if !different.is_empty() {
        sheets.push(Sheet {
            name: say("Differences", "Khác biệt"),
            header: &header,
            rows: different.len(),
            read: differences,
        });
    }

    let rules = [0, 1].map(|side| source_rules(snapshot, side));
    let first: &ReadRow<'_> = &|at, cells| {
        source_row(&snapshot.sources[0], &rules[0], at, cells);
    };
    let second: &ReadRow<'_> = &|at, cells| {
        source_row(&snapshot.sources[1], &rules[1], at, cells);
    };
    for (side, (name, read)) in [(&one, first), (&two, second)].into_iter().enumerate() {
        if let Some(rows) = alone[side].filter(|rows| !rows.is_empty()) {
            sheets.push(Sheet {
                name,
                header: &snapshot.sources[side].columns,
                rows: rows.len(),
                read,
            });
        }
    }
    write_sheets(&sheets, out, check)?;
    Ok(())
}

fn source_rules(snapshot: &ComparisonSnapshot, side: usize) -> Vec<Option<CellCompare>> {
    let mut rules = vec![None; snapshot.sources[side].columns.len()];
    for pair in &snapshot.pairs {
        rules[pair.columns[side]].get_or_insert(pair.rule.sides()[side]);
    }
    rules
}

fn source_row<'a>(
    source: &'a Source,
    rules: &[Option<CellCompare>],
    at: usize,
    cells: &mut Vec<SheetCell<'a>>,
) {
    let row = &source.alone.as_ref().expect("one-sided rows were kept")[at];
    cells.extend(
        row.cells
            .iter()
            .zip(&source.kinds)
            .zip(rules)
            .map(|((text, &kind), &rule)| match rule {
                Some(rule) => typed(text, rule, false),
                None => SheetCell {
                    text: Cow::Borrowed(text),
                    kind: CellKind::of(kind),
                    changed: false,
                },
            }),
    );
}

fn typed(text: &str, rule: CellCompare, changed: bool) -> SheetCell<'_> {
    let mut cell = SheetCell {
        changed,
        ..SheetCell::text(text)
    };
    match rule {
        CellCompare::Number(format) if text.len() <= MAX_CELL => {
            let unsigned = text.strip_prefix('-').unwrap_or(text);
            let decimal = separator(format.decimal());
            // Keep leading zero codes and negative zero in their authored form.
            if !unsigned.starts_with('0') || unsigned == "0" || unsigned[1..].starts_with(decimal) {
                if let Some(number) = ExactNumber::parse(format, text) {
                    let normalized = number_text(&number);
                    if is_number(&normalized) && !(normalized == "0" && text.starts_with('-')) {
                        cell.text = Cow::Owned(normalized);
                        cell.kind = CellKind::Number;
                    }
                }
            }
        }
        CellCompare::Date(pattern) => {
            if let Some(date) = Pattern::token(pattern.as_str())
                .ok()
                .and_then(|p| p.parse(text))
            {
                let canonical = date.to_string();
                if day_number(&canonical).is_some() {
                    cell.text = Cow::Owned(canonical);
                    cell.kind = CellKind::Date;
                }
            }
        }
        _ => {}
    }
    cell
}

fn summary_rows(
    snapshot: &ComparisonSnapshot,
    summary: &CompareSummary,
    view: &ComparisonWorkbook<'_>,
    names: [&str; 2],
) -> Vec<(String, SheetCell<'static>)> {
    let say = |en, vi| view.language.say(en, vi);
    let [a, b] = view.names;
    let mut rows = vec![
        (
            say("First source", "Nguồn thứ nhất").into(),
            SheetCell::text(a.to_owned()),
        ),
        (
            say("Second source", "Nguồn thứ hai").into(),
            SheetCell::text(b.to_owned()),
        ),
        (
            say("Run started (UTC)", "Bắt đầu lượt chạy (UTC)").into(),
            SheetCell::text(timestamp(view.started)),
        ),
    ];
    let only = say("Only in", "Chỉ có ở");
    for (name, count) in [
        (say("Same", "Giống nhau").into(), summary.same),
        (say("Different", "Khác nhau").into(), summary.different),
        (format!("{only} {}", names[0]), summary.only_left),
        (format!("{only} {}", names[1]), summary.only_right),
    ] {
        rows.push((
            name,
            SheetCell {
                text: Cow::Owned(count.to_string()),
                kind: CellKind::Number,
                changed: false,
            },
        ));
    }
    let display = |pair: &ColumnPair| {
        let [left, right] = pair.columns;
        format!(
            "{} ↔ {}",
            snapshot.sources[0].columns[left], snapshot.sources[1].columns[right]
        )
    };
    for (i, pair) in snapshot.pairs.iter().enumerate() {
        let kind = if i < snapshot.keys {
            say("Key", "Khóa")
        } else {
            say("Compared column", "Cột được so sánh")
        };
        rows.push((
            format!("{kind} · {}", display(pair)),
            SheetCell::text(rule_text(view.language, pair.rule)),
        ));
    }
    for (side, source) in snapshot.sources.iter().enumerate() {
        let description = say("Columns not compared", "Cột không được so sánh");
        let label = format!("{description} ({})", names[side]);
        let rules = source_rules(snapshot, side);
        let mut unused = source
            .columns
            .iter()
            .zip(&rules)
            .filter(|(_, rule)| rule.is_none())
            .peekable();
        if unused.peek().is_none() {
            rows.push((label, SheetCell::text(say("None", "Không có"))));
        } else {
            rows.extend(unused.map(|(column, _)| (label.clone(), SheetCell::text(column.clone()))));
        }
    }
    rows
}

fn rule_text(lang: WorkbookLanguage, rule: JoinCompare) -> String {
    let say = |en, vi| lang.say(en, vi);
    match rule {
        JoinCompare::Text {
            ignore_case,
            ignore_spaces,
        } => {
            let case = if ignore_case {
                say("ignore case", "bỏ qua hoa thường")
            } else {
                say("match case", "phân biệt hoa thường")
            };
            let space = if ignore_spaces {
                say("ignore extra spaces", "bỏ qua khoảng trắng thừa")
            } else {
                say("match spaces", "giữ nguyên khoảng trắng")
            };
            format!("{} · {case} · {space}", say("Text", "Văn bản"))
        }
        JoinCompare::Number { left, right } => {
            let decimal = say("decimal", "thập phân");
            let group = say("grouping", "phân nhóm");
            let [left, right] = [left, right].map(|f| {
                let grouping = f.group().map_or(say("none", "không"), separator);
                format!("{decimal} {} · {group} {grouping}", separator(f.decimal()))
            });
            format!("{} · A: {left} · B: {right}", say("Number", "Số"))
        }
        JoinCompare::Date { left, right } => format!(
            "{} · A: {} · B: {}",
            say("Date", "Ngày"),
            left.as_str(),
            right.as_str()
        ),
    }
}

fn separator(separator: Separator) -> &'static str {
    match separator {
        Separator::Dot => ".",
        Separator::Comma => ",",
    }
}

fn timestamp(time: SystemTime) -> String {
    let (seconds, millis) = match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => (elapsed.as_secs() as i64, elapsed.subsec_millis()),
        Err(before) => {
            let before = before.duration();
            let millis = before.subsec_millis();
            (
                -(before.as_secs() as i64) - i64::from(millis != 0),
                (1000 - millis) % 1000,
            )
        }
    };
    let epoch = Date::new(1970, 1, 1).expect("valid date");
    let Some(date) = epoch.checked_add_days(seconds.div_euclid(86_400)) else {
        return format!("{seconds}.{millis:03} s UTC (Unix)");
    };
    let day = seconds.rem_euclid(86_400);
    format!(
        "{date}T{:02}:{:02}:{:02}.{millis:03}Z",
        day / 3600,
        day / 60 % 60,
        day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::workflow::typed_table::{DatePattern, NumberFormat};

    #[test]
    fn localized_numbers_dates_and_codes_keep_their_precision() {
        let vi = NumberFormat::new(Separator::Comma, Some(Separator::Dot)).unwrap();
        let number = CellCompare::Number(vi);
        for (source, value, kind) in [
            ("1.234,50", "1234.5", CellKind::Number),
            (
                "1.234,500000000000001",
                "1.234,500000000000001",
                CellKind::Text,
            ),
            ("0001", "0001", CellKind::Text),
            ("-0,0", "-0,0", CellKind::Text),
            ("=1+2", "=1+2", CellKind::Text),
        ] {
            let cell = typed(source, number, true);
            assert_eq!(
                (cell.text.as_ref(), cell.kind, cell.changed),
                (value, kind, true)
            );
        }
        let a = ExactNumber::parse(vi, "1.234,500000000000001").unwrap();
        let b = ExactNumber::parse(NumberFormat::PLAIN, "1234.500000000000002").unwrap();
        assert_eq!(difference(&a, &b), "0.000000000000001");

        let date = CellCompare::Date(DatePattern::new("dd/MM/yyyy").unwrap());
        let recent = typed("31/12/2026", date, false);
        assert_eq!(
            (recent.text.as_ref(), recent.kind),
            ("2026-12-31", CellKind::Date)
        );
        let early = typed("01/01/0001", date, false);
        assert_eq!(
            (early.text.as_ref(), early.kind),
            ("01/01/0001", CellKind::Text)
        );
    }
}
