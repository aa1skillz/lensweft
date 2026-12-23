//! csv.read v1 for the scoped read runtime. Only the host admits a source,
//! validates the action and publishes its complete output.
pub mod host;
pub mod ordering;
mod parser;
pub mod transform;

use super::{execute_csv, Bound, ReadError, ReadRequest, MAX_BYTES};
use crate::limits::{Quantity, MAX_TABLE_CELLS, MAX_TABLE_COLUMNS, MAX_TABLE_FILE_BYTES};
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
    table(bytes, check)
}

/// `parse` for a run, which reads files of a normal size.
pub(crate) fn parse_file(
    bytes: &[u8],
    check: &dyn Fn() -> Result<(), ReadError>,
) -> Result<DataTable, ReadError> {
    check()?;
    Quantity::FileBytes.within(bytes.len() as u64, MAX_TABLE_FILE_BYTES)?;
    table(bytes, check)
}

fn table(bytes: &[u8], check: &dyn Fn() -> Result<(), ReadError>) -> Result<DataTable, ReadError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ReadError::InvalidUtf8)?;
    let mut records = parser::checked_records(text, MAX_TABLE_COLUMNS, check);
    let columns = match records.next().ok_or(ReadError::InvalidCsv)?.1 {
        Ok(columns) => columns,
        Err(parser::Failure::Syntax) => return Err(ReadError::InvalidCsv),
        Err(parser::Failure::Wide(width)) => {
            Quantity::TableColumns.within(width as u64, MAX_TABLE_COLUMNS)?;
            return Err(ReadError::InvalidCsv);
        }
        Err(parser::Failure::Check(reason)) => return Err(reason),
    };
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
    // Room for every line at once: growing would hold a second copy of the list.
    let mut lines = 0;
    for part in bytes.chunks(64 * 1024) {
        check()?;
        lines += part.iter().filter(|byte| **byte == b'\n').count();
    }
    let mut rows = Vec::with_capacity(lines.min(MAX_TABLE_CELLS / columns.len()));
    let mut size = columns.len();
    for (line, record) in records {
        let cells = match record {
            Ok(cells) if cells.len() == columns.len() => cells,
            Err(parser::Failure::Check(reason)) => return Err(reason),
            _ => return Err(ReadError::InvalidCsv),
        };
        size += cells.len();
        if size > MAX_TABLE_CELLS {
            // Only count from here on, to say how large the table is.
            rows = Vec::new();
            continue;
        }
        rows.push(Row {
            line,
            cells: cells.into(),
        });
    }
    check()?;
    Quantity::TableCells.within(size as u64, MAX_TABLE_CELLS)?;
    rows.shrink_to_fit();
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
