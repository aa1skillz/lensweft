//! Advice about a pair of in-memory tables, shared by Compare and file intake.
//! Run on a worker. Names are evidence from the snapshots, never column IDs.
use super::*;
use lensweft_editor::workflow::typed_join::JoinCompare;
use lensweft_runtime::{
    csv::DataTable,
    runtime_v1::{
        RunReport, Terminal, Value,
        suggest::{self, Reason},
    },
};
use std::sync::atomic::AtomicBool;

pub(in crate::studio) type Choice = ([String; 2], JoinCompare);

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

pub(in crate::studio) fn suggest(
    tables: [&DataTable; 2],
    locale: Locale,
    cancel: &AtomicBool,
) -> Option<Advice> {
    describe(tables, tables.map(|t| t.rows().len()), locale, cancel)
}

pub(super) fn with_current_rules(
    tables: [&DataTable; 2],
    current: &[Choice],
    locale: Locale,
    cancel: &AtomicBool,
) -> Option<Advice> {
    let mut advice = suggest(tables, locale, cancel)?;
    let modes = current
        .iter()
        .map(|(names, rule)| {
            let index = |s: usize| {
                let mut matches = tables[s]
                    .columns()
                    .enumerate()
                    .filter(|(_, c)| c.name == names[s]);
                let (at, _) = matches.next()?;
                matches.next().is_none().then_some(at)
            };
            Some(([index(0)?, index(1)?], *rule))
        })
        .collect::<Option<Vec<_>>>();
    let Some(modes) = modes else {
        return Some(advice);
    };
    if modes.is_empty()
        || modes
            .iter()
            .any(|(_, rule)| !matches!(rule, JoinCompare::Text { .. }))
    {
        return Some(advice);
    }
    if !modes.iter().any(|(_, rule)| {
        matches!(
            rule,
            JoinCompare::Text {
                ignore_case: true,
                ..
            } | JoinCompare::Text {
                ignore_spaces: true,
                ..
            } | JoinCompare::Text {
                normalize_nfc: true,
                ..
            } | JoinCompare::Text {
                ignore_leading_zeros: true,
                ..
            }
        )
    }) {
        return Some(advice);
    }
    let mut best: Option<(usize, usize, JoinCompare, Reason)> = None;
    for (at, (_, rule)) in modes.iter().enumerate() {
        let JoinCompare::Text {
            ignore_case,
            ignore_spaces,
            normalize_nfc,
            ignore_leading_zeros,
        } = *rule
        else {
            continue;
        };
        for (reason, enabled) in [
            (Reason::Case, ignore_case),
            (Reason::Spaces, ignore_spaces),
            (Reason::Unicode, normalize_nfc),
            (Reason::LeadingZeros, ignore_leading_zeros),
        ] {
            if enabled {
                continue;
            }
            let rule = JoinCompare::Text {
                ignore_case: ignore_case || reason == Reason::Case,
                ignore_spaces: ignore_spaces || reason == Reason::Spaces,
                normalize_nfc: normalize_nfc || reason == Reason::Unicode,
                ignore_leading_zeros: ignore_leading_zeros || reason == Reason::LeadingZeros,
            };
            if let Some((before, after)) = suggest::rule_gain(tables, &modes, at, rule, cancel)
                && best
                    .as_ref()
                    .is_none_or(|&(gain, ..)| after - before > gain)
            {
                best = Some((after - before, at, rule, reason));
            }
        }
    }
    if let Some((gain, at, rule, reason)) = best {
        let action = text_rule_words(reason, locale)?;
        let n = locale.quantity(gain);
        let label = match locale {
            Locale::En => format!("{action} · {n} more"),
            Locale::Vi => format!("{action} · thêm {n} hàng"),
        };
        let mut choices = current.to_vec();
        choices[at].1 = rule;
        advice.rule_base = current.to_vec();
        advice.rule = Some((label, choices));
        advice.after = None;
    }
    Some(advice)
}

