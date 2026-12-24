//! One piece of work from start to end: which orders have no payment? Two
//! files are read, compared and narrowed, and the answer is written as the
//! bytes that Save as CSV gives. This says nothing about the forms or Windows.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{
    csv::Delimiter,
    runtime_v1::*,
    table_file::{write_csv, write_workbook, CellKind},
    ReadError,
};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use tables::*;
use typed::*;

const ORDERS: &str = "\u{feff}Order,Customer,Amount\n\
    DH-001,Nguyễn Văn An,1.250.000\n\
    DH-002,Trần Thị Bình,480.000\n\
    DH-003,\"Lê, Hoàng\",2.000.000\n\
    DH-004,Phạm Dung,990.000\n\
    DH-005,Đỗ Minh,3.100.000\n";
/// DH-001 is paid in two parts, DH-002 has spaces around its number, and
/// DH-099 has no order.
const PAYMENTS: &str = "Date,For order,Paid\n\
    2026-12-01,DH-001,1.000.000\n\
    2026-12-02, dh-002 ,480.000\n\
    2026-12-03,DH-099,70.000\n\
    2026-12-09,DH-001,250.000\n";

/// The content of the two files.
struct Files(Vec<u8>, Vec<u8>);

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
        match read.path {
            "orders.csv" | "orders.xlsx" => Ok(self.0.clone()),
            "payments.csv" => Ok(self.1.clone()),
            path => panic!("unexpected file {path}"),
        }
    }
}

fn run(several: &str) -> RunReport {
    let orders = read("read_orders", "orders.csv", "orders");
    run_on(orders, &Files(ORDERS.into(), PAYMENTS.into()), several)
}

