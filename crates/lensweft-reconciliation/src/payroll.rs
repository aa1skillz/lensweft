//! B01 supplemental HR preflight. This stricter, whole-group duplicate policy
//! does not replace the original first-wins fixture. No Office or PDF effects.
use super::{money, sum};
use lensweft_runtime::csv::DataTable;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidSchema,
    Overflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    MissingKey,
    InvalidKey,
    DuplicateKey,
    MissingName,
    MissingDepartment,
    InvalidMonth,
    InvalidAmount,
}

/// Zero-based source row, not a physical line number. No cell data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exception {
    pub row: usize,
    pub reason: Reason,
}

/// Borrow original spelling (including money) for exact-text projections.
/// Sensitive fields must not be logged or treated as executable expressions.
pub struct Employee<'a> {
    pub row: usize,
    pub employee_id: &'a str,
    pub name: &'a str,
    pub start_month: &'a str,
    pub department: &'a str,
    pub amount_text: &'a str,
    pub amount: Decimal,
}

pub struct Department<'a> {
    pub name: &'a str,
    pub employees: usize,
    pub total: Decimal,
}

pub struct Report<'a> {
    pub accepted: Vec<Employee<'a>>,
    pub exceptions: Vec<Exception>,
    /// Only accepted employees contribute, in exact department-name order.
    pub departments: Vec<Department<'a>>,
    pub accepted_total: Decimal,
}

fn valid_month(value: &str) -> bool {
    let Some((month, year)) = value.split_once('/') else {
        return false;
    };
    month.len() == 2
        && year.len() == 4
        && year != "0000"
        && month
            .bytes()
            .chain(year.bytes())
            .all(|b| b.is_ascii_digit())
        && ("01"..="12").contains(&month)
}

/// Preflight a complete snapshot before filtering, so a bad or hidden row
/// cannot turn a duplicate into an apparently unique ID. Both partitions
/// retain input order. Each rejected row records its first blocking reason:
/// key, duplicate group, name, department, month, then amount. Invalid schema
/// or unrepresentable totals reject the report as a whole.
pub fn preflight(table: &DataTable) -> Result<Report<'_>, Error> {
    let column = |name: &str| {
        table
            .columns()
            .find(|c| c.name == name)
            .map(|c| c.index)
            .ok_or(Error::InvalidSchema)
    };
    if table.columns().len() != 5 {
        return Err(Error::InvalidSchema);
    }
    let id = column("employee_id")?;
    let name = column("name")?;
    let start = column("start_month")?;
    let department = column("department")?;
    let amount = column("amount")?;

    let mut counts = BTreeMap::new();
    for record in table.rows() {
        *counts.entry(record.cells()[id].as_str()).or_insert(0usize) += 1;
    }

    let mut accepted = Vec::new();
    let mut exceptions = Vec::new();
    let mut groups = BTreeMap::<&str, Vec<Decimal>>::new();
    for (row, record) in table.rows().iter().enumerate() {
        let cells = record.cells();
        let employee_id = cells[id].as_str();
        let reason = if employee_id.trim().is_empty() {
            Reason::MissingKey
        } else if employee_id.len() != 6 || !employee_id.bytes().all(|b| b.is_ascii_digit()) {
            Reason::InvalidKey
        } else if counts[employee_id] > 1 {
            Reason::DuplicateKey
        } else if cells[name].trim().is_empty() {
            Reason::MissingName
        } else if cells[department].trim().is_empty() {
            Reason::MissingDepartment
        } else if !valid_month(&cells[start]) {
            Reason::InvalidMonth
        } else if let Some(value) = money(&cells[amount]) {
            groups.entry(&cells[department]).or_default().push(value);
            accepted.push(Employee {
                row,
                employee_id,
                name: &cells[name],
                start_month: &cells[start],
                department: &cells[department],
                amount_text: &cells[amount],
                amount: value,
            });
            continue;
        } else {
            Reason::InvalidAmount
        };
        exceptions.push(Exception { row, reason });
    }

    let accepted_total = sum(accepted.iter().map(|e| e.amount)).map_err(|_| Error::Overflow)?;
    let mut departments = Vec::with_capacity(groups.len());
    for (name, values) in groups {
        departments.push(Department {
            name,
            employees: values.len(),
            total: sum(values.into_iter()).map_err(|_| Error::Overflow)?,
        });
    }
    Ok(Report {
        accepted,
        exceptions,
        departments,
        accepted_total,
    })
}
