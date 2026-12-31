use super::*;
use crate::csv::Row;
use lensweft_editor::Scalar;

fn table<const N: usize>(names: [&str; N], rows: &[[&str; N]]) -> DataTable {
    DataTable {
        columns: names.map(str::to_owned).into(),
        kinds: vec![Scalar::Text; N],
        rows: rows
            .iter()
            .enumerate()
            .map(|(line, row)| Row {
                line,
                cells: row.map(str::to_owned).into(),
            })
            .collect(),
    }
}

fn inspect(a: &DataTable, b: &DataTable) -> Suggestions {
    suggest(a, b, &AtomicBool::new(false)).unwrap()
}

#[test]
fn named_columns_cannot_be_borrowed_for_renamed_keys() {
    let a = table(
        ["Mã đơn", "other", "empty"],
        &[["x", "x", ""], ["y", "y", ""], ["", "", ""]],
    );
    let b = table(["Mã đơn", "order_id"], &[["none", "y"], ["no", "x"]]);
    let s = inspect(&a, &b);
    assert_eq!(s.rows_checked, [3, 2]);
    assert_eq!(s.keys[0].columns, [[1, 1]]);
    assert_eq!(s.keys[1].columns, [[0, 0]]);
    assert_eq!(s.keys[0].matched, 2);
    assert_eq!(s.keys[0].only, [1, 0]);
    assert!(s.keys.iter().all(|k| k.columns.iter().all(|p| p[0] != 2)));
    assert_eq!(s, inspect(&a, &b));
    assert!(suggest(&a, &b, &AtomicBool::new(true)).is_err());
}

#[test]
fn duplicate_groups_need_a_second_column() {
    let a = table(
        ["a", "b"],
        &[["x", "1"], ["x", "2"], ["y", "1"], ["", ""], ["", ""]],
    );
    let s = inspect(&a, &a);
    assert_eq!(s.keys[0].columns, [[0, 0], [1, 1]]);
    assert_eq!(s.keys[0].matched, 3);
    assert_eq!(s.keys[0].only, [2, 2]);
    assert_eq!(s.keys[1].duplicates, [1, 1]);
}

#[test]
fn reasons_are_independent_and_examples_are_bounded() {
    let a = table(
        ["a"],
        &[
            ["ĐƠN"],
            [" a  b "],
            ["ế"],
            ["001"],
            ["9007199254740993.00"],
            ["31/12/2026"],
        ],
    );
    let b = table(
        ["b"],
        &[
            ["đơn"],
            ["a b"],
            ["e\u{302}\u{301}"],
            ["1"],
            ["9007199254740993"],
            ["12/31/2026"],
        ],
    );
    let s = inspect(&a, &b);
    assert_eq!(s.keys[0].matched, 0);
    for reason in [
        Reason::Case,
        Reason::Spaces,
        Reason::Unicode,
        Reason::LeadingZeros,
    ] {
        let hint = s.hints.iter().find(|h| h.reason == reason).unwrap();
        assert_eq!(hint.added, 1);
        assert!(matches!(hint.compare, JoinCompare::Text { .. }));
    }
    let a = table(["id"], &[["A"], ["B"], ["C"], ["D"]]);
    let b = table(["id"], &[["a"], ["b"], ["c"], ["d"]]);
    let s = inspect(&a, &b);
    assert_eq!(s.hints[0].added, 4);
    assert_eq!(s.hints[0].examples.len(), 3);
    assert!(inspect(&a, &table(["id"], &[["z"]])).hints.is_empty());
}