fn text_rule_words(reason: Reason, locale: Locale) -> Option<&'static str> {
    let (en, vi) = match reason {
        Reason::Case => ("Ignore case", "Không phân biệt hoa thường"),
        Reason::Spaces => ("Ignore spaces", "Bỏ qua khoảng trắng"),
        Reason::Unicode => ("Normalize Unicode (NFC)", "Chuẩn hóa Unicode (NFC)"),
        Reason::LeadingZeros => ("Ignore leading zeros", "Bỏ số 0 ở đầu"),
        _ => return None,
    };
    Some(if locale == Locale::En { en } else { vi })
}

/// For a finished run, prefer full outputs. Intermediate tables may only
/// retain a prefix. Never treat clipped text or a reused variable as a key.
pub(in crate::studio) fn finished(
    report: &RunReport,
    sources: [&Id; 2],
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
    describe([left, right], total, locale, cancel)
}

fn describe(
    tables: [&DataTable; 2],
    total: [usize; 2],
    locale: Locale,
    cancel: &AtomicBool,
) -> Option<Advice> {
    let [left, right] = tables;
    let result = suggest::suggest(left, right, cancel).ok()?;
    let en = locale == Locale::En;
    let count = |n| locale.quantity(n);
    let [a, b] = result.rows_checked;
    let scope = match (a < total[0], b < total[1]) {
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
        values: vec![],
    };
    let Some(best) = result.keys.first() else {
        return Some(advice);
    };
    let names =
        |p: [usize; 2]| [0, 1].map(|s| tables[s].columns().nth(p[s]).unwrap().name.to_owned());
    let display = |s: &str| {
        let mut text: String = s.chars().take(40).collect();
        if text.len() != s.len() {
            text.push('…');
        }
        run_results::readable(&text)
    };
    let title = best
        .columns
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
        .join(" + ");
    let exact = JoinCompare::Text {
        ignore_case: false,
        ignore_spaces: false,
        normalize_nfc: false,
        ignore_leading_zeros: false,
    };
    let keys = best
        .columns
        .iter()
        .map(|&p| (names(p), exact))
        .collect::<Vec<_>>();
    let safe = |h: &&suggest::Hint| h.lost == 0 && h.duplicates == [0, 0] && h.added > 0;
    let hint = result
        .hints
        .iter()
        .filter(safe)
        .filter(|h| h.compare.is_some())
        .max_by_key(|h| {
            (
                h.added,
                matches!(h.reason, Reason::Unicode | Reason::LeadingZeros),
            )
        });
    let verified = hint
        .filter(|_| tables.map(|table| table.rows().len()) == total)
        .and_then(|h| {
            let at = best.columns.iter().position(|p| *p == h.columns)?;
            let modes = best.columns.iter().map(|&p| (p, exact)).collect::<Vec<_>>();
            let (before, after) = suggest::rule_gain(tables, &modes, at, h.compare?, cancel)?;
            Some((h, at, after - before, after))
        });
    advice.percentage = (best.matched * 100).checked_div(a);
    let matched = count(best.matched);
    let checked = count(a);
    if best.duplicates == [0, 0] && best.matched > 0 {
        advice.keys = keys.clone();
    }
    if let Some((h, at, gain, after)) = verified {
        let more = count(gain);
        let n = count(after);
        let checked = count(total[0]);
        advice.after = Some(if en {
            format!("Match by {title}: {n} of {checked} rows match")
        } else {
            format!("Ghép theo {title}: {n}/{checked} hàng khớp")
        });
        let action = match h.reason {
            Reason::Number => {
                let [i, j] = *h.examples.first()?;
                let first = &left.rows()[i].cells()[h.columns[0]];
                let second = &right.rows()[j].cells()[h.columns[1]];
                let example = if first.len() + second.len() <= 24 {
                    format!(": {first} = {second}")
                } else {
                    String::new()
                };
                if en {
                    format!("Compare as numbers{example}")
                } else {
                    format!("So sánh dạng số{example}")
                }
            }
            Reason::Date => if en {
                "Compare as dates"
            } else {
                "So sánh dạng ngày"
            }
            .to_owned(),
            reason => text_rule_words(reason, locale)?.to_owned(),
        };
        advice.rule_base = keys.clone();
        let mut changed = keys;
        changed[at].1 = h.compare?;
        advice.rule = Some((
            if en {
                format!("{action} · {more} more")
            } else {
                format!("{action} · thêm {more} hàng")
            },
            changed,
        ));
    } else if let Some(h) = result
        .hints
        .iter()
        .filter(safe)
        .find(|h| h.compare.is_none())
    {
        let more = count(h.added);
        let what = match (en, h.reason) {
            (_, Reason::Unicode) => "Unicode NFC",
            (true, _) => "Removing leading zeros",
            _ => "Bỏ số 0 ở đầu",
        };
        advice.info = Some(if en {
            format!("{what} would match {more} more (unavailable).")
        } else {
            format!("{what} sẽ khớp thêm {more} hàng (chưa hỗ trợ).")
        });
    }
    if advice.keys.is_empty() && advice.rule.is_none() {
        advice.line = if en {
            format!("No useful key found — best try: {title} ({matched} of {checked}){scope}.")
        } else {
            format!("Chưa có cột ghép phù hợp — gần nhất: {title} ({matched}/{checked}){scope}.")
        };
    } else {
        advice.line = if en {
            format!("Match by {title}: {matched} of {checked} rows match{scope}")
        } else {
            format!("Ghép theo {title}: {matched}/{checked} hàng khớp{scope}")
        };
    }
    advice.values = result
        .values
        .into_iter()
        .map(|(p, how)| (names(p), how))
        .collect();
    Some(advice)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::result_export::tests::read_table;

    fn advice(a: &str, b: &str, locale: Locale) -> Advice {
        let [a, b] = [a, b].map(|text| read_table(text.as_bytes()));
        suggest([&a, &b], locale, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn match_suggest_truthful_rules_and_no_key() {
        let unrelated = advice("id\nX\nY\n", "id\nA\nB\n", Locale::En);
        assert!(unrelated.line.contains("No useful key"));
        assert!(unrelated.line.contains("id"));
        assert!(unrelated.keys.is_empty());
        let collision = advice("id\n001\n1\n002\n", "id\n1\n2\n", Locale::En);
        assert!(collision.rule.is_none());
        let loss = advice("id\nA\n001\n", "id\nA\n1\n", Locale::En);
        assert!(loss.rule.unwrap().0.contains("Ignore leading zeros"));
        let unicode = advice("id\nế\n", "id\ne\u{302}\u{301}\n", Locale::Vi);
        assert!(unicode.rule.unwrap().0.contains("Chuẩn hóa Unicode (NFC)"));
        let space = advice("id\nA  B\nX\n", "id\nA B\nX\n", Locale::Vi);
        assert!(space.rule.unwrap().0.contains("khoảng trắng"));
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
        let current = [(["id".into(), "id".into()], spaces)];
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
        assert_eq!(advice.rule_base, current);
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
            advice.rule_base, current,
            "adding case would merge two rows"
        );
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
        let line = |r: &RunReport| finished(r, [&id, &id], Locale::En, &cancel).map(|a| a.line);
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
            suggest([&left, &right], Locale::En, &cancel)
                .unwrap()
                .rule
                .is_some()
        );
        let partial = describe([&left, &right], [3, 4], Locale::En, &cancel).unwrap();
        assert!(partial.line.contains("first 3 rows"));
        assert!(partial.rule.is_none());
        assert!(partial.after.is_none());
    }

    #[test]
    fn match_suggest_prefix_and_cancellation() {
        let table = read_table(b"id\nA\nB\n");
        let cancel = AtomicBool::new(true);
        assert!(suggest([&table, &table], Locale::En, &cancel).is_none());
        let s = describe(
            [&table, &table],
            [3, 4],
            Locale::En,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(s.line.contains("first 2 rows"));
        assert!(s.line.contains("2 of 2"));
    }
}
