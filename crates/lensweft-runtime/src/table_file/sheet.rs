//! A new workbook with one sheet. The first row has the names of the columns.
//! Text is always text: no cell of it can run as a formula.
use crate::{
    csv::DataTable,
    limits::{Excess, Quantity, MAX_TABLE_FILE_BYTES},
    workbook::{MAX_COLUMN, MAX_ROW, MAX_UNPACKED_CELLS},
};
use lensweft_editor::{Date, Scalar};
use std::io::{self, BufWriter, Seek, Write};
use zip::{write::SimpleFileOptions, ZipWriter};

/// Excel's own limit for the text of one cell, in UTF-16 units.
const MAX_CELL: usize = 32_767;
const MAX_SHEET_NAME: usize = 31;
/// Excel keeps no more digits of a number.
const MAX_DIGITS: usize = 15;
const DECLARATION: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

/// What Excel sees in the cells of one column.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CellKind {
    /// Exactly the text of the cell.
    Text,
    /// A plain decimal such as -12.5 becomes a number.
    Number,
    /// `yyyy-MM-dd` becomes a date.
    Date,
}

impl CellKind {
    /// Without a choice of the user, only a whole number is a number.
    pub fn of(kind: Scalar) -> Self {
        match kind {
            Scalar::Integer => Self::Number,
            Scalar::Date => Self::Date,
            _ => Self::Text,
        }
    }
}

#[derive(Debug)]
pub enum SheetError {
    /// Not a name that Excel allows for a sheet.
    Name,
    /// Not one kind for each column.
    Kinds,
    /// More rows or columns than a sheet has.
    Sheet,
    /// The text of a cell is longer than Excel allows. Rows count from the
    /// header, which is 0.
    Cell {
        row: usize,
        column: usize,
    },
    /// A step of a workflow could not read this file again.
    OverLimit(Excess),
    Io(io::Error),
}

impl From<io::Error> for SheetError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<zip::result::ZipError> for SheetError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Io(error.into())
    }
}

/// The same table always gives the same bytes. A cell that is no number or no
/// date in a column of that kind stays text, and the result counts such cells.
/// An empty cell stays empty and is not counted.
///
/// After an error `out` can hold a damaged workbook that still opens as an
/// archive: write to a temporary file and throw it away. A step that reads the
/// workbook does not see empty rows at the end of the table.
pub fn write_workbook(
    table: &DataTable,
    kinds: &[CellKind],
    sheet: &str,
    out: impl Write + Seek,
    check: &dyn Fn() -> io::Result<()>,
) -> Result<usize, SheetError> {
    if !is_sheet_name(sheet) {
        return Err(SheetError::Name);
    }
    if kinds.len() != table.columns.len() {
        return Err(SheetError::Kinds);
    }
    if table.rows.len() >= MAX_ROW as usize || kinds.len() > MAX_COLUMN as usize {
        return Err(SheetError::Sheet);
    }
    check()?;
    let mut zip = ZipWriter::new(out);
    // No time of day, or the same table would give other bytes each time.
    let options = SimpleFileOptions::default();
    let mut name = String::new();
    escape(sheet, &mut name);
    for (part, content) in [
        ("[Content_Types].xml", CONTENT_TYPES.to_owned()),
        ("_rels/.rels", PACKAGE.to_owned()),
        ("xl/workbook.xml", WORKBOOK.replace("{name}", &name)),
        ("xl/_rels/workbook.xml.rels", PARTS.to_owned()),
        ("xl/styles.xml", STYLES.to_owned()),
    ] {
        zip.start_file(part, options)?;
        zip.write_all(DECLARATION.as_bytes())?;
        zip.write_all(content.as_bytes())?;
    }
    zip.start_file("xl/worksheets/sheet1.xml", options)?;
    let mut rows = Rows {
        out: BufWriter::with_capacity(64 * 1024, &mut zip),
        line: String::new(),
        size: 0,
    };
    rows.line.push_str(DECLARATION);
    rows.line.push_str(SHEET);
    let header = vec![CellKind::Text; kinds.len()];
    let mut unfit = rows.add(0, &table.columns, &header)?;
    for (at, row) in table.rows.iter().enumerate() {
        check()?;
        unfit += rows.add(at + 1, &row.cells, kinds)?;
    }
    rows.line.push_str("</sheetData></worksheet>");
    rows.send()?;
    rows.out.flush()?;
    drop(rows);
    let mut out = zip.finish()?;
    check()?;
    let size = out.stream_position()?;
    let within = Quantity::FileBytes.within(size, MAX_TABLE_FILE_BYTES);
    within.map_err(SheetError::OverLimit)?;
    out.flush()?;
    Ok(unfit)
}