#[test]
fn large_reordered_tables() {
    let make = |reverse: bool| DataTable {
        columns: (0..12).map(|i| format!("c{i}")).collect(),
        kinds: vec![Scalar::Text; 12],
        rows: (0..40001)
            .map(|line| {
                let n = if reverse { 40000 - line } else { line };
                Row {
                    line,
                    cells: (0..12)
                        .map(|c| {
                            if c == 7 {
                                format!("id-{n}")
                            } else {
                                format!("v{c}-{}", n % 100)
                            }
                        })
                        .collect(),
                }
            })
            .collect(),
    };
    let a = make(false);
    let b = make(true);
    let start = std::time::Instant::now();
    let s = inspect(&a, &b);
    let elapsed = start.elapsed();
    eprintln!("40k x 12 per side: {elapsed:?}");
    assert_eq!(s.rows_checked, [40000, 40000]);
    assert_eq!(s.keys[0].columns, [[7, 7]]);
    assert_eq!(s.keys[0].matched, 39999);
    assert!(s.keys.len() <= 8);
    if !cfg!(debug_assertions) {
        assert!(elapsed.as_millis() < 300);
    }
}

#[test]
fn counts_agree_with_compare_v3() {
    use super::super::typed_join::compare::Compare;
    use crate::runtime_v1::StepNotes;
    use lensweft_editor::{
        workflow::{
            column_identity::ColumnRef,
            typed_join::{CompareRows, CompareStatus, CompareTables, CompareValue, JoinPair},
        },
        Id,
    };
    let column = |table: &str, serial: usize, name: &str| {
        ColumnRef::new(
            Id::new(table).unwrap(),
            "p".into(),
            "s".into(),
            "r".into(),
            format!("column_p_{serial:016x}:{name}"),
        )
        .unwrap()
    };
    let a = table(
        ["key", "v", "date"],
        &[
            ["a", "1.00", "31/12/2026"],
            ["b", "2", "31/12/2026"],
            ["", "3", "31/12/2026"],
            ["c", "4", "31/12/2026"],
        ],
    );
    let b = table(
        ["key", "v", "date"],
        &[
            ["b", "2.0", "2026-12-31"],
            ["a", "1", "2026-12-31"],
            ["d", "5", "2026-12-31"],
        ],
    );
    let s = inspect(&a, &b);
    assert!(s
        .values
        .iter()
        .any(|(p, c)| *p == [1, 1] && matches!(c, JoinCompare::Number { .. })));
    assert!(s
        .values
        .iter()
        .any(|(p, c)| *p == [2, 2] && matches!(c, JoinCompare::Date { .. })));
    let step = CompareTables {
        pairs: vec![JoinPair {
            left: column("a", 1, "key"),
            right: column("b", 1, "key"),
            compare: EXACT,
        }],
        values: vec![CompareValue {
            left: column("a", 2, "v"),
            right: column("b", 2, "v"),
            compare: EXACT,
            label: "amount".into(),
            left_name: "left".into(),
            right_name: "right".into(),
        }],
        rows: CompareRows::All,
        status: CompareStatus {
            name: "status".into(),
            only_left: "A".into(),
            only_right: "B".into(),
            same: "same".into(),
        },
    };
    step.check().unwrap();
    let mut notes = StepNotes::default();
    Compare::admit(step, &[])
        .unwrap()
        .evaluate([&a, &b], &mut notes, &|| Ok(()))
        .unwrap();
    let summary = notes.compare.unwrap();
    assert_eq!(s.keys[0].columns, [[0, 0]]);
    assert_eq!(s.keys[0].matched, summary.same + summary.different);
    assert_eq!(s.keys[0].only, [summary.only_left, summary.only_right]);
}

#[test]
fn normalization_reports_collisions_and_lost_matches() {
    let a = table(["key"], &[["A"], ["a"], ["B"], [""]]);
    let b = table(["key"], &[["A"], ["b"], [""]]);
    let s = inspect(&a, &b);
    let hint = &s.hints[0];
    assert_eq!(hint.reason, Reason::Case);
    assert_eq!(hint.examples, [[2, 1]]);
    assert_eq!((hint.added, hint.lost, hint.duplicates), (1, 1, [1, 0]));
}

#[test]
fn no_rounding_or_empty_partners() {
    let a = table(["id"], &[["9007199254740993.00"], [""]]);
    let b = table(["id"], &[["9007199254740992"], [""]]);
    let s = inspect(&a, &b);
    assert!(s.hints.is_empty());
    assert_eq!(s.keys[0].only, [2, 2]);
    let empty = table(["id"], &[[""], [""]]);
    assert!(inspect(&empty, &empty).keys.is_empty());
    assert!(inspect(&table(["id"], &[]), &a).keys.is_empty());
}

