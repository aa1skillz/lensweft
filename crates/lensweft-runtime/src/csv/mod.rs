//! csv.read v1 for the scoped read runtime. Only the host admits a source,
//! validates the action and publishes its complete output.
pub mod host;
pub mod ordering;
mod parser;
mod preview;
pub use preview::{check_held, check_selected, CsvPreview, EncodingReason};
pub mod transform;

use super::{execute_csv, Bound, ReadError, ReadRequest, MAX_BYTES};
use crate::{
    file_encoding::{DecodeInput, FileEncoding},
    limits::{Quantity, MAX_TABLE_CELLS, MAX_TABLE_COLUMNS, MAX_TABLE_FILE_BYTES},
};
use lensweft_editor::Scalar;
pub use parser::{DataTable, Row};
use std::collections::HashSet;

/// The fixed delimiter choices for a CSV file.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Delimiter {
    #[default]
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl Delimiter {
    /// Choices in authoring order.
    pub const ALL: [Self; 4] = [Self::Comma, Self::Semicolon, Self::Tab, Self::Pipe];

    /// The stable, untranslated workflow value.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Comma => ",",
            Self::Semicolon => ";",
            Self::Tab => "\t",
            Self::Pipe => "|",
        }
    }

    /// Resolve a workflow value without guessing or matching an alias.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|value| value.id() == id)
    }

    fn character(self) -> char {
        char::from(self.id().as_bytes()[0])
    }
}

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
    table(
        text.strip_prefix('\u{feff}').unwrap_or(text),
        Delimiter::Comma,
        false,
        check,
    )
}

/// `parse` for a run, which reads files of a normal size. A delimiter that the
/// step names is used as it is. Without one, a comma that makes a single column
/// of a file that another delimiter splits is refused with that delimiter.
pub(crate) fn parse_file(
    bytes: &[u8],
    delimiter: Option<Delimiter>,
    encoding: FileEncoding,
    check: &dyn Fn() -> Result<(), ReadError>,
) -> Result<DataTable, ReadError> {
    check()?;
    Quantity::FileBytes.within(bytes.len() as u64, MAX_TABLE_FILE_BYTES)?;
    let text = encoding.decode(bytes, MAX_TABLE_FILE_BYTES, DecodeInput::Csv, check)?;
    table(
        &text,
        delimiter.unwrap_or_default(),
        delimiter.is_none(),
        check,
    )
}

fn table(
    text: &str,
    delimiter: Delimiter,
    suggest: bool,
    check: &dyn Fn() -> Result<(), ReadError>,
) -> Result<DataTable, ReadError> {
    let mut records = parser::checked_records(
        text,
        delimiter.character(),
        parser::Extent::Whole,
        MAX_TABLE_COLUMNS,
        check,
    );
    let (mut ended, first) = records.next().ok_or(ReadError::InvalidCsv)?;
    let columns = match first {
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
        // The first line is blank.
        return Err(ReadError::CsvColumnName { column: 1 });
    }
    for (at, name) in columns.iter().enumerate() {
        check()?;
        if name.trim().is_empty() || !names.insert(name) {
            return Err(ReadError::CsvColumnName { column: at + 1 });
        }
    }
    let suggestion = match columns.as_slice() {
        [only]
            if suggest
                && Delimiter::ALL
                    .into_iter()
                    .any(|other| other != delimiter && only.contains(other.character())) =>
        {
            preview::different_separator(text, delimiter, check)?
        }
        _ => None,
    };
    if let Some(suggestion) = suggestion {
        return Err(ReadError::CsvDelimiter(suggestion));
    }
    // Room for every line at once: growing would hold a second copy of the list.
    let mut lines = 0;
    let mut previous = 0;
    for part in text.as_bytes().chunks(64 * 1024) {
        check()?;
        for &byte in part {
            lines += usize::from(byte == b'\r' || (byte == b'\n' && previous != b'\r'));
            previous = byte;
        }
    }
    let mut rows = Vec::with_capacity(lines.min(MAX_TABLE_CELLS / columns.len()));
    let mut size = columns.len();
    for (line, record) in records {
        // The text of a cell can go on over several lines.
        let begins = ended + 1;
        ended = line;
        let other = |cells| ReadError::CsvRow {
            line: begins,
            cells,
            expected: columns.len(),
        };
        let cells = match record {
            Ok(cells) if cells.len() == columns.len() => cells,
            Ok(cells) => return Err(other(cells.len())),
            Err(parser::Failure::Wide(cells)) => return Err(other(cells)),
            Err(parser::Failure::Check(reason)) => return Err(reason),
            Err(parser::Failure::Syntax) => return Err(ReadError::InvalidCsv),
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
