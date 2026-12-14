//! Synthetic HR preflight only. No input path, Office session or PDF creation.
#[path = "../tests/support/mod.rs"]
mod support;

use lensweft_reconciliation::payroll::{preflight, Reason};
use serde_json::json;
use std::{env, process::ExitCode};

fn reason_name(reason: Reason) -> &'static str {
    match reason {
        Reason::MissingKey => "missing_key",
        Reason::InvalidKey => "invalid_key",
        Reason::DuplicateKey => "duplicate_key",
        Reason::MissingName => "missing_name",
        Reason::MissingDepartment => "missing_department",
        Reason::InvalidMonth => "invalid_month",
        Reason::InvalidAmount => "invalid_amount",
    }
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let summary = match (args.next(), args.next()) {
        (None, None) => false,
        (Some(flag), None) if flag == "--summary" => true,
        _ => {
            eprintln!("Usage: b01 [--summary]");
            return ExitCode::FAILURE;
        }
    };

    let table = support::read_fixture(include_bytes!("b01/hr-edge.csv"));
    let report = preflight(&table).expect("synthetic HR schema and totals");
    let result = if summary {
        let departments: Vec<_> = report
            .departments
            .iter()
            .map(|d| {
                json!({
                    "department": d.name, "employees": d.employees, "total": d.total.to_string()
                })
            })
            .collect();
        json!({
            "accepted": report.accepted.len(),
            "exceptions": report.exceptions.len(),
            "accepted_total": report.accepted_total.to_string(),
            "departments": departments,
        })
    } else {
        // Normalize the prediction to the Steward manifest, not an effect receipt.
        let outputs: Vec<_> = report
            .accepted
            .iter()
            .map(|e| {
                json!({
                    "employee_id": e.employee_id, "name": e.name, "start_month": e.start_month,
                    "department": e.department, "amount": e.amount_text,
                    "pdf_name": format!("{}.pdf", e.employee_id),
                })
            })
            .collect();
        let exceptions: Vec<_> = report
            .exceptions
            .iter()
            .map(|e| {
                json!({
                    "row": e.row + 1, "reason": reason_name(e.reason)
                })
            })
            .collect();
        json!({ "outputs": outputs, "exceptions": exceptions })
    };
    println!("{result}");
    ExitCode::SUCCESS
}
