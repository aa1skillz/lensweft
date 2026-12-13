//! Read-only adapter for the supplemental B03 fixture, not a product schema.
#[path = "../../../crates/lensweft-runtime/src/csv/parser.rs"]
mod csv;
#[cfg(test)]
mod inspection;
mod read;

use read::{DataTable, Issue, Rejected, Row};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::{env, fs, io};

const HEADER: [&str; 5] = [
    "invoice_id",
    "employee_id",
    "reporting_month",
    "start_month",
    "amount",
];

fn digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

fn valid_month(s: &str) -> bool {
    s.split_once('-').is_some_and(|(year, month)| {
        year.len() == 4
            && digits(year)
            && month.len() == 2
            && digits(month)
            && ("01"..="12").contains(&month)
    })
}

fn cents(s: &str) -> Option<i128> {
    let (whole, fraction) = s.strip_prefix('-').unwrap_or(s).split_once('.')?;
    if !(1..=16).contains(&whole.len())
        || fraction.len() != 2
        || !digits(whole)
        || !digits(fraction)
    {
        return None;
    }
    s.replace('.', "").parse().ok()
}

#[derive(Default)]
struct Batch {
    invoices: HashMap<String, (Vec<String>, String, usize)>,
    totals: BTreeMap<(String, String), i128>,
    errors: Vec<Value>,
}

impl Batch {
    fn report(&mut self, name: &str, result: Result<DataTable, Rejected>) {
        match result {
            Ok(table) => self.validate(name, table.columns, table.rows.into_iter().map(Ok)),
            Err(Rejected::Records { columns, records }) => self.validate(name, columns, records),
            Err(Rejected::Header(issue)) => self.issue(name, issue),
        }
    }

    fn issue(&mut self, name: &str, issue: Issue) {
        let (line, reason) = issue.location();
        self.errors.push(json!([name, line, reason]));
    }

    fn validate(
        &mut self,
        name: &str,
        columns: Vec<String>,
        records: impl IntoIterator<Item = Result<Row, Issue>>,
    ) {
        if columns != HEADER {
            return self.issue(name, Issue::Header);
        }
        for record in records {
            let Row { line, cells: row } = match record {
                Ok(row) => row,
                Err(issue) => {
                    self.issue(name, issue);
                    continue;
                }
            };
            if row.iter().any(String::is_empty) {
                self.errors
                    .push(json!([name, line, "missing or extra field"]));
                continue;
            }
            if !valid_month(&row[2]) {
                self.errors.push(json!([name, line, "reporting_month"]));
                continue;
            }
            let Some(amount) = cents(&row[4]) else {
                self.errors.push(json!([name, line, "amount"]));
                continue;
            };
            let id = &row[0];
            if let Some((original, file, first)) = self.invoices.get(id) {
                let reason = if original == &row {
                    "duplicate"
                } else {
                    "conflict"
                };
                self.errors
                    .push(json!([name, line, reason, id, [file, first]]));
                continue;
            }
            *self
                .totals
                .entry((row[1].clone(), row[2].clone()))
                .or_default() += amount;
            self.invoices
                .insert(id.clone(), (row, name.to_owned(), line));
        }
    }

    fn output(self) -> Value {
        if !self.errors.is_empty() {
            return json!([null, self.errors]);
        }
        let rows: Vec<_> = self
            .totals
            .into_iter()
            .map(|((employee, month), total)| {
                let sign = if total < 0 { "-" } else { "" };
                let n = total.unsigned_abs();
                (employee, month, format!("{sign}{}.{:02}", n / 100, n % 100))
            })
            .collect();
        json!([rows, []])
    }
}

fn read_file(path: &Path) -> io::Result<Result<DataTable, Rejected>> {
    let deadline = Instant::now() + Duration::from_secs(30);
    read::execute_v1(fs::File::open(path)?, || {
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    })
}

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let folder = args.next().ok_or(io::ErrorKind::InvalidInput)?;
    if folder == "--csv-read-v1" {
        let path = args.next().ok_or(io::ErrorKind::InvalidInput)?;
        let output = match read_file(Path::new(&path))? {
            Ok(table) => {
                let rows: Vec<_> = table.rows.into_iter().map(|row| row.cells).collect();
                json!({"table": {"columns": table.columns, "rows": rows}})
            }
            Err(Rejected::Header(issue)) => json!({"errors": [issue.location()]}),
            Err(Rejected::Records { records, .. }) => {
                let errors: Vec<_> = records
                    .into_iter()
                    .filter_map(Result::err)
                    .map(|issue| issue.location())
                    .collect();
                json!({"errors": errors})
            }
        };
        println!("{output}");
        return Ok(());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(&folder)? {
        let name = entry?
            .file_name()
            .into_string()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        if name.ends_with(".csv") {
            names.push(name);
        }
    }
    names.sort();
    let mut batch = Batch::default();
    for name in names {
        batch.report(&name, read_file(&Path::new(&folder).join(&name))?);
    }
    println!("{}", batch.output());
    Ok(())
}
