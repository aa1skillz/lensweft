//! A table as the exact bytes of a CSV file or of an Excel workbook. Pure:
//! nothing here opens, looks for or creates a file. The host gives the place
//! for the bytes and says whether the work may go on.
mod comparison;
mod sheet;
pub use comparison::{write_comparison_workbook, ComparisonWorkbook, WorkbookLanguage};
pub use sheet::{write_workbook, CellKind, SheetError};

use crate::csv::{DataTable, Delimiter};
use std::io::{self, Write};

/// The whole table with its header, as UTF-8 with a mark, so that Excel reads
/// the letters right. Every cell stays as it is. The result counts the cells
/// that a spreadsheet application could run as a formula.
pub fn write_csv(
    table: &DataTable,
    delimiter: Delimiter,
    out: &mut impl Write,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<usize> {
    out.write_all(b"\xef\xbb\xbf")?;
    let header = table.columns().map(|column| column.name);
    let mut formulas = write_record(header, delimiter, out, check)?;
    for row in table.rows() {
        let cells = row.cells().iter().map(String::as_str);
        formulas += write_record(cells, delimiter, out, check)?;
    }
    out.flush()?;
    Ok(formulas)
}

/// One line of a CSV file, and how many of its cells could run as a formula.
pub fn write_record<'a>(
    fields: impl IntoIterator<Item = &'a str>,
    delimiter: Delimiter,
    out: &mut impl Write,
    check: &dyn Fn() -> io::Result<()>,
) -> io::Result<usize> {
    let separator = delimiter.id().as_bytes()[0];
    let mut formulas = 0;
    for (index, text) in fields.into_iter().enumerate() {
        check()?;
        formulas += usize::from(formula_like(text));
        if index > 0 {
            out.write_all(&[separator])?;
        }
        let bytes = text.as_bytes();
        // Quote empty fields too, so that a one-column empty row is not skipped
        // as a blank record by the CSV reader.
        let mut quoted = bytes.is_empty();
        for chunk in bytes.chunks(16 * 1024) {
            check()?;
            if chunk
                .iter()
                .any(|&byte| matches!(byte, b'"' | b'\r' | b'\n') || byte == separator)
            {
                quoted = true;
                break;
            }
        }
        if quoted {
            out.write_all(b"\"")?;
        }
        for chunk in bytes.chunks(16 * 1024) {
            check()?;
            if quoted {
                let mut parts = chunk.split(|byte| *byte == b'"');
                out.write_all(parts.next().expect("split always yields a part"))?;
                for part in parts {
                    out.write_all(b"\"\"")?;
                    out.write_all(part)?;
                }
            } else {
                out.write_all(chunk)?;
            }
        }
        if quoted {
            out.write_all(b"\"")?;
        }
    }
    out.write_all(b"\r\n")?;
    Ok(formulas)
}

fn formula_like(text: &str) -> bool {
    match text.strip_prefix(['+', '-']) {
        Some(rest) => !plain_number(rest),
        None => text.starts_with(['=', '@', '\t', '\r']),
    }
}

/// Digits with decimal or group marks and an optional exponent. No spreadsheet
/// can run that. A second sign or any other character makes it an expression.
fn plain_number(unsigned: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    mantissa.bytes().any(|byte| byte.is_ascii_digit())
        && mantissa
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b','))
        && exponent.is_none_or(|text| digits(text.strip_prefix(['+', '-']).unwrap_or(text)))
}

#[cfg(test)]
mod tests;