#[test]
fn padded_identifiers_can_be_matched_after_a_rename_when_the_name_is_free() {
    let a = table(["Mã đơn"], &[["001"], ["002"]]);
    let b = table(["Mã đơn", "order_id"], &[["abc", "2"], ["def", "1"]]);
    let s = inspect(&a, &b);
    assert_eq!(s.keys[0].columns, [[0, 0]]);
    assert!(s.hints.is_empty());

    let b = table(["Other", "order_id"], &[["abc", "2"], ["def", "1"]]);
    let s = inspect(&a, &b);
    assert_eq!(s.keys[0].columns, [[0, 1]]);
    assert_eq!(s.hints[0].reason, Reason::LeadingZeros);
    assert_eq!(s.hints[0].added, 2);
}

#[test]
fn added_rule_rejects_duplicate_keys_after_the_sample() {
    let mut left = table(["id"], &[["A  B"], ["C"]]);
    let mut right = table(["id"], &[["A B"], ["c"]]);
    for line in 2..ROWS {
        let row = Row {
            line,
            cells: vec![format!("id-{line}")].into(),
        };
        left.rows.push(row.clone());
        right.rows.push(row);
    }
    let apply = |left: &DataTable, right: &DataTable| {
        rule_effect(
            [left, right],
            &[(
                [0, 0],
                JoinCompare::Text {
                    ignore_case: false,
                    ignore_spaces: true,
                    normalize_nfc: false,
                    ignore_leading_zeros: false,
                },
            )],
            0,
            Reason::Case,
            &AtomicBool::new(false),
        )
    };
    assert_eq!(
        apply(&left, &right),
        Some(RuleEffect::Gain {
            before: ROWS - 1,
            after: ROWS
        })
    );

    for (table, spelling) in [(0, "Z"), (1, "Z"), (0, "z")] {
        let table = if table == 0 { &mut left } else { &mut right };
        table.rows.push(Row {
            line: table.rows.len(),
            cells: vec![spelling.into()].into(),
        });
    }
    assert_eq!(apply(&left, &right), None);
}

#[test]
fn new_rules_check_duplicates_beyond_the_suggestion_prefix() {
    for (reason, original, partner) in [
        (Reason::Unicode, "Nguyễn", "Nguye\u{302}\u{303}n"),
        (Reason::LeadingZeros, "0042", "42"),
    ] {
        let mut left = table(["id"], &[[original]]);
        let mut right = table(["id"], &[[partner]]);
        for line in 1..ROWS {
            let row = Row {
                line,
                cells: vec![format!("id-{line}")].into(),
            };
            left.rows.push(row.clone());
            right.rows.push(row);
        }
        let found = inspect(&left, &right);
        let hint = found.hints.iter().find(|h| h.reason == reason).unwrap();
        assert_eq!((hint.added, hint.lost, hint.duplicates), (1, 0, [0, 0]));
        left.rows.push(Row {
            line: ROWS,
            cells: vec![partner.into()].into(),
        });
        assert!(inspect(&left, &right)
            .hints
            .iter()
            .all(|h| h.reason != reason));
        if reason == Reason::LeadingZeros {
            assert_eq!(
                rule_effect(
                    [&left, &right],
                    &[([0, 0], EXACT)],
                    0,
                    reason,
                    &AtomicBool::new(false),
                ),
                Some(RuleEffect::Collision(KeyCollision {
                    side: 0,
                    rows: [0, ROWS]
                }))
            );
        }
    }
}

