//! Configurable preview over synthetic tables only. No input or output paths.
use lensweft_runtime::csv::{
    invoice_sample,
    transform::{select, Filter, Mapping, Test},
};
use serde_json::{json, Value};
use std::{env, process::ExitCode};

const USAGE: &str = "Usage: table_view (invoices|payments) --map SOURCE TARGET ... [--eq|--ne|--prefix SOURCE LITERAL] ...";

fn preview(args: &[String]) -> Result<Value, String> {
    let (sample, clauses) = args.split_first().ok_or(USAGE)?;
    let (invoices, payments) = invoice_sample().map_err(|e| format!("Sample error: {e:?}"))?;
    let input = match sample.as_str() {
        "invoices" => invoices,
        "payments" => payments,
        _ => return Err(USAGE.into()),
    };
    let mut mappings = Vec::new();
    let mut filters = Vec::new();
    for clause in clauses.chunks(3) {
        let [flag, source, value] = clause else {
            return Err(USAGE.into());
        };
        let test = match flag.as_str() {
            "--map" => {
                mappings.push(Mapping {
                    source,
                    target: value,
                });
                continue;
            }
            "--eq" => Test::Equal(value),
            "--ne" => Test::NotEqual(value),
            "--prefix" => Test::StartsWith(value),
            _ => return Err(USAGE.into()),
        };
        filters.push(Filter { source, test });
    }
    let view = select(&input, &mappings, &filters, || Ok(()))
        .map_err(|e| format!("Selection error: {e:?}"))?;
    let columns: Vec<_> = view
        .columns()
        .iter()
        .map(|col| {
            json!({
                "source": col.source_index, "name": col.output.name
            })
        })
        .collect();
    let rows: Vec<_> = view
        .rows()
        .iter()
        .map(|row| {
            json!({
                "source": row.source_index, "line": row.end_line, "cells": row.cells()
            })
        })
        .collect();
    Ok(json!({"sample":sample, "columns":columns, "rows":rows}))
}

fn main() -> ExitCode {
    let args: Result<Vec<_>, _> = env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect();
    match args
        .map_err(|_| USAGE.to_string())
        .and_then(|args| preview(&args))
    {
        Ok(snapshot) => {
            println!("{snapshot}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_preview_keeps_distinct_duplicate_source_rows() {
        let args = [
            "payments",
            "--map",
            "amount",
            "Số tiền",
            "--eq",
            "invoice_id",
            "I05",
        ]
        .map(String::from);
        assert_eq!(
            preview(&args).unwrap(),
            json!({
                "sample":"payments", "columns":[{"source":1, "name":"Số tiền"}],
                "rows":[
                    {"source":4, "line":6, "cells":["50.00"]},
                    {"source":5, "line":7, "cells":["50.00"]}
                ]
            })
        );
    }

    #[test]
    fn no_partial_results_or_path_inputs() {
        for command in [
            "invoices.csv --map amount cost",
            "invoices --map amount cost --eq status active",
            "invoices --map amount cost --ne amount",
            "invoices --map amount cost --write out filename",
            "payments --prefix invoice_id I",
        ] {
            let args: Vec<_> = command.split_whitespace().map(String::from).collect();
            assert!(preview(&args).is_err());
        }
    }
}
