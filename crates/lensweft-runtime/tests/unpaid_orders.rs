//! One piece of work from start to end: which orders have no payment? Two
//! files are read, compared and narrowed, and the answer is written as the
//! bytes that Save as CSV gives. This says nothing about the forms or Windows.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{csv::Delimiter, runtime_v1::*, table_file::write_csv, ReadError};
use lensweft_wait::StopSignal;
use serde_json::Value as Json;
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

struct Files;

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
            "orders.csv" => Ok(ORDERS.into()),
            "payments.csv" => Ok(PAYMENTS.into()),
            path => panic!("unexpected file {path}"),
        }
    }
}

fn run(several: &str) -> RunReport {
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
        read("read_orders", "orders.csv", "orders"),
        read("read_payments", "payments.csv", "payments"),
        join,
        typed_filter("narrow", "unpaid", ["all", "keep"], &[large], "large"),
    ];
    Run {
        wire: &wire(&variables, body),
        columns: &[],
        files: &Files,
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
