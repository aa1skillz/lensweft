//! csv.read v1 for the scoped read runtime. Only the host admits a source,
//! validates the action and publishes its complete output.
pub mod host;
pub mod ordering;
mod parser;
pub mod transform;

use super::{execute_csv, Bound, ReadError, ReadRequest, MAX_BYTES};
use lensweft_editor::Scalar;
pub use parser::{DataTable, Row};
use std::collections::HashSet;

/// Positional identity is scoped to the immutable output snapshot.
pub struct Column<'a> {
    pub index: usize,
    pub name: &'a str,
    pub ty: Scalar,
    pub nullable: bool,
}

impl DataTable {
    pub fn columns(&self) -> impl ExactSizeIterator<Item = Column<'_>> {
        self.columns.iter().enumerate().map(|(index, name)| Column {
            index,
            name,
            ty: self.kinds[index],
            nullable: false,
        })
    }

    /// The original slice index identifies a row, even for identical records.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
}

impl Row {
    /// Non-null cells in source column order, with no inference or evaluation.
    pub fn cells(&self) -> &[String] {
        &self.cells
    }

    /// End of the physical CSV record, distinct from its snapshot index.
    pub fn end_line(&self) -> usize {
        self.line
    }
}

/// Bind exactly once through B06. Never open a path or publish intermediate rows.
pub fn execute(
    request: ReadRequest<'_>,
    slot: &mut Option<Bound<DataTable>>,
) -> Result<(), ReadError> {
    execute_csv(request, slot, parse)
}

pub(crate) fn parse(
    bytes: &[u8],
    check: &dyn Fn() -> Result<(), ReadError>,
) -> Result<DataTable, ReadError> {
    check()?;
    if bytes.len() > MAX_BYTES {
        return Err(ReadError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ReadError::InvalidUtf8)?;
    let mut records = parser::checked_records(text, check).map(|(line, record)| {
        record
            .map(|cells| Row { line, cells })
            .map_err(|error| match error {
                parser::Failure::Syntax => ReadError::InvalidCsv,
                parser::Failure::Check(reason) => reason,
            })
    });
    let columns = records.next().ok_or(ReadError::InvalidCsv)??.cells;
    let mut names = HashSet::new();
    if columns.is_empty() {
        return Err(ReadError::InvalidCsv);
    }
    for name in &columns {
        check()?;
        if name.trim().is_empty() || !names.insert(name) {
            return Err(ReadError::InvalidCsv);
        }
    }
    let mut rows = Vec::new();
    for record in records {
        let row = record?;
        if row.cells.len() != columns.len() {
            return Err(ReadError::InvalidCsv);
        }
        rows.push(row);
    }
    check()?;
    Ok(DataTable {
        kinds: vec![Scalar::Text; columns.len()],
        columns,
        rows,
    })
}

/// Fixed synthetic B02 inputs shared by Studio and the granted-read example.
pub const SAMPLE_INVOICES: &[u8] = include_bytes!("invoices-edge.csv");
pub const SAMPLE_PAYMENTS: &[u8] = include_bytes!("payments-edge.csv");

/// Parse only the two embedded samples. No file, host grant or workflow path
/// is accepted here. External CSV data still requires the scoped read host.
pub fn invoice_sample() -> Result<(DataTable, DataTable), ReadError> {
    let check = || Ok(());
    Ok((
        parse(SAMPLE_INVOICES, &check)?,
        parse(SAMPLE_PAYMENTS, &check)?,
    ))
}

#[cfg(test)]
mod tests;
