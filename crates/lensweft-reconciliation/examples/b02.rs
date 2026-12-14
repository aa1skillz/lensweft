//! Synthetic B02 demo. Only the embedded R3 and Steward fixtures are admitted.
#[path = "../tests/support/mod.rs"]
mod support;

use lensweft_reconciliation::{reconcile, Group, Outcome, Totals};
use serde_json::json;
use std::{env, process::ExitCode};
use support::read_fixture;

// A caller can direct each synthetic partition to its own file. The demo
// accepts no paths and has no authority to persist production results.
fn print_partition(groups: &[Group<'_>], totals: Totals) {
    let rows: Vec<_> = groups
        .iter()
        .map(|g| {
            json!({
                "invoice_id": g.invoice_id,
                "outcome": format!("{:?}", g.outcome),
                "invoice_rows": g.invoices.iter().map(|r| r.row).collect::<Vec<_>>(),
                "payment_rows": g.payments.iter().map(|r| r.row).collect::<Vec<_>>(),
                "invoice_total": g.totals.invoices.to_string(),
                "payment_total": g.totals.payments.to_string(),
                "net_difference": g.totals.difference.to_string(),
            })
        })
        .collect();
    println!(
        "{}",
        json!({
            "groups": rows,
            "invoice_total": totals.invoices.to_string(),
            "payment_total": totals.payments.to_string(),
            "net_difference": totals.difference.to_string(),
        })
    );
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).peekable();
    let edge = args.next_if(|flag| flag == "--edge").is_some();
    let partition = match (args.next(), args.next()) {
        (None, None) => None,
        (Some(flag), None) if flag == "--matched" => Some(true),
        (Some(flag), None) if flag == "--exceptions" => Some(false),
        _ => {
            eprintln!("Usage: b02 [--edge] [--matched | --exceptions]");
            return ExitCode::FAILURE;
        }
    };
    let (invoices, payments) = if edge {
        // The same fixed, in-memory pair as Studio. This API takes no bytes
        // or path from the caller; it cannot admit external CSV data.
        lensweft_runtime::csv::invoice_sample().expect("validated bundled synthetic pair")
    } else {
        (
            read_fixture(include_bytes!("b02/invoices.csv")),
            read_fixture(include_bytes!("b02/payments.csv")),
        )
    };
    let report = reconcile(&invoices, &payments, "0.01").unwrap();
    if let Some(matched) = partition {
        if matched {
            print_partition(&report.matched, report.matched_totals);
        } else {
            print_partition(&report.exceptions, report.exception_totals);
        }
    } else if edge {
        let matched: Vec<_> = report.matched.iter().map(|g| g.invoice_id).collect();
        let exceptions: Vec<_> = report
            .exceptions
            .iter()
            .map(|g| {
                let reason = match g.outcome {
                    Outcome::Difference => {
                        return json!({
                            "invoice_id": g.invoice_id, "reason": "difference",
                            "difference": g.totals.difference.to_string()
                        })
                    }
                    Outcome::DuplicateInvoice => "duplicate_invoice",
                    Outcome::DuplicatePayment => "duplicate_payment",
                    Outcome::DuplicateBoth => "duplicate_both",
                    Outcome::MissingPayment => "missing_payment",
                    Outcome::OrphanPayment => "orphan_payment",
                    Outcome::Matched => unreachable!("match in exception list"),
                };
                json!({"invoice_id": g.invoice_id, "reason": reason})
            })
            .collect();
        println!(
            "{}",
            json!({
                "matched": matched, "exceptions": exceptions,
                "invoice_total": report.totals.invoices.to_string(),
                "payment_total": report.totals.payments.to_string(),
                "net_difference": report.totals.difference.to_string()
            })
        );
    } else {
        println!("B02 invoice reconciliation (tolerance 0.01)");
        for group in report.matched.iter().chain(&report.exceptions) {
            let t = &group.totals;
            println!(
                "{} {:?}  invoice={} payment={} difference={}",
                group.invoice_id, group.outcome, t.invoices, t.payments, t.difference
            );
        }
        for (label, t) in [
            ("Matched", &report.matched_totals),
            ("Exceptions", &report.exception_totals),
            ("Source", &report.totals),
        ] {
            println!(
                "{label} totals: invoices={} payments={} difference={}",
                t.invoices, t.payments, t.difference
            );
        }
    }
    ExitCode::SUCCESS
}
