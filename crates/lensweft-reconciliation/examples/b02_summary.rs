//! Review exception totals on the two embedded Studio tables only.
//! cargo run --locked --offline -p lensweft-reconciliation --example b02_summary -- --duplicates
use lensweft_reconciliation::{reconcile, Outcome};
use serde_json::json;
use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let include: fn(Outcome) -> bool = match (args.next(), args.next()) {
        (None, None) => |_| true,
        (Some(flag), None) if flag == "--duplicates" => |outcome| {
            matches!(
                outcome,
                Outcome::DuplicateInvoice | Outcome::DuplicatePayment | Outcome::DuplicateBoth
            )
        },
        (Some(flag), None) if flag == "--missing" => {
            |outcome| matches!(outcome, Outcome::MissingPayment | Outcome::OrphanPayment)
        }
        (Some(flag), None) if flag == "--differences" => |outcome| outcome == Outcome::Difference,
        _ => {
            eprintln!("Usage: b02_summary [--duplicates | --missing | --differences]");
            return ExitCode::FAILURE;
        }
    };
    let (invoices, payments) = lensweft_runtime::csv::invoice_sample().expect("embedded tables");
    let report = reconcile(&invoices, &payments, "0.01").expect("synthetic B02 report");
    let summary = report.exception_summary(include).expect("synthetic totals");
    println!(
        "{}",
        json!({
            "groups": summary.groups,
            "invoice_rows": summary.invoice_rows,
            "payment_rows": summary.payment_rows,
            "invoice_total": summary.totals.invoices.to_string(),
            "payment_total": summary.totals.payments.to_string(),
            "net_difference": summary.totals.difference.to_string(),
        })
    );
    ExitCode::SUCCESS
}
