//! Advice about a pair of in-memory tables, shared by Compare and file intake.
//! Run on a worker. Names are evidence from the snapshots, never column IDs.
use super::*;
use crate::studio::results_compare::Strands;
use lensweft_editor::workflow::typed_join::{JoinCompare, MAX_COMPARE_VALUES};
use lensweft_runtime::{
    csv::DataTable,
    runtime_v1::{
        RunReport, Terminal, Value,
        suggest::{self, ColumnMatches, Pair, Reason, RuleEffect},
    },
};
use std::sync::atomic::AtomicBool;

pub(in crate::studio) type Choice = ([String; 2], JoinCompare);

pub(in crate::studio) const EXACT: JoinCompare = JoinCompare::Text {
    ignore_case: false,
    ignore_spaces: false,
    normalize_nfc: false,
    ignore_leading_zeros: false,
};

pub(in crate::studio) fn rule_words(rule: JoinCompare, locale: Locale) -> String {
    let label = |en, vi| locale.label(Msg::Source(en, vi));
    match rule {
        JoinCompare::Number { .. } => label("Number", "Số").into(),
        JoinCompare::Date { .. } => label("Date", "Ngày").into(),
        JoinCompare::Text {
            ignore_case,
            ignore_spaces,
            normalize_nfc,
            ignore_leading_zeros,
        } => {
            let words = [
                (ignore_case, label("Fold case", "Gộp hoa thường")),
                (ignore_spaces, label("Trim", "Gọn khoảng trắng")),
                (normalize_nfc, "NFC"),
                (
                    ignore_leading_zeros,
                    label("Ignore leading zeros", "Bỏ số 0 đầu"),
                ),
            ]
            .into_iter()
            .filter_map(|(enabled, label)| enabled.then_some(label))
            .collect::<Vec<_>>();
            if words.is_empty() {
                label("Exact text", "Văn bản chính xác").into()
            } else {
                words.join(" · ")
            }
        }
    }
}

/// The same behind the name of a column: "Amount as numbers".
pub(in crate::studio) fn reads_words(rule: JoinCompare, locale: Locale) -> String {
    match rule {
        JoinCompare::Number { .. } => locale.label(Msg::Source("as numbers", "theo số")).into(),
        JoinCompare::Date { .. } => locale.label(Msg::Source("as dates", "theo ngày")).into(),
        JoinCompare::Text { .. } => {
            let words = rule_words(rule, locale);
            let mut letters = words.chars();
            let first = letters.next().into_iter().flat_map(char::to_lowercase);
            first.chain(letters).collect()
        }
    }
}

#[derive(Default)]
pub(in crate::studio) struct ColumnCoverage {
    pub key: Vec<usize>,
    pub compared: Vec<usize>,
    pub omitted: Vec<usize>,
}

/// Partition the source columns using the resolved endpoints of the spec.
pub(in crate::studio) fn coverage(
    widths: [usize; 2],
    keys: &[Pair],
    values: &[Pair],
) -> [ColumnCoverage; 2] {
    [0, 1].map(|side| {
        let mut out = ColumnCoverage::default();
        for at in 0..widths[side] {
            if keys.iter().any(|pair| pair[side] == at) {
                out.key.push(at);
            } else if values.iter().any(|pair| pair[side] == at) {
                out.compared.push(at);
            } else {
                out.omitted.push(at);
            }
        }
        out
    })
}

pub(in crate::studio) fn resolve_names(columns: [&[&str]; 2], names: &[String; 2]) -> Option<Pair> {
    let find = |side: usize| {
        let mut matches = columns[side]
            .iter()
            .enumerate()
            .filter(|(_, name)| **name == names[side]);
        let (at, _) = matches.next()?;
        matches.next().is_none().then_some(at)
    };
    Some([find(0)?, find(1)?])
}