struct Rows<W: Write> {
    out: W,
    line: String,
    size: usize,
}

impl<W: Write> Rows<W> {
    fn add(
        &mut self,
        row: usize,
        cells: &[String],
        kinds: &[CellKind],
    ) -> Result<usize, SheetError> {
        let mut unfit = 0;
        self.line.push_str(&format!("<row r=\"{}\">", row + 1));
        for (column, (text, kind)) in cells.iter().zip(kinds).enumerate() {
            if text.is_empty() {
                continue;
            }
            if text.len() > MAX_CELL && text.encode_utf16().count() > MAX_CELL {
                return Err(SheetError::Cell { row, column });
            }
            let line = &mut self.line;
            line.push_str("<c r=\"");
            letters(column, line);
            line.push_str(&(row + 1).to_string());
            match kind {
                CellKind::Number if is_number(text) => {
                    line.push_str(&format!("\"><v>{text}</v></c>"));
                    continue;
                }
                CellKind::Date => {
                    if let Some(day) = day_number(text) {
                        line.push_str(&format!("\" s=\"1\"><v>{day}</v></c>"));
                        continue;
                    }
                }
                _ => {}
            }
            unfit += usize::from(*kind != CellKind::Text);
            line.push_str("\" t=\"inlineStr\"><is><t xml:space=\"preserve\">");
            escape(text, line);
            line.push_str("</t></is></c>");
            // One row can hold a lot of text.
            if line.len() > 64 * 1024 {
                self.send()?;
            }
        }
        self.line.push_str("</row>");
        self.send()?;
        Ok(unfit)
    }

    fn send(&mut self) -> Result<(), SheetError> {
        self.size += self.line.len();
        let within = Quantity::DecodedBytes.within(self.size as u64, MAX_UNPACKED_CELLS);
        within.map_err(SheetError::OverLimit)?;
        self.out.write_all(self.line.as_bytes())?;
        self.line.clear();
        Ok(())
    }
}

/// `A` for the first column, `AA` for the 27th.
fn letters(column: usize, out: &mut String) {
    if column >= 26 {
        letters(column / 26 - 1, out);
    }
    out.push(char::from(b'A' + (column % 26) as u8));
}

/// A number in the usual form, of which Excel keeps every digit. `007` is a
/// code and not a number.
fn is_number(text: &str) -> bool {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (whole, part) = match unsigned.split_once('.') {
        Some((whole, part)) => (whole, Some(part)),
        None => (unsigned, None),
    };
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let zero = |text: &str| text.bytes().all(|byte| matches!(byte, b'0' | b'.'));
    digits(whole)
        && part.is_none_or(digits)
        && (whole == "0" || !whole.starts_with('0'))
        && whole.len() + part.map_or(0, str::len) <= MAX_DIGITS
        && !(text.starts_with('-') && zero(unsigned))
}

/// How Excel counts days. It has a day that never was in February 1900, so
/// earlier dates would be shown wrong.
fn day_number(text: &str) -> Option<i64> {
    let (year, month, day) = Date::from_wire(text)?.components();
    // Years from March, so that a leap day is the last day of its year.
    let (year, month) = (i64::from(year), i64::from(month));
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400;
    let number = days + (153 * month + 2) / 5 + i64::from(day) - 693_900;
    (number >= 61).then_some(number)
}

fn is_sheet_name(name: &str) -> bool {
    (1..=MAX_SHEET_NAME).contains(&name.encode_utf16().count())
        && !name.contains(|c: char| c.is_control() || r":\/?*[]".contains(c))
        && !name.contains(['\u{fffe}', '\u{ffff}'])
        && !name.starts_with('\'')
        && !name.ends_with('\'')
        && !name.trim().is_empty()
        // Readers do not agree on what such a name means.
        && !name.contains("_x")
        && !name.eq_ignore_ascii_case("history")
}

/// A sign that XML does not allow or would change is written as `_x000D_`, as
/// Excel does. A text that already looks like that gets its first sign written
/// in the same way, so it is not taken for one.
fn escape(text: &str, out: &mut String) {
    for (at, letter) in text.char_indices() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' => out.push(letter),
            '_' => match text.as_bytes().get(at + 1..at + 6) {
                Some([b'x', digits @ ..]) if digits.iter().all(u8::is_ascii_hexdigit) => {
                    out.push_str("_x005F_");
                }
                _ => out.push('_'),
            },
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {
                out.push_str(&format!("_x{:04X}_", u32::from(letter)));
            }
            _ => out.push(letter),
        }
    }
}

const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#;
const PACKAGE: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
const WORKBOOK: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{name}" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
const PARTS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
/// Style 1 is a date. The others are what Excel asks of every workbook.
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd"/></numFmts><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#;
const SHEET: &str =
    r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#;