fn run_on(read_orders: Json, files: &Files, several: &str) -> RunReport {
    let join: Json = typed_join(
        "compare",
        ["orders", "payments"],
        &[(["Order", "For order"], [text(true), text(true)], true)],
        ["leave_out", several],
        None,
        ["paid", "unpaid"],
    );
    // A typed number is kept in the plain form, whatever the cells look like.
    let amount = number(",", ".");
    let large = rule("unpaid", "Amount", &amount, "ge", &[typed("1000000")]);
    let variables = [
        ("orders", "DataTable", "local"),
        ("payments", "DataTable", "local"),
        ("paid", "DataTable", "output"),
        ("unpaid", "DataTable", "output"),
        ("large", "DataTable", "output"),
    ];
    let body = vec![
        read_orders,
        read("read_payments", "payments.csv", "payments"),
        join,
        typed_filter("narrow", "unpaid", ["all", "keep"], &[large], "large"),
    ];
    Run {
        wire: &wire(&variables, body),
        columns: &[],
        files,
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

fn saved(report: &RunReport, name: &str) -> String {
    let mut outputs = report.outputs.iter();
    let Some((_, Value::Table(table))) = outputs.find(|(key, _)| key.as_str() == name) else {
        panic!("no table in {name}: {:?}", report.terminal);
    };
    let mut bytes = Vec::new();
    write_csv(table, Delimiter::Comma, &mut bytes, &|| Ok(())).unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn orders_without_a_payment_are_found_and_saved() {
    for several in ["first", "every"] {
        let report = run(several);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(
            saved(&report, "unpaid"),
            "\u{feff}Order,Customer,Amount\r\n\
             DH-003,\"Lê, Hoàng\",2.000.000\r\n\
             DH-004,Phạm Dung,990.000\r\n\
             DH-005,Đỗ Minh,3.100.000\r\n"
        );
        assert_eq!(
            saved(&report, "large"),
            "\u{feff}Order,Customer,Amount\r\n\
             DH-003,\"Lê, Hoàng\",2.000.000\r\n\
             DH-005,Đỗ Minh,3.100.000\r\n"
        );
        let rows = output(&report, "paid").len() - 1;
        assert_eq!(rows, if several == "first" { 2 } else { 3 });
    }
}

#[test]
fn an_order_paid_in_two_parts_stops_a_join_that_wants_one_partner() {
    let report = run("refuse");
    assert_eq!(report.terminal, Terminal::Failed(Failure::DuplicateKey));
    assert!(report.outputs.is_empty());
}

/// The files of the next month have more columns, in another order. The steps
/// look for names, so nothing has to be set again.
#[test]
fn the_same_workflow_takes_the_files_of_the_next_month() {
    let orders = "Shop,Amount,Order,Customer\nHuế,1.500.000,DH-101,An\nVinh,20.000,DH-102,Bình\n";
    let payments = "For order,Note,Paid,Date\nDH-102,,20.000,2027-01-04\n";
    let files = Files(orders.into(), payments.into());
    let read_orders = || read("read_orders", "orders.csv", "orders");
    let report = run_on(read_orders(), &files, "refuse");
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(
        saved(&report, "unpaid"),
        "\u{feff}Shop,Amount,Order,Customer\r\nHuế,1.500.000,DH-101,An\r\n"
    );

    // A column that a step needs is gone: the run says which one.
    let files = Files(orders.replace("Amount", "Total").into(), payments.into());
    let report = run_on(read_orders(), &files, "refuse");
    assert_eq!(report.terminal, Terminal::Failed(Failure::MissingColumn));
    assert_eq!(report.refused_column.as_deref(), Some("Amount"));
    assert!(report.outputs.is_empty());
}

/// The orders come as a workbook. Only the step that reads them is another one.
#[test]
fn orders_from_a_workbook_give_the_same_answer() {
    // The library has no way to make a table by hand, so a run reads it.
    let files = Files(ORDERS.into(), PAYMENTS.into());
    let report = run_on(read("read_orders", "orders.csv", "orders"), &files, "first");
    let mut outputs = report.outputs.iter();
    let Some((_, Value::Table(orders))) = outputs.find(|(key, _)| key.as_str() == "unpaid") else {
        panic!("a table");
    };
    let mut book = std::io::Cursor::new(Vec::new());
    write_workbook(
        orders,
        &[CellKind::Text; 3],
        "Tháng 12",
        &mut book,
        &|| Ok(()),
    )
    .unwrap();
    let path = literal("FilePath", serde_json::json!("orders.xlsx"));
    let mut read_orders = read_from("read_orders", "excel.read_file", path, "orders");
    read_orders["inputs"]["sheet"] = literal("Text", serde_json::json!("Tháng 12"));
    let files = Files(book.into_inner(), PAYMENTS.into());
    let report = run_on(read_orders, &files, "first");
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(saved(&report, "unpaid"), saved(&run("first"), "unpaid"));
}

/// A form declares the tables of its step as Local. The last ones are still the
/// answer of the workflow; those that a later step reads are only on the way.
#[test]
fn a_table_that_no_step_reads_is_a_result_without_being_an_output() {
    let files = Files(ORDERS.into(), PAYMENTS.into());
    let join = |several| {
        typed_join(
            "compare",
            ["orders", "payments"],
            &[(["Order", "For order"], [text(true), text(true)], true)],
            ["leave_out", several],
            None,
            ["paid", "unpaid"],
        )
    };
    let large = rule("unpaid", "Amount", &number(",", "."), "ge", &[typed("1")]);
    let filter = typed_filter("narrow", "unpaid", ["all", "keep"], &[large], "large");
    let in_a_loop = json!({"id": "each", "kind": "for_each",
        "items": "unpaid",
        "item": "row", "body": [filter.clone()]});
    for (last, expected) in [
        (None, &["paid", "unpaid"][..]),
        (Some(filter), &["paid", "large"]),
        // The rows of the last round only are nobody's answer.
        (Some(in_a_loop), &["paid"]),
    ] {
        let mut variables = vec![
            ("orders", "DataTable", "local"),
            ("payments", "DataTable", "local"),
            ("paid", "DataTable", "local"),
            ("unpaid", "DataTable", "local"),
            ("large", "DataTable", "local"),
        ];
        if last.as_ref().is_some_and(|step| step["kind"] == "for_each") {
            variables.push(("row", "Text", "local"));
        }
        let mut body = vec![
            read("read_orders", "orders.csv", "orders"),
            read("read_payments", "payments.csv", "payments"),
            join("every"),
        ];
        body.extend(last);
        let run = |body: Vec<Json>| {
            Run {
                wire: &wire(&variables, body),
                columns: &[],
                files: &files,
                stop: &StopSignal::default(),
                inputs: HashMap::new(),
            }
            .report()
        };
        let report = run(body.clone());
        assert_eq!(report.terminal, Terminal::Succeeded);
        let names: Vec<_> = report.outputs.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(names, expected);
        // A run that fails gives nothing.
        body[2] = join("refuse");
        let report = run(body);
        assert_eq!(report.terminal, Terminal::Failed(Failure::DuplicateKey));
        assert!(report.outputs.is_empty());
    }
}