pub(in crate::studio) fn omitted_words(
    columns: [&[&str]; 2],
    coverage: &[ColumnCoverage; 2],
    locale: Locale,
) -> [String; 2] {
    [0, 1].map(|side| {
        let omitted = &coverage[side].omitted;
        let names = omitted
            .iter()
            .map(|&at| run_results::readable(columns[side][at]))
            .collect::<Vec<_>>()
            .join(", ");
        let label = match (locale, side) {
            (Locale::En, 0) => "Left out of the first table",
            (Locale::En, _) => "Left out of the second table",
            (Locale::Vi, 0) => "Bỏ qua trong bảng đầu",
            (Locale::Vi, _) => "Bỏ qua trong bảng thứ hai",
        };
        let number = locale.quantity(omitted.len());
        if names.is_empty() {
            format!("{label} ({number})")
        } else {
            format!("{label} ({number}) · {names}")
        }
    })
}

#[derive(Default)]
pub(super) struct Current {
    pub keys: Vec<Choice>,
    pub values: Vec<Choice>,
}

pub(super) struct Omissions {
    pub(super) detail: [String; 2],
    pub(super) columns: [Vec<String>; 2],
}

pub(super) fn preview_omissions(
    tables: [&DataTable; 2],
    current: &Current,
    locale: Locale,
) -> (Omissions, bool) {
    let columns = tables.map(|table| {
        table
            .columns()
            .map(|column| column.name)
            .collect::<Vec<_>>()
    });
    let columns = columns.each_ref().map(Vec::as_slice);
    let resolve = |choices: &[Choice]| {
        choices
            .iter()
            .filter_map(|(names, _)| resolve_names(columns, names))
            .collect::<Vec<_>>()
    };
    let part = coverage(
        columns.map(|names| names.len()),
        &resolve(&current.keys),
        &resolve(&current.values),
    );
    let shared = ColumnMatches::new(columns);
    let too_many = shared.named_pairs().count() > 1 + MAX_COMPARE_VALUES
        && shared
            .named_pairs()
            .any(|pair| (0..2).all(|side| part[side].omitted.contains(&pair[side])));
    let detail = omitted_words(columns, &part, locale);
    let columns = std::array::from_fn(|side| {
        part[side]
            .omitted
            .iter()
            .map(|&at| run_results::readable(columns[side][at]))
            .collect()
    });
    (Omissions { detail, columns }, too_many)
}

/// Keep raw column names for resolving against the live authoring lease.
/// Only the line, rule label and info are intended for display.
pub(in crate::studio) struct Advice {
    pub line: String,
    pub percentage: Option<usize>,
    pub after: Option<String>,
    pub keys: Vec<Choice>,
    pub rule: Option<(String, Vec<Choice>)>,
    pub rule_base: Vec<Choice>,
    pub info: Option<String>,
    pub values: Vec<Choice>,
}

/// Which rows find each other by a key, for the eye.
#[derive(Clone)]
pub(in crate::studio) struct Cloth {
    pub strands: Strands,
    pub matched: usize,
    pub rows: [usize; 2],
    /// Not only the first rows of long tables.
    pub whole: bool,
    /// Keys that occur more than once. Compare refuses those.
    pub duplicates: [usize; 2],
}

pub(in crate::studio) fn cloth(
    tables: [&DataTable; 2],
    keys: &[Choice],
    cancel: &AtomicBool,
) -> Option<Cloth> {
    let columns = tables.map(|t| t.columns().map(|c| c.name).collect::<Vec<_>>());
    let columns = columns.each_ref().map(Vec::as_slice);
    let pairs = { keys.iter() }
        .map(|(names, rule)| Some((resolve_names(columns, names)?, *rule)))
        .collect::<Option<Vec<_>>>()?;
    let found = suggest::partners(tables, &pairs, cancel)?;
    Some(Cloth {
        strands: Strands::Partners(found.partners.into()),
        matched: found.matched,
        rows: found.rows,
        whole: found.rows == tables.map(|t| t.rows().len()),
        duplicates: found.duplicates,
    })
}

