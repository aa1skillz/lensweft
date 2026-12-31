//! Projection of the exact result and its run-owned comparison snapshot.
use super::sheet::{
    day_number, group_name, is_number, write_sheets, CellFormat, ReadRow, Sheet, SheetCell,
    MAX_CELL,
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
        typed_table::{CellCompare, ExactNumber, NumberFormat, Separator},
    },
    Date,
};
use std::{
    borrow::Cow,
    collections::HashSet,
    io::{self, Seek, Write},
    path::Path,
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
    pub utc_offset_seconds: Option<i32>,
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
    let title = format!("{} · {a} ↔ {b}", say("Comparison", "So sánh"));
    let summary_header = [
        if status.is_empty() {
            title
        } else {
            format!("{status} · {title}")
        },
        say("Value", "Giá trị").to_owned(),
    ];
    let different_sheet = say("Differences", "Khác biệt");
    let mut links = Vec::new();
    if !different.is_empty() {
        links.push((3, different_sheet));
    }
    for (side, name) in [one.as_str(), two.as_str()].into_iter().enumerate() {
        if alone[side].is_some_and(|rows| !rows.is_empty()) {
            links.push((4 + side, name));
        }
    }
    let short_names = source_labels(view.names);
    let summary_rows = summary_rows(
        snapshot,
        summary,
        &view,
        [&names[0], &names[1]],
        &short_names,
    )?;
    let describe: &ReadRow<'_> = &|at, cells| {
        let (label, cell) = &summary_rows[at];
        cells.push(SheetCell::text(label.as_str()));
        cells.push(SheetCell {
            text: Cow::Borrowed(cell.text.as_ref()),
            kind: cell.kind,
            changed: false,
            format: cell.format,
        });
    };
    let mut sheets = vec![Sheet {
        name: say("Summary", "Tổng quan"),
        header: &summary_header,
        rows: summary_rows.len(),
        links: &links,
        read: describe,
    }];

    let values = &snapshot.pairs[snapshot.keys..];
    let header = difference_headers(
        &table.columns[..snapshot.keys],
        values,
        &names,
        &short_names,
    );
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
                    format: CellFormat::Signed,
                });
            }
        }
    };
    if !different.is_empty() {
        sheets.push(Sheet {
            name: different_sheet,
            header: &header,
            rows: different.len(),
            links: &[],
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
                links: &[],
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
                    format: CellFormat::Plain,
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

fn source_labels(names: [&str; 2]) -> [String; 2] {
    let mut labels = names.map(|name| {
        let stem = Path::new(name).file_stem().and_then(|value| value.to_str());
        stem.unwrap_or(name).chars().take(80).collect::<String>()
    });
    if labels[0].to_lowercase() == labels[1].to_lowercase() {
        for (at, label) in labels.iter_mut().enumerate() {
            label.push_str(if at == 0 { " (1)" } else { " (2)" });
        }
    }
    labels
}

fn difference_headers(
    keys: &[String],
    values: &[ColumnPair],
    names: &[Cow<'_, str>; 2],
    [first, second]: &[String; 2],
) -> Vec<String> {
    let pairs: Vec<_> = values
        .iter()
        .map(|pair| {
            names
                .each_ref()
                .map(|name| format!("{} ({name})", pair.label))
        })
        .collect();
    let mut used: HashSet<_> = keys
        .iter()
        .chain(pairs.iter().flatten())
        .map(|header| header.to_lowercase())
        .collect();
    let mut header = keys.to_vec();
    for (pair, columns) in values.iter().zip(pairs) {
        header.extend(columns);
        if matches!(pair.rule, JoinCompare::Number { .. }) {
            let base = format!("{}: {second} − {first}", pair.label);
            let mut title = base.clone();
            let mut suffix = 2;
            while !used.insert(title.to_lowercase()) {
                title = format!("{base} ({suffix})");
                suffix += 1;
            }
            header.push(title);
        }
    }
    header
}

fn summary_rows(
    snapshot: &ComparisonSnapshot,
    summary: &CompareSummary,
    view: &ComparisonWorkbook<'_>,
    names: [&str; 2],
    short_names: &[String; 2],
) -> Result<Vec<(String, SheetCell<'static>)>, SheetError> {
    let say = |en, vi| view.language.say(en, vi);
    let [a, b] = view.names;
    let mut rows = Vec::new();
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
                format: CellFormat::Plain,
            },
        ));
    }
    let (zone, timestamp) =
        localized_timestamp(view.started, view.utc_offset_seconds, view.language);
    rows.extend([
        (
            say("First source", "Nguồn thứ nhất").into(),
            SheetCell::text(a.to_owned()),
        ),
        (
            say("Second source", "Nguồn thứ hai").into(),
            SheetCell::text(b.to_owned()),
        ),
        (
            format!("{} ({zone})", say("Run started", "Bắt đầu lượt chạy")),
            timestamp,
        ),
    ]);
    let display = |pair: &ColumnPair| {
        let [left, right] = pair.columns;
        let a = &snapshot.sources[0].columns[left];
        let b = &snapshot.sources[1].columns[right];
        if a == b {
            a.clone()
        } else {
            format!("{a} ↔ {b}")
        }
    };
    for (i, pair) in snapshot.pairs.iter().enumerate() {
        let kind = if i < snapshot.keys {
            say("Key", "Khóa")
        } else {
            say("Compared column", "Cột được so sánh")
        };
        rows.push((
            format!("{kind} · {}", display(pair)),
            SheetCell::text(rule_text(view.language, pair.rule, short_names)),
        ));
    }
    for unread in summary.unread.iter().filter(|unread| unread.count != 0) {
        let name = names.get(unread.side).ok_or(SheetError::Comparison)?;
        let column = &unread.column;
        let label = match view.language {
            WorkbookLanguage::English => {
                format!("Values that could not be read in {column} ({name})")
            }
            WorkbookLanguage::Vietnamese => {
                format!("Giá trị không đọc được ở cột {column} ({name})")
            }
        };
        let reading = match unread.compare {
            CellCompare::Number(format) => {
                let kind = say("Number", "Số");
                let marks = number_marks(format, view.language);
                if marks.is_empty() {
                    kind.to_owned()
                } else {
                    format!("{kind} ({})", marks.join(say(" and ", " và ")))
                }
            }
            CellCompare::Date(pattern) => {
                format!("{} ({})", say("Date", "Ngày"), pattern.as_str())
            }
            CellCompare::Text { .. } => say("Text", "Văn bản").to_owned(),
        };
        rows.push((
            format!("{label} · {reading}"),
            SheetCell {
                text: Cow::Owned(unread.count.to_string()),
                kind: CellKind::Number,
                changed: false,
                format: CellFormat::Plain,
            },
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
    Ok(rows)
}

fn rule_text(lang: WorkbookLanguage, rule: JoinCompare, names: &[String; 2]) -> String {
    let say = |en, vi| lang.say(en, vi);
    let describe = |kind, notes: Vec<String>| {
        if notes.is_empty() {
            kind
        } else {
            format!("{kind} ({})", notes.join("; "))
        }
    };
    match rule {
        JoinCompare::Text {
            ignore_case,
            ignore_spaces,
            normalize_nfc,
            ignore_leading_zeros,
        } => {
            let mut label = say("Text", "Văn bản").to_owned();
            if ignore_case {
                label.push_str(say(", case ignored", ", bỏ qua hoa thường"));
            }
            if ignore_spaces {
                label.push_str(say(", spaces ignored", ", bỏ qua khoảng trắng thừa"));
            }
            if normalize_nfc {
                label.push_str(say(", Unicode normalized", ", chuẩn hóa Unicode"));
            }
            if ignore_leading_zeros {
                label.push_str(say(", leading zeros ignored", ", bỏ qua số 0 ở đầu"));
            }
            label
        }
        JoinCompare::Number { left, right } => {
            let mut notes = Vec::new();
            for (name, format) in names.iter().zip([left, right]) {
                let punctuation = number_marks(format, lang);
                if !punctuation.is_empty() {
                    notes.push(format!(
                        "{name} {} {}",
                        say("uses", "dùng"),
                        punctuation.join(say(" and ", " và "))
                    ));
                }
            }
            describe(say("Number", "Số").to_owned(), notes)
        }
        JoinCompare::Date { left, right } => {
            let notes = names
                .iter()
                .zip([left, right])
                .filter(|(_, pattern)| pattern.as_str() != "yyyy-MM-dd")
                .map(|(name, pattern)| {
                    format!("{name} {} {}", say("uses", "dùng"), pattern.as_str())
                })
                .collect();
            describe(say("Date", "Ngày").to_owned(), notes)
        }
    }
}

fn number_marks(format: NumberFormat, lang: WorkbookLanguage) -> Vec<&'static str> {
    let mut marks = Vec::new();
    if format.decimal() == Separator::Comma {
        marks.push(lang.say("a decimal comma", "dấu phẩy thập phân"));
    }
    if let Some(group) = format.group() {
        marks.push(match group {
            Separator::Dot => lang.say("dots between digit groups", "dấu chấm phân nhóm chữ số"),
            Separator::Comma => {
                lang.say("commas between digit groups", "dấu phẩy phân nhóm chữ số")
            }
        });
    }
    marks
}

fn separator(separator: Separator) -> &'static str {
    match separator {
        Separator::Dot => ".",
        Separator::Comma => ",",
    }
}

fn localized_timestamp(
    time: SystemTime,
    offset: Option<i32>,
    language: WorkbookLanguage,
) -> (String, SheetCell<'static>) {
    let (seconds, millis) = match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => (i128::from(elapsed.as_secs()), elapsed.subsec_millis()),
        Err(before) => {
            let before = before.duration();
            let millis = before.subsec_millis();
            (
                -i128::from(before.as_secs()) - i128::from(millis != 0),
                (1000 - millis) % 1000,
            )
        }
    };
    let zone = offset.map_or_else(
        || {
            language
                .say(
                    "UTC, local zone unavailable",
                    "UTC, không xác định được múi giờ địa phương",
                )
                .to_owned()
        },
        |offset| {
            let sign = if offset < 0 { '-' } else { '+' };
            let magnitude = offset.unsigned_abs();
            let mut label = format!(
                "UTC{sign}{:02}:{:02}",
                magnitude / 3600,
                magnitude / 60 % 60
            );
            if !magnitude.is_multiple_of(60) {
                label.push_str(&format!(":{:02}", magnitude % 60));
            }
            label
        },
    );
    let seconds = seconds + i128::from(offset.unwrap_or(0));
    let epoch = Date::new(1970, 1, 1).expect("valid date");
    let days = seconds.div_euclid(86_400);
    let day = i64::try_from(days)
        .ok()
        .and_then(|days| epoch.checked_add_days(days));
    let local_seconds = seconds.rem_euclid(86_400);
    let timestamp = match day {
        Some(day) => match day_number(&day.to_string()) {
            Some(serial) => {
                // Eight decimal places keep the full displayed time within Excel's precision.
                let fraction =
                    ((local_seconds * 1000 + i128::from(millis)) * 100_000 + 43_200) / 86_400;
                SheetCell {
                    text: Cow::Owned(format!("{serial}.{fraction:08}")),
                    kind: CellKind::Number,
                    changed: false,
                    format: CellFormat::DateTime,
                }
            }
            None => SheetCell::text(format!(
                "{day} {:02}:{:02}:{:02}.{millis:03}",
                local_seconds / 3600,
                local_seconds / 60 % 60,
                local_seconds % 60
            )),
        },
        None => SheetCell::text(format!("{seconds}.{millis:03} s")),
    };
    (zone, timestamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::workflow::typed_table::DatePattern;

    #[test]
    fn workbook_labels_use_source_stems_and_only_describe_non_default_rules() {
        use WorkbookLanguage::{English, Vietnamese};
        let names = source_labels(["Hóa đơn.csv", "Sổ cái.xlsx"]);
        assert_eq!(names, ["Hóa đơn", "Sổ cái"]);
        assert_eq!(source_labels(["sổ.csv", "SỔ.xlsx"]), ["sổ (1)", "SỔ (2)"]);
        let text = JoinCompare::Text {
            ignore_case: false,
            ignore_spaces: true,
            normalize_nfc: false,
            ignore_leading_zeros: false,
        };
        assert_eq!(rule_text(English, text, &names), "Text, spaces ignored");
        assert_eq!(
            rule_text(Vietnamese, text, &names),
            "Văn bản, bỏ qua khoảng trắng thừa"
        );
        let number = JoinCompare::Number {
            left: NumberFormat::PLAIN,
            right: NumberFormat::new(Separator::Comma, None).unwrap(),
        };
        assert_eq!(
            rule_text(English, number, &names),
            "Number (Sổ cái uses a decimal comma)"
        );
        assert_eq!(
            rule_text(Vietnamese, number, &names),
            "Số (Sổ cái dùng dấu phẩy thập phân)"
        );
        let (zone, time) = localized_timestamp(UNIX_EPOCH, Some(-5 * 3600 - 30 * 60), English);
        assert_eq!(zone, "UTC-05:30");
        assert_eq!(time.text, "25568.77083333");
    }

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