thread_local! {
    pub(super) static VALUE_RULE_STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[test]
fn exact_key_is_delivered_before_number_or_date_checks_start() {
    let data = table(
        ["id", "amount", "date"],
        &[["A", "12.34", "2026-01-31"], ["B", "56.78", "2026-12-24"]],
    );
    VALUE_RULE_STARTED.set(false);
    let called = std::cell::Cell::new(false);
    let result = suggest_with_first([&data, &data], None, &AtomicBool::new(false), |_, key| {
        assert!(!VALUE_RULE_STARTED.get());
        assert_eq!(key.unwrap().columns, [[0, 0]]);
        called.set(true);
    })
    .unwrap();

    assert!(called.get() && VALUE_RULE_STARTED.get());
    assert!(matches!(result.values[0].1, JoinCompare::Number { .. }));
    assert!(matches!(result.values[1].1, JoinCompare::Date { .. }));
}

#[test]
fn every_row_is_once_among_the_partners() {
    let a = table(["id"], &[["A"], ["b"], ["C"], [""]]);
    let b = table(["id"], &[["C"], ["B"], ["A"], ["D"]]);
    let cancel = AtomicBool::new(false);
    let with = |rule| partners([&a, &b], &[([0, 0], rule)], &cancel).map(|m| m.partners);
    let alone = |row| [Some(row), None];
    let found = with(EXACT).unwrap();
    let wanted = [
        [Some(0), Some(2)],
        alone(1),
        [Some(2), Some(0)],
        alone(3),
        [None, Some(1)],
        [None, Some(3)],
    ];
    assert_eq!(found, wanted);
    let matched = found.iter().filter(|pair| !pair.contains(&None)).count();
    assert_eq!(matched, inspect(&a, &b).keys[0].matched);
    // One rule more ties one more thread.
    let found = with(JoinCompare::Text {
        ignore_case: true,
        ignore_spaces: false,
        normalize_nfc: false,
        ignore_leading_zeros: false,
    });
    assert_eq!(found.unwrap()[1], [Some(1), Some(1)]);
    // Compare refuses a key that is there twice.
    let twice = table(["id"], &[["A"], ["A"]]);
    let refused = partners([&twice, &b], &[([0, 0], EXACT)], &cancel).unwrap();
    assert_eq!(refused.duplicates, [1, 0]);
    assert!(refused.partners.is_empty());
    assert!(partners([&a, &b], &[([1, 0], EXACT)], &cancel).is_none());
    assert!(partners([&a, &b], &[], &cancel).is_none());
}

#[test]
fn numbers_and_dates_find_their_partners_too() {
    let a = table(["no", "day"], &[["001", "03/12/2026"], ["2", "x"]]);
    let b = table(["no", "day"], &[["2", "12/03/2026"], ["1", "y"]]);
    let cancel = AtomicBool::new(false);
    let plain = JoinCompare::Number {
        left: NumberFormat::PLAIN,
        right: NumberFormat::PLAIN,
    };
    let found = partners([&a, &b], &[([0, 0], plain)], &cancel)
        .unwrap()
        .partners;
    assert_eq!(found, [[Some(0), Some(1)], [Some(1), Some(0)]]);
    let day = |text| DatePattern::new(text).unwrap();
    let dates = JoinCompare::Date {
        left: day("dd/MM/yyyy"),
        right: day("MM/dd/yyyy"),
    };
    let found = partners([&a, &b], &[([1, 1], dates)], &cancel)
        .unwrap()
        .partners;
    assert_eq!(found[0], [Some(0), Some(0)]);
    assert_eq!(found.len(), 3);
}

#[test]
fn one_column_that_finds_most_rows_goes_before_two() {
    let a = table(
        ["No", "Amount", "Day"],
        &[
            ["1", "5", "x"],
            ["2", "5", "y"],
            ["3", "7", "x"],
            ["04", "7", "y"],
        ],
    );
    let b = table(
        ["No", "Amount", "Day"],
        &[
            ["1", "5", "x"],
            ["2", "5", "y"],
            ["3", "7", "x"],
            ["4", "7", "y"],
        ],
    );
    let s = inspect(&a, &b);
    assert_eq!(s.keys[0].columns, [[0, 0]]);
    assert_eq!(s.keys[0].matched, 3);
    assert_eq!(s.keys[1].matched, 4);
}