pub(in crate::studio) fn suggest(
    tables: [&DataTable; 2],
    locale: Locale,
    cancel: &AtomicBool,
    first: impl FnOnce(&str),
) -> Option<Advice> {
    describe(
        tables,
        tables.map(|t| t.rows().len()),
        &Current::default(),
        locale,
        cancel,
        first,
    )
}

pub(super) fn with_current_rules(
    tables: [&DataTable; 2],
    current: &Current,
    locale: Locale,
    cancel: &AtomicBool,
) -> Option<Advice> {
    describe(
        tables,
        tables.map(|t| t.rows().len()),
        current,
        locale,
        cancel,
        |_| {},
    )
}

fn text_rule_words(reason: Reason, locale: Locale) -> &'static str {
    locale.label(match reason {
        Reason::Case => Msg::Source("Ignore case", "Không phân biệt hoa thường"),
        Reason::Spaces => Msg::Source("Ignore spaces", "Bỏ qua khoảng trắng"),
        Reason::Unicode => Msg::Source("Normalize Unicode (NFC)", "Chuẩn hóa Unicode (NFC)"),
        Reason::LeadingZeros => Msg::Source("Ignore leading zeros", "Bỏ số 0 ở đầu"),
    })
}

/// For a finished run, prefer full outputs. Intermediate tables may only
/// retain a prefix. Never treat clipped text or a reused variable as a key.
pub(super) fn finished(
    report: &RunReport,
    sources: [&Id; 2],
    current: &Current,
    locale: Locale,
    cancel: &AtomicBool,
) -> Option<Advice> {
    if report.terminal != Terminal::Succeeded {
        return None;
    }
    let mut samples = [None, None];
    let mut total = [0; 2];
    for (s, id) in sources.iter().enumerate() {
        let writer = results::current_table(report, id)?;
        if run_results::shared_table(&report.tables, id) {
            return None;
        }
        total[s] = writer.rows;
        if !report.outputs.iter().any(|(output, _)| output == *id) {
            samples[s] = Some(suggest::retained_sample(
                report.first_rows.get(&writer.node, id)?,
            )?);
        }
    }
    let [Some(left), Some(right)] = [0, 1].map(|s| {
        samples[s].as_ref().or_else(|| {
            report.outputs.iter().find_map(|(id, v)| match v {
                Value::Table(t) if id == sources[s] => Some(t),
                _ => None,
            })
        })
    }) else {
        return None;
    };
    describe([left, right], total, current, locale, cancel, |_| {})
}

