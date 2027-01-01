//! Compare through two CSV reads and the normal workflow admission path.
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
use typed::{date, number, text, token};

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
        table("kept", "local"),
        table("sorted", "local"),
        table("out", "output"),
        ("row", "Text", "local"),
        ("reason", "Text", "local"),
    ];

    let mut body = vec![
        read("read1", "orders.csv", "orders"),
        read("read2", "customers.csv", "customers"),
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

fn exact() -> [Json; 2] {
    [text(false), text(false)]
}

fn pair(name: &str, [a, b]: [Json; 2]) -> Json {
    let column = |table: &str| json!({"table_id":table,"provider_id":"p","schema_id":"s","schema_revision":"r","column_id":token(name)});
    json!({"left":column("orders"),"right":column("customers"),"compare":{"left":a,"right":b,"ignore_spaces":false}})
}

fn value(name: &str, rules: [Json; 2]) -> Json {
    let mut v = pair(name, rules);
    v["label"] = json!(name);
    v["left_name"] = json!(format!("{name}_a"));
    v["right_name"] = json!(format!("{name}_b"));
    v
}

fn compare(keys: &[Json], values: &[Json], rows: &str) -> Json {
    let options = json!({"pairs":keys,"values":values,"rows":rows,
        "status":{"name":"difference","only_left":"only_unpaid","only_right":"only_ledger","same":"same"}});
    let mut node = step(
        "compare",
        "data.join",
        json!({"left":from("orders"),"right":from("customers"),"options":literal("JSON",options)}),
        json!({"table":"out"}),
    );
    node["version"] = json!(3);
    node
}

#[test]
fn invoices_keep_their_original_text_and_order() {
    let a = "invoice,amount_minor\n0001,12000\n0002,25000\n0003,30000\n0004,10\n";
    let b = "invoice,amount_minor\n0004,10\n0002,24999\n0005,7200\n0001,12000\n";
    let mut amount = value("amount_minor", exact());
    amount["label"] = json!("amount");
    amount["left_name"] = json!("unpaid_minor");
    amount["right_name"] = json!("ledger_minor");
    let node = compare(&[pair("invoice", exact())], &[amount], "different");
    let report = run(a, b, vec![node]);
    assert_eq!(
        output(&report, "out"),
        [
            "invoice|unpaid_minor|ledger_minor|difference",
            "0002|25000|24999|amount",
            "0003|30000||only_unpaid",
            "0005||7200|only_ledger"
        ]
    );
    let info = report.cells[0].compare.as_ref().unwrap();
    assert_eq!(
        (info.same, info.different, info.only_left, info.only_right),
        (2, 1, 1, 1)
    );
    assert_eq!(info.changed, [1, 0, 0]);
}

/// The places of both rows, and whether a value differs.
fn pairs(report: &RunReport) -> Vec<(Option<usize>, Option<usize>, bool)> {
    let info = report.cells.last().unwrap().compare.as_ref().unwrap();
    let pairs = info.pairs.as_deref().unwrap().iter();
    pairs
        .map(|pair| (pair.left(), pair.right(), pair.differs()))
        .collect()
}

/// Counted by hand. Both tables have rows without a key, which never have a
/// partner, and three equal rows that the step leaves out of its table.
#[test]
fn every_row_of_both_tables_has_its_place_also_the_equal_ones() {
    let left = "k,v\n\
        a,1\n\
        b,2\n\
        ,3\n\
        c,4\n\
        d,5\n\
        e,6";
    let right = "k,v\n\
        x,0\n\
        d,5\n\
        b,9\n\
        ,3\n\
        a,1\n\
        e,6\n\
        y,0";
    let wanted = [
        (Some(0), Some(4), false),
        (Some(1), Some(2), true),
        (Some(2), None, false),
        (Some(3), None, false),
        (Some(4), Some(1), false),
        (Some(5), Some(5), false),
        (None, Some(0), false),
        (None, Some(3), false),
        (None, Some(6), false),
    ];
    for (rows, given) in [("different", 6), ("all", 9)] {
        let node = compare(&[pair("k", exact())], &[value("v", exact())], rows);
        let report = run(left, right, vec![node]);
        assert_eq!(output(&report, "out").len(), 1 + given, "{rows}");
        // Which rows the step gives on changes nothing.
        assert_eq!(pairs(&report), wanted, "{rows}");
    }
}

#[test]
fn a_refused_or_empty_comparison_has_no_pairs() {
    let node = compare(&[pair("k", exact())], &[], "all");
    let report = run("k\na\na", "k\na", vec![node.clone()]);
    assert_eq!(report.terminal, Terminal::Failed(Failure::DuplicateKey));
    assert!(report.cells.iter().all(|step| step.compare.is_none()));
    let report = run("k", "k", vec![node]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(pairs(&report).is_empty());
}

#[test]
fn duplicates_are_refused_even_without_a_partner() {
    let node = compare(&[pair("id", exact())], &[], "all");
    let many = "id\n0001\n0001";
    let one = "id\n1";
    for (a, b, right) in [(many, one, false), (one, many, true)] {
        let report = run(a, b, vec![node.clone()]);
        assert_eq!(report.terminal, Terminal::Failed(Failure::DuplicateKey));
        let (side, cells) = report.first_rows.duplicate_key(&id("compare")).unwrap();
        assert_eq!(side, right);
        assert_eq!(cells, ["0001"]);
        assert!(report.outputs.is_empty());
    }
}

#[test]
fn empty_and_unreadable_keys_stay_separate() {
    let key = pair("k", [number(".", ","), number(",", ".")]);
    let node = compare(&[key], &[value("v", exact())], "different");
    let csv = "k,v\n,a\n?,b\n,c\n?,d\n1,e";
    let report = run(csv, csv, vec![node]);
    assert_eq!(
        output(&report, "out"),
        [
            "k|v_a|v_b|difference",
            "|a||only_unpaid",
            "?|b||only_unpaid",
            "|c||only_unpaid",
            "?|d||only_unpaid",
            "||a|only_ledger",
            "?||b|only_ledger",
            "||c|only_ledger",
            "?||d|only_ledger"
        ]
    );
    for key in &report.cells[0].keys {
        assert_eq!((key.empty, key.unfit), (2, 2));
    }
}

#[test]
fn exact_values_across_formats_and_composite_keys() {
    let keys = [pair("k", exact()), pair("sub", exact())];
    let values = [
        value("n", [number(".", ","), number(",", ".")]),
        value("d", [date("yyyy-MM-dd"), date("dd/MM/yyyy")]),
    ];
    let node = compare(&keys, &values, "all");
    let a="k,sub,n,d\nx,1,,\nx,2,?,bad\nx,3,1.5,2026-01-02\nx,4,9007199254740993,?\nx,5,,2025-01-01\nx,6,1.234,";
    let b="k,sub,n,d\nx,1,,\nx,2,?,bad\nx,3,\"1,50\",02/01/2026\nx,4,9007199254740992,02/01/2026\nx,5,?,\nx,6,1.234,";
    let report = run(a, b, vec![node]);
    assert_eq!(
        output(&report, "out"),
        [
            "k|sub|n_a|n_b|d_a|d_b|difference",
            "x|1|||||same",
            "x|2|?|?|bad|bad|same",
            "x|3|1.5|1,50|2026-01-02|02/01/2026|same",
            "x|4|9007199254740993|9007199254740992|?|02/01/2026|n, d",
            "x|5||?|2025-01-01||n, d",
            "x|6|1.234|1.234|||n"
        ]
    );
    assert_eq!(
        report.cells[0].compare.as_ref().unwrap().changed,
        [0, 0, 0, 3, 3, 1]
    );
}

/// Only cells of rows with a partner are compared, so only those are told. The
/// table of the step stays as it was without the counts.
#[test]
fn unread_compared_cells_are_counted_with_one_example() {
    let long = "ả".repeat(101);
    let values = [
        value("n", [number(".", ","), number(",", ".")]),
        value("t", exact()),
        value("d", [date("yyyy-MM-dd"), date("dd/MM/yyyy")]),
    ];
    let a =
        format!("k,n,t,d\n1,5,?,2026-01-02\n2,,,\n3,n/a,x,\n4,{long},x,2026-01-02\n9,??,x,??\n");
    let b = "k,n,t,d\n1,5,?,02/01/2026\n2,,,\n3,n/a,x,\n4,1.5,x,2026-01-02\n8,??,x,??\n";
    for (rows, shown) in [("all", 6), ("different", 3)] {
        let report = run(&a, b, vec![compare(&[pair("k", exact())], &values, rows)]);
        assert_eq!(output(&report, "out").len(), 1 + shown);
        let info = report.cells[0].compare.as_ref().unwrap();
        assert_eq!((info.same, info.different), (3, 1));
        let unread: Vec<_> = info
            .unread
            .iter()
            .map(|one| {
                (
                    one.side,
                    one.column.as_str(),
                    one.count,
                    one.example.as_str(),
                )
            })
            .collect();
        assert_eq!(
            unread,
            [
                // "5" fits, the empty cell of row 2 is no unread one.
                (0, "n", 2, "n/a"),
                (1, "n", 2, "n/a"),
                (1, "d", 1, "2026-01-02"),
            ]
        );
        // The match cells are counted apart from these, as before.
        assert_eq!(report.cells[0].keys.len(), 2);
    }
    let report = run(
        &format!("k,n\n4,{long}\n"),
        "k,n\n4,1\n",
        vec![compare(&[pair("k", exact())], &values[..1], "all")],
    );
    let info = report.cells[0].compare.as_ref().unwrap();
    assert_eq!(info.unread[0].example, format!("{}…", "ả".repeat(100)));
}

#[test]
fn unread_columns_are_counted_once_per_format_without_changing_the_rows() {
    let dot = number(".", ",");
    let comma = number(",", ".");
    let mut values = [
        value("a", [dot.clone(), dot.clone()]),
        value("b", [dot.clone(), dot]),
        value("c", [comma.clone(), comma]),
    ];
    for value in &mut values {
        value["left"]["column_id"] = json!(token("n"));
    }
    let report = run(
        "id,n\n1,?\n2,unpaired",
        "id,a,b,c\n1,1,2,3\n3,1,2,3",
        vec![compare(&[pair("id", exact())], &values, "all")],
    );
    let summary = report.cells[0].compare.as_ref().unwrap();
    assert_eq!(
        (
            summary.same,
            summary.different,
            summary.only_left,
            summary.only_right
        ),
        (0, 1, 1, 1)
    );
    assert_eq!(summary.changed, [7, 0, 0]);
    assert_eq!(summary.unread.len(), 2);
    for warning in &summary.unread {
        assert_eq!(
            (
                warning.side,
                warning.column.as_str(),
                warning.count,
                warning.example.as_str()
            ),
            (0, "n", 1, "?")
        );
    }
    assert_ne!(summary.unread[0].compare, summary.unread[1].compare);
}

#[test]
fn compare_failure_identifies_the_reference_in_selection_order() {
    let node = compare(
        &[pair("k", exact()), pair("shop", exact())],
        &[value("tax", exact()), value("price", exact())],
        "all",
    );
    let full = "k,shop,tax,price\n1,A,5,9";
    for (headers, kind) in [
        ("k,tax,price\n1,5,9", CompareColumnKind::Match),
        ("k,shop,tax\n1,A,5", CompareColumnKind::Value),
    ] {
        for (side, inputs) in [
            (CompareSide::Left, [headers, full]),
            (CompareSide::Right, [full, headers]),
        ] {
            let report = run(inputs[0], inputs[1], vec![node.clone()]);
            assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
            assert_eq!(
                report.compare_column_place(),
                Some(CompareColumnPlace {
                    kind,
                    side,
                    index: 1
                })
            );
        }
    }
}

#[test]
fn compare_reports_when_a_present_column_cannot_be_read_in_its_format() {
    let mut node = compare(&[pair("id", exact())], &[value("amount", exact())], "all");
    node["inputs"]["left"] = from("counted");
    for group in ["pairs", "values"] {
        node["inputs"]["options"]["value"]["value"][group][0]["left"]["table_id"] =
            json!("counted");
    }
    let report = run(
        "id\n1",
        "id,amount\n1,1",
        vec![
            tables::group("group", "orders", &[&token("id")], "amount", "counted"),
            node,
        ],
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    assert_eq!(report.rejected_node, Some(id("compare")));
    assert_eq!(report.refused_column.as_deref(), Some("amount"));
    assert_eq!(
        report.compare_column_place(),
        Some(CompareColumnPlace {
            kind: CompareColumnKind::Value,
            side: CompareSide::Left,
            index: 0,
        })
    );
    let (table, shared, problem) = report.first_rows.compare_column_problem().unwrap();
    assert_eq!(table.id.as_str(), "counted");
    assert!(!shared);
    assert!(matches!(
        problem,
        CompareColumnProblem::Format(lensweft_editor::workflow::typed_table::CellCompare::Text {
            ignore_case: false
        })
    ));
}

#[test]
fn key_only_and_missing_value_columns() {
    let key = pair("k", exact());
    let keys = std::slice::from_ref(&key);
    let node = compare(keys, &[], "different");
    assert_eq!(
        output(&run("k\n01", "k\n01", vec![node]), "out"),
        ["k|difference"]
    );
    let node = compare(keys, &[value("v", exact())], "different");
    for (a, b) in [("k\n1", "k,v\n1,x"), ("k,v\n1,x", "k\n1")] {
        let report = run(a, b, vec![node.clone()]);
        assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
        assert_eq!(report.refused_column.as_deref(), Some("v"));
    }
}

#[test]
fn small_tables_agree_with_nested_loops() {
    let node = compare(&[pair("k", exact())], &[value("v", exact())], "different");
    let table = |bits: u32, reverse: bool| {
        let mut rows = vec![];
        for k in 0..3 {
            let digit = (bits >> (k * 2)) & 3;
            if digit != 0 {
                rows.push((k, ["", " a ", "b", ""][digit as usize]));
            }
        }
        if reverse {
            rows.reverse();
        }
        rows
    };
    let csv = |rows: &[(u32, &str)]| {
        rows.iter()
            .fold("k,v".to_owned(), |s, (k, v)| format!("{s}\n{k},{v}"))
    };
    for seed in 0..256 {
        let left = table(seed % 64, false);
        let right = table((seed * 37 + seed / 64) % 64, true);
        let mut expected = vec!["k|v_a|v_b|difference".to_owned()];
        for &(key, a) in &left {
            match right.iter().find(|(k, _)| *k == key) {
                None => expected.push(format!("{key}|{a}||only_unpaid")),
                Some((_, b)) if *b != a => expected.push(format!("{key}|{a}|{b}|v")),
                _ => {}
            }
        }
        for &(key, b) in &right {
            if !left.iter().any(|(k, _)| *k == key) {
                expected.push(format!("{key}||{b}|only_ledger"));
            }
        }
        let report = run(&csv(&left), &csv(&right), vec![node.clone()]);
        assert_eq!(output(&report, "out"), expected, "case {seed}");
    }
}

#[test]
fn result_columns_feed_typed_filter_sort_and_map() {
    use typed::{cell, rule, typed, typed_columns, typed_filter, typed_sort};
    let mut node = compare(&[pair("k", exact())], &[value("v", exact())], "all");
    node["outputs"]["table"] = json!("counted");
    let rules = [rule(
        "counted",
        "difference",
        &text(false),
        "eq",
        &[typed("v")],
    )];
    let body = vec![
        node,
        typed_filter("filter", "counted", ["all", "keep"], &rules, "kept"),
        typed_sort(
            "sort",
            "kept",
            &[("v_a", "desc", number(".", ""))],
            "sorted",
        ),
        typed_columns(
            "map",
            "sorted",
            ["leave_out", "empty"],
            &[
                ("Invoice", cell("sorted", "k")),
                ("Amount", cell("sorted", "v_b")),
            ],
            "out",
        ),
    ];
    let report = run("k,v\n01,2\n02,10\n03,3", "k,v\n03,3\n01,4\n02,20", body);
    assert_eq!(output(&report, "out"), ["Invoice|Amount", "02|20", "01|4"]);
}

#[test]
fn repeat_for_each_row_reads_the_status() {
    let mut node = compare(&[pair("k", exact())], &[], "all");
    node["outputs"]["table"] = json!("counted");
    let log = step(
        "log",
        "system.log",
        json!({"message":from("reason")}),
        json!({}),
    );
    let mut rows = each("every", "counted", "row", vec![log]);
    rows["version"] = json!(2);
    rows["cells"] = json!([{"column":{"table_id":"counted","provider_id":"p","schema_id":"s",
        "schema_revision":"r","column_id":token("difference")},"item":"reason"}]);
    let sort = typed::typed_sort("sort", "counted", &[("k", "asc", text(false))], "out");
    let report = run("k\n1\n2", "k\n2\n3", vec![node, rows, sort]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let messages: Vec<_> = report.log.entries.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(messages, ["only_unpaid", "same", "only_ledger"]);
}

#[test]
fn opt_in_text_key_rules_compare_without_changing_stored_cells() {
    let left = "id\nNguyễn\n0042\n000\n0042A\n-042\n1.0\n００４２\n";
    let right = "id\nNguye\u{302}\u{303}n\n42\n0\n42A\n-42\n1\n００４2\n";
    let matched = |key| {
        let report = run(left, right, vec![compare(&[key], &[], "all")]);
        let counts = report.cells[0].compare.as_ref().unwrap();
        let counts = [counts.same, counts.only_left, counts.only_right];
        (report, counts)
    };
    let mut key = pair("id", exact());
    assert_eq!(matched(key.clone()).1, [0, 7, 7]);
    key["compare"]["normalize_nfc"] = json!(true);
    assert_eq!(matched(key.clone()).1, [1, 6, 6]);
    key["compare"]["ignore_leading_zeros"] = json!(true);
    let (report, counts) = matched(key);
    assert_eq!(counts, [3, 4, 4]);
    assert_eq!(
        &output(&report, "out")[1..4],
        ["Nguyễn|same", "0042|same", "000|same"]
    );
}

#[test]
fn new_rules_refuse_collisions_and_report_both_spellings() {
    for (field, first, second) in [
        ("normalize_nfc", "Nguyễn", "Nguye\u{302}\u{303}n"),
        ("ignore_leading_zeros", "000", "0"),
    ] {
        let mut key = pair("id", exact());
        key["compare"][field] = json!(true);
        let duplicate = format!("id\n{first}\n{second}\n");
        for right in [false, true] {
            let inputs = if right {
                ["id\nunused\n", &duplicate]
            } else {
                [&duplicate, "id\nunused\n"]
            };
            let report = run(
                inputs[0],
                inputs[1],
                vec![compare(&[key.clone()], &[], "all")],
            );
            assert_eq!(report.terminal, Terminal::Failed(Failure::DuplicateKey));
            let (side, [a, b]) = report.first_rows.duplicate_keys(&id("compare")).unwrap();
            assert_eq!(side, right);
            assert_eq!(a, [first]);
            assert_eq!(b, [second]);
        }
    }
}

#[test]
fn duplicate_key_excerpt_identifies_both_source_lines_after_a_long_prefix() {
    let mut key = pair("id", exact());
    key["compare"]["ignore_leading_zeros"] = json!(true);
    let digits = "3".repeat(200);
    let data = format!("id\n0{digits}\n{digits}\n");
    let report = run(&data, "id\nunused\n", vec![compare(&[key], &[], "all")]);
    assert_eq!(report.terminal, Terminal::Failed(Failure::DuplicateKey));
    let rows = report
        .first_rows
        .duplicate_key_rows(&id("compare"))
        .unwrap();
    assert_eq!(rows.lines, [2, 3]);
    assert_ne!(rows.keys[0], rows.keys[1]);

    let mut key = pair("id", exact());
    key["compare"]["normalize_nfc"] = json!(true);
    let data = format!("id\n{digits}ế\n{digits}e\u{302}\u{301}\n");
    let report = run(&data, "id\nunused\n", vec![compare(&[key], &[], "all")]);
    assert_eq!(report.terminal, Terminal::Failed(Failure::DuplicateKey));
    let rows = report
        .first_rows
        .duplicate_key_rows(&id("compare"))
        .unwrap();
    assert_eq!(rows.lines, [2, 3]);
    assert!(rows.keys[0][0].ends_with('ế'));
    assert!(rows.keys[1][0].ends_with("e\u{302}\u{301}"));
}

#[test]
fn legacy_join_refuses_compare_key_fields() {
    let join = typed::typed_join(
        "join",
        ["orders", "customers"],
        &[(["id", "id"], exact(), false)],
        ["keep", "refuse"],
        None,
        ["out", "kept"],
    );
    let original = run("id\n0042\n", "id\n42\n", vec![join.clone()]);
    assert_eq!(original.terminal, Terminal::Succeeded);
    for field in ["normalize_nfc", "ignore_leading_zeros"] {
        let mut with_rule = join.clone();
        with_rule["inputs"]["options"]["value"]["value"]["pairs"][0]["compare"][field] =
            json!(true);
        let report = run("id\n0042\n", "id\n42\n", vec![with_rule]);
        assert_eq!(
            report.terminal,
            Terminal::Rejected(Failure::InvalidWorkflow)
        );
    }
}