fn describe(
    tables: [&DataTable; 2],
    total: [usize; 2],
    current: &Current,
    locale: Locale,
    cancel: &AtomicBool,
    first: impl FnOnce(&str),
) -> Option<Advice> {
    let columns = tables.map(|t| t.columns().map(|c| c.name).collect::<Vec<_>>());
    let columns = columns.each_ref().map(Vec::as_slice);
    let resolved = |choices: &[Choice]| {
        choices
            .iter()
            .map(|(names, rule)| Some((resolve_names(columns, names)?, *rule)))
            .collect::<Option<Vec<_>>>()
    };
    let current_keys = resolved(&current.keys).filter(|pairs| !pairs.is_empty());
    let used = current_keys.as_ref().map(|keys| {
        keys.iter()
            .chain(&resolved(&current.values).unwrap_or_default())
            .map(|(pair, _)| *pair)
            .collect::<Vec<_>>()
    });
    let complete = tables.map(|table| table.rows().len()) == total;
    let en = locale == Locale::En;
    let count = |n| locale.quantity(n);
    let scope = |[a, b]: [usize; 2]| match (a < total[0], b < total[1]) {
        (false, false) => String::new(),
        (true, true) if a != b => {
            if en {
                format!(" (first {} and {} rows)", count(a), count(b))
            } else {
                format!(" ({} và {} hàng đầu)", count(a), count(b))
            }
        }
        (l, r) => {
            let n = count(if l { a } else { b });
            match (en, l, r) {
                (true, true, true) => format!(" (in the first {n} rows of each table)"),
                (true, true, _) => format!(" (first {n} rows of the first table)"),
                (true, _, _) => format!(" (first {n} rows of the second table)"),
                (false, true, true) => format!(" ({n} hàng đầu mỗi bảng)"),
                (false, true, _) => format!(" ({n} hàng đầu bảng thứ nhất)"),
                _ => format!(" ({n} hàng đầu bảng thứ hai)"),
            }
        }
    };
    let names = |p: Pair| [0, 1].map(|s| columns[s][p[s]].to_owned());
    let display = |s: &str| {
        let mut text: String = s.chars().take(40).collect();
        if text.len() != s.len() {
            text.push('…');
        }
        run_results::readable(&text)
    };
    let title = |pairs: &[Pair]| {
        pairs
            .iter()
            .map(|&p| {
                let [l, r] = names(p);
                if l == r {
                    display(&l)
                } else {
                    format!("{} = {}", display(&l), display(&r))
                }
            })
            .collect::<Vec<_>>()
            .join(" + ")
    };
    let match_line = |title: &str, matched, checked, scope: &str| {
        if en {
            format!("Match by {title}: {matched} of {checked} rows match{scope}")
        } else {
            format!("Ghép theo {title}: {matched}/{checked} hàng khớp{scope}")
        }
    };
    let result = suggest::suggest_with_first(tables, used.as_deref(), cancel, |rows, key| {
        if let Some(best) = key.filter(|best| best.duplicates == [0, 0] && best.matched > 0) {
            first(&match_line(
                &title(&best.columns),
                count(best.matched),
                count(rows[0]),
                &scope(rows),
            ));
        }
    })
    .ok()?;
    let [a, _] = result.rows_checked;
    let scope = scope(result.rows_checked);
    let mut advice = Advice {
        line: if en {
            format!("No useful key found{scope}.")
        } else {
            format!("Không tìm thấy cột ghép phù hợp{scope}.")
        },
        percentage: None,
        after: None,
        keys: vec![],
        rule: None,
        rule_base: vec![],
        info: None,
        values: result
            .values
            .into_iter()
            .map(|(pair, rule)| (names(pair), if complete { rule } else { EXACT }))
            .collect(),
    };
    let best = result.keys.first();
    let best_columns = best.map_or(&[][..], |best| best.columns.as_slice());
    let title = title(best_columns);
    let keys = best_columns.iter().map(|&p| (p, EXACT)).collect::<Vec<_>>();
    if best.is_some_and(|best| best.duplicates == [0, 0] && best.matched > 0) {
        advice.keys = keys.iter().map(|&(p, rule)| (names(p), rule)).collect();
    }
    if complete {
        let base = current_keys.as_deref().unwrap_or(&keys);
        let mut verified: Option<(usize, usize, usize, Reason, JoinCompare)> = None;
        for (at, &(columns, rule)) in base.iter().enumerate() {
            for reason in Reason::TEXT_RULES {
                let Some(changed) = reason.add_to(rule) else {
                    continue;
                };
                if base == keys
                    && reason != Reason::LeadingZeros
                    && !result.hints.iter().any(|h| {
                        h.columns == columns
                            && h.reason == reason
                            && h.lost == 0
                            && h.duplicates == [0, 0]
                    })
                {
                    continue;
                }
                match suggest::rule_effect(tables, base, at, reason, cancel) {
                    Some(RuleEffect::Gain { before, after }) => {
                        if verified
                            .as_ref()
                            .is_none_or(|&(gain, ..)| after - before > gain)
                        {
                            verified = Some((after - before, after, at, reason, changed));
                        }
                    }
                    Some(RuleEffect::Collision(collision)) if advice.info.is_none() => {
                        let side = collision.side;
                        let rows = collision.duplicate_rows(tables, columns);
                        let values = run_results::duplicate_keys(&rows, locale);
                        let action = text_rule_words(reason, locale);
                        let table = match (locale, side) {
                            (Locale::En, 0) => "the first table",
                            (Locale::En, _) => "the second table",
                            (Locale::Vi, 0) => "bảng đầu",
                            (Locale::Vi, _) => "bảng thứ hai",
                        };
                        advice.info = Some(if en {
                            format!("{action} would give the same key in {table} for {values}.")
                        } else {
                            format!("{action} sẽ làm trùng khóa trong {table} với {values}.")
                        });
                    }
                    _ => {}
                }
            }
        }
        if let Some((gain, after, at, reason, changed)) = verified {
            let more = count(gain);
            let action = text_rule_words(reason, locale);
            advice.rule_base = base.iter().map(|&(p, rule)| (names(p), rule)).collect();
            let mut choices = advice.rule_base.clone();
            choices[at].1 = changed;
            advice.rule = Some((
                if en {
                    format!("{action} · {more} more")
                } else {
                    format!("{action} · thêm {more} hàng")
                },
                choices,
            ));
            if base == keys {
                let n = count(after);
                let checked = count(total[0]);
                advice.after = Some(if en {
                    format!("Match by {title}: {n} of {checked} rows match")
                } else {
                    format!("Ghép theo {title}: {n}/{checked} hàng khớp")
                });
            }
        }
    }
    let Some(best) = best else {
        return Some(advice);
    };
    advice.percentage = (best.matched * 100).checked_div(a);
    let matched = count(best.matched);
    let checked = count(a);
    if advice.keys.is_empty() && advice.rule.is_none() {
        advice.line = if en {
            format!("No useful key found — best try: {title} ({matched} of {checked}){scope}.")
        } else {
            format!("Chưa có cột ghép phù hợp — gần nhất: {title} ({matched}/{checked}){scope}.")
        };
    } else {
        advice.line = match_line(&title, matched, checked, &scope);
    }
    Some(advice)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::result_export::tests::{read_table, run_fixture};
    use serde_json::json;

    mod workbook {
        include!("../../../crates/lensweft-runtime/tests/support/workbook.rs");
    }

    fn advice(a: &str, b: &str, locale: Locale) -> Advice {
        let [a, b] = [a, b].map(|text| read_table(text.as_bytes()));
        suggest([&a, &b], locale, &AtomicBool::new(false), |_| {}).unwrap()
    }

    #[test]
    fn match_suggest_checks_for_codes_beyond_the_value_sample() {
        let mut csv = String::from("ID,Padded,Plus,Space\n");
        for row in 0..256 {
            csv.push_str(&format!("row-{row},10,20,30\n"));
        }
        let left = format!("{csv}tail,0001,+20,3 0\n");
        let right = format!("{csv}tail,1,20,30\n");
        let found = advice(&left, &right, Locale::En);
        assert_eq!(found.values.len(), 3);
        assert!(
            found.values.iter().all(|(_, rule)| *rule == EXACT),
            "{:?}",
            found.values
        );
    }

    #[test]
    fn match_suggest_reserves_counterparts_by_normalized_name() {
        let left = "Debit-Amount,Credit\nA,X\nB,Y\n";
        let right = "Debit Amount,Credit\nX,A\nY,B\n";
        let keys = advice(left, right, Locale::En);
        assert!(keys.keys.is_empty(), "{:?}", keys.keys);
        let found = advice(
            "ID,Debit-Amount,Credit\nA,10,90\nB,10,90\n",
            "ID,Debit Amount,Credit\nA,90,10\nB,90,10\n",
            Locale::En,
        );
        let names: Vec<_> = found.values.into_iter().map(|(names, _)| names).collect();
        assert_eq!(
            names,
            [["Debit-Amount", "Debit Amount"], ["Credit", "Credit"]]
        );
    }

    #[test]
    fn match_suggest_leaves_ambiguous_dates_and_numbers_as_text() {
        let found = advice(
            "ID,Day,Amount,Flag\nA,01/02/2026,\"1,234\",TRUE\nB,03/04/2026,\"2,345\",FALSE\n",
            "ID,Day,Amount,Flag\nA,2026-02-01,1234,true\nB,2026-04-03,2345,false\n",
            Locale::En,
        );
        assert_eq!(found.values.len(), 3);
        assert!(
            found.values.iter().all(|(_, rule)| *rule == EXACT),
            "{:?}",
            found.values
        );
        let left = read_table(b"ID,Day\nA,01/02/2026\nB,31/01/2026\n");
        let right = read_table(b"ID,Day\nA,2026-02-01\nB,2026-01-31\n");
        let cancel = AtomicBool::new(false);
        let full = suggest([&left, &right], Locale::En, &cancel, |_| {}).unwrap();
        assert!(matches!(full.values[0].1, JoinCompare::Date { .. }));
        let partial = describe(
            [&left, &right],
            [3, 2],
            &Current::default(),
            Locale::En,
            &cancel,
            |_| {},
        )
        .unwrap();
        assert!(matches!(partial.values[0].1, JoinCompare::Text { .. }));
    }

    #[test]
    fn match_suggest_truthful_rules_and_no_key() {
        let unrelated = advice("id\nX\nY\n", "id\nA\nB\n", Locale::En);
        assert!(unrelated.line.contains("No useful key"));
        assert!(unrelated.line.contains("id"));
        assert!(unrelated.keys.is_empty());
        let collision = advice("id\n001\n1\n002\n", "id\n1\n2\n", Locale::En);
        assert!(collision.rule.is_none());
        assert!(
            collision
                .info
                .unwrap()
                .contains("“001” (row 2) / “1” (row 3)")
        );
        let loss = advice("id\nA\n0001\n2.0\n", "id\nA\n1\n2\n", Locale::En);
        assert_eq!(loss.rule.unwrap().0, "Ignore leading zeros · 1 more");
        let unicode = advice("id\nế\n", "id\ne\u{302}\u{301}\n", Locale::Vi);
        assert!(unicode.rule.unwrap().0.contains("Chuẩn hóa Unicode (NFC)"));
        let space = advice("id\nA  B\nX\n", "id\nA B\nX\n", Locale::Vi);
        assert!(space.rule.unwrap().0.contains("khoảng trắng"));
    }

    #[test]
    fn match_suggest_leading_zeros_collision_shows_source_rows_and_long_key_difference() {
        for padding in [0, 105] {
            let first = "0".repeat(padding + 1);
            let second = format!("{first}0");
            let left = format!("id,notes\n{first},same\n{second},same\n,same\nBASE,same\n");
            let found = advice(&left, "id,notes\n0,same\n,same\nBASE,same\n", Locale::En);
            assert!(found.rule.is_none());
            let [first, second] = if padding == 0 {
                [first, second]
            } else {
                [50, 51].map(|len| format!("…{}", "0".repeat(len)))
            };
            assert_eq!(
                found.info.unwrap(),
                format!(
                    "Ignore leading zeros would give the same key in the first table for “{first}” (row 2) / “{second}” (row 3)."
                )
            );
        }
    }

    #[test]
    fn match_suggest_preview_omissions_follow_sheet_header_and_separator() {
        let read = |bytes: &[u8], action: &str, mut inputs: serde_json::Value| {
            inputs["path"] =
                json!({"kind":"literal","value":{"type":"FilePath","value":"fixture.csv"}});
            let wire = serde_json::to_vec(&json!({
                "schema_version":1,"workflow_id":"export","name":"Export","revision":1,
                "resources":[],"subflows":[],"layout":{"positions":{}},
                "variables":[{"id":"table","name":"Table","type":"DataTable","scope":"output"}],
                "body":[{"kind":"action","id":"reader","action":action,"version":1,
                         "inputs":inputs,"outputs":{"table":"table"}}]
            }))
            .unwrap();
            let mut report = run_fixture(bytes, &wire);
            assert_eq!(report.terminal, Terminal::Succeeded, "{inputs}");
            let (_, Value::Table(table)) = report.outputs.pop().unwrap() else {
                panic!("table output")
            };
            table
        };
        let literal = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
        let first = workbook::rows(&[
            &["ID", "Amount", "FirstHeader"],
            &["ID", "Amount", "NextHeader"],
            &["A", "10", "note"],
        ]);
        let second = workbook::rows(&[&["SheetOnly", "Amount", "ID"], &["note", "10", "A"]]);
        let book = workbook::xlsx(&[("First", &first), ("Second", &second)], &[]);
        let csv = b"ID;Amount;SeparatorOnly\nA;10;note\n";
        let left = read_table(b"ID,Amount\nA,10\n");
        let current = Current {
            keys: vec![(["ID".into(), "ID".into()], EXACT)],
            values: vec![(["Amount".into(), "Amount".into()], EXACT)],
        };
        let comma = read(csv, "csv.read", json!({"delimiter":literal(",")}));
        assert_eq!(
            preview_omissions([&left, &comma], &current, Locale::En)
                .0
                .detail,
            [
                "Left out of the first table (2) · ID, Amount",
                "Left out of the second table (1) · ID;Amount;SeparatorOnly",
            ]
        );
        for (right, omitted) in [
            (
                read(&book, "excel.read_file", json!({"sheet":literal("First")})),
                "FirstHeader",
            ),
            (
                read(&book, "excel.read_file", json!({"sheet":literal("Second")})),
                "SheetOnly",
            ),
            (
                read(
                    &book,
                    "excel.read_file",
                    json!({"sheet":literal("First"),"range":literal("A2:C3")}),
                ),
                "NextHeader",
            ),
            (
                read(csv, "csv.read", json!({"delimiter":literal(";")})),
                "SeparatorOnly",
            ),
        ] {
            let [first, second] = preview_omissions([&left, &right], &current, Locale::En)
                .0
                .detail;
            assert_eq!(first, "Left out of the first table (0)");
            assert_eq!(
                second,
                format!("Left out of the second table (1) · {omitted}")
            );
        }
    }

    #[test]
    fn match_suggest_adds_case_without_losing_the_existing_space_match() {
        let left = read_table(b"id\nA  B\nC\nX\n");
        let right = read_table(b"id\nA B\nc\nX\n");
        let spaces = JoinCompare::Text {
            ignore_case: false,
            ignore_spaces: true,
            normalize_nfc: false,
            ignore_leading_zeros: false,
        };
        let current = Current {
            keys: vec![(["id".into(), "id".into()], spaces)],
            values: vec![],
        };
        let adjust = |right| {
            with_current_rules(
                [&left, right],
                &current,
                Locale::En,
                &AtomicBool::new(false),
            )
            .unwrap()
        };
        let advice = adjust(&right);
        assert_eq!(advice.rule_base, current.keys);
        let (label, choices) = advice.rule.unwrap();
        assert_eq!(label, "Ignore case · 1 more");
        assert_eq!(
            choices[0].1,
            JoinCompare::Text {
                ignore_case: true,
                ignore_spaces: true,
                normalize_nfc: false,
                ignore_leading_zeros: false,
            }
        );

        let collision = read_table(b"id\nA B\na b\nc\nX\n");
        let advice = adjust(&collision);
        assert_ne!(
            advice.rule_base, current.keys,
            "adding case would merge two rows"
        );
    }

    #[test]
    fn match_suggest_finished_run_uses_current_spaces_rule() {
        use crate::studio::result_export::tests::read_report;

        let left = b"id\n 0001 \n";
        let right = b"id\n1\n";
        let mut report = read_report(left, vec![]);
        let mut second = read_report(right, vec![]);
        let first = Id::new("table").unwrap();
        let other = Id::new("other").unwrap();
        second.tables[0].output = other.clone();
        second.outputs[0].0 = other.clone();
        report.tables.append(&mut second.tables);
        report.outputs.append(&mut second.outputs);
        let current = Current {
            keys: vec![(
                ["id".into(), "id".into()],
                Reason::Spaces.add_to(EXACT).unwrap(),
            )],
            values: vec![],
        };
        let cancel = AtomicBool::new(false);
        let preview = with_current_rules(
            [&read_table(left), &read_table(right)],
            &current,
            Locale::En,
            &cancel,
        )
        .unwrap();
        let earlier = finished(&report, [&first, &other], &current, Locale::En, &cancel).unwrap();
        assert_eq!(
            preview.rule.as_ref().unwrap().0,
            "Ignore leading zeros · 1 more"
        );
        assert_eq!(earlier.rule, preview.rule);
    }

    #[test]
    fn match_suggest_finished_run_names_the_retained_prefix() {
        use crate::studio::result_export::tests::read_report;
        let id = Id::new("table").unwrap();
        let cancel = AtomicBool::new(false);
        let csv = format!(
            "id\n{}",
            (1..=60).map(|i| format!("{i}\n")).collect::<String>()
        );
        let mut report = read_report(csv.as_bytes(), vec![]);
        let line = |r: &RunReport| {
            finished(r, [&id, &id], &Current::default(), Locale::En, &cancel).map(|a| a.line)
        };
        assert!(line(&report).unwrap().contains("60 of 60"));
        report.outputs.clear();
        assert!(line(&report).unwrap().contains("first 50 rows"));
        let mut cut = read_report(format!("id\n{}\n", "x".repeat(110)).as_bytes(), vec![]);
        cut.outputs.clear();
        assert!(line(&cut).is_none());
    }

    #[test]
    fn match_suggest_offers_rules_only_when_all_rows_can_be_checked() {
        let left = read_table(b"id\nA\nB\nC\n");
        let right = read_table(b"id\nA\nB\nc\n");
        let cancel = AtomicBool::new(false);
        assert!(
            suggest([&left, &right], Locale::En, &cancel, |_| {})
                .unwrap()
                .rule
                .is_some()
        );
        let partial = describe(
            [&left, &right],
            [3, 4],
            &Current::default(),
            Locale::En,
            &cancel,
            |_| {},
        )
        .unwrap();
        assert!(partial.line.contains("first 3 rows"));
        assert!(partial.rule.is_none());
        assert!(partial.after.is_none());
    }

    #[test]
    fn match_suggest_coverage_and_disclosure_partition_generated_schemas() {
        use std::collections::HashSet;

        let mut seed = 419u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize
        };
        for _ in 0..256 {
            let widths = [1 + next() % 64, 1 + next() % 64];
            let columns =
                widths.map(|n| (0..n).map(|at| format!("[col-{at}]")).collect::<Vec<_>>());
            let captions = columns
                .each_ref()
                .map(|names| names.iter().map(String::as_str).collect::<Vec<_>>());
            let mut pairs = || {
                (0..next() % 16)
                    .map(|_| [next() % widths[0], next() % widths[1]])
                    .collect::<Vec<_>>()
            };
            let (keys, values) = (pairs(), pairs());
            let coverage = coverage(widths, &keys, &values);
            let words = omitted_words(
                captions.each_ref().map(Vec::as_slice),
                &coverage,
                Locale::En,
            );
            for (side, part) in coverage.iter().enumerate() {
                let mut union = HashSet::new();
                for &at in part.key.iter().chain(&part.compared).chain(&part.omitted) {
                    assert!(union.insert(at), "column present twice");
                }
                assert_eq!(union, (0..widths[side]).collect());
                assert!(words[side].contains(&format!("({})", part.omitted.len())));
                for (changed, name) in captions[side].iter().enumerate() {
                    let read = keys.iter().chain(&values).any(|pair| pair[side] == changed);
                    assert_eq!(words[side].contains(name), !read, "{name}");
                }
            }
        }
    }

    #[test]
    fn match_suggest_prefix_and_cancellation() {
        let table = read_table(b"id\nA\nB\n");
        let cancel = AtomicBool::new(true);
        assert!(suggest([&table, &table], Locale::En, &cancel, |_| {}).is_none());
        let s = describe(
            [&table, &table],
            [3, 4],
            &Current::default(),
            Locale::En,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert!(s.line.contains("first 2 rows"));
        assert!(s.line.contains("2 of 2"));
    }
}
