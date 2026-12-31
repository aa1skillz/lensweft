//! Streaming workbook writer. Each sheet starts with the names of its columns.
//! Text is always text: no cell of it can run as a formula.
use crate::{
    csv::DataTable,
    limits::{
        Excess, Quantity, MAX_TABLE_CELLS, MAX_TABLE_COLUMNS, MAX_TABLE_FILE_BYTES, MAX_TABLE_TEXT,
    },
    workbook::{self, MAX_COLUMN, MAX_PARTS, MAX_ROW, MAX_UNPACKED_CELLS},
};
use calamine::{Data, ExcelDateTime, ExcelDateTimeType};
use lensweft_editor::{Date, Scalar};
use std::{
    borrow::Cow,
    collections::HashSet,
    fmt::Write as _,
    io::{self, BufWriter, Seek, SeekFrom, Write},
};
use zip::{write::SimpleFileOptions, ZipWriter};

/// Excel's own limit for the text of one cell, in UTF-16 units.
pub(super) const MAX_CELL: usize = 32_767;
const PACKAGE_PARTS: usize = 5;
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
    /// A comparison snapshot does not match its result table.
    Comparison,
    /// The worksheet exceeds the row limit, including its header.
    Rows {
        limit: usize,
    },
    Sheets {
        limit: usize,
    },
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
        if let Some(limit) = error
            .get_ref()
            .and_then(|error| error.downcast_ref::<ZipLimit>())
        {
            return Self::OverLimit(limit.0);
        }
        Self::Io(error)
    }
}

impl From<zip::result::ZipError> for SheetError {
    fn from(error: zip::result::ZipError) -> Self {
        match error {
            zip::result::ZipError::Io(error) => Self::from(error),
            other => Self::Io(other.into()),
        }
    }
}

/// The same table always gives the same bytes. A cell that is no number or no
/// date in a column of that kind stays text, and the result counts such cells.
/// Write to a temporary file and publish on success. An error during writing
/// can leave a damaged workbook in `out`.
pub fn write_workbook(
    table: &DataTable,
    kinds: &[CellKind],
    sheet: &str,
    out: impl Write + Seek,
    check: &dyn Fn() -> io::Result<()>,
) -> Result<usize, SheetError> {
    if kinds.len() != table.columns.len() {
        return Err(SheetError::Kinds);
    }
    write_sheets(
        &[Sheet {
            name: sheet,
            header: &table.columns,
            rows: table.rows.len(),
            links: &[],
            read: &|at, cells| {
                cells.extend(table.rows[at].cells.iter().zip(kinds).map(|(text, &kind)| {
                    SheetCell {
                        text: Cow::Borrowed(text),
                        kind,
                        changed: false,
                        format: CellFormat::Plain,
                    }
                }));
            },
        }],
        out,
        check,
    )
}

#[derive(Clone, Copy)]
pub(super) enum CellFormat {
    Plain,
    Signed,
    DateTime,
}

pub(super) struct SheetCell<'a> {
    pub text: Cow<'a, str>,
    pub kind: CellKind,
    pub changed: bool,
    pub format: CellFormat,
}

impl<'a> SheetCell<'a> {
    pub fn text(text: impl Into<Cow<'a, str>>) -> Self {
        Self {
            text: text.into(),
            kind: CellKind::Text,
            changed: false,
            format: CellFormat::Plain,
        }
    }
}

pub(super) type ReadRow<'a> = dyn Fn(usize, &mut Vec<SheetCell<'a>>) + 'a;

/// The row source is replayed to validate and measure before any ZIP is written.
/// Each call appends one row to a reusable, initially empty buffer.
pub(super) struct Sheet<'a> {
    pub name: &'a str,
    pub header: &'a [String],
    pub rows: usize,
    /// Internal links from column A, with one-based rows.
    pub links: &'a [(usize, &'a str)],
    pub read: &'a ReadRow<'a>,
}

impl<'a> Sheet<'a> {
    fn row(&self, at: usize, cells: &mut Vec<SheetCell<'a>>) {
        cells.clear();
        if at == 0 {
            cells.extend(self.header.iter().map(|s| SheetCell::text(s.as_str())));
        } else {
            (self.read)(at - 1, cells);
        }
    }

    fn linked(&self, row: usize) -> bool {
        self.links.iter().any(|(at, _)| *at == row + 1)
    }

    fn start(xml: &mut String, widths: &[usize]) {
        xml.push_str(DECLARATION);
        xml.push_str(SHEET);
        if !widths.is_empty() {
            xml.push_str("<cols>");
            for (at, width) in widths.iter().enumerate() {
                let column = at + 1;
                write!(
                    xml,
                    r#"<col min="{column}" max="{column}" width="{width}" customWidth="1"/>"#
                )
                .expect("writing to String");
            }
            xml.push_str("</cols>");
        }
        xml.push_str("<sheetData>");
    }

    fn end(&self, xml: &mut String) {
        xml.push_str("</sheetData>");
        if let Some(last) = self.header.len().checked_sub(1) {
            xml.push_str("<autoFilter ref=\"A1:");
            letters(last, xml);
            write!(xml, "{}\"/>", self.rows + 1).expect("writing to String");
        }
        if !self.links.is_empty() {
            xml.push_str("<hyperlinks>");
            for (row, target) in self.links {
                write!(
                    xml,
                    r#"<hyperlink ref="A{row}" location="'{}'!A1"/>"#,
                    escaped_location(target)
                )
                .expect("writing to String");
            }
            xml.push_str("</hyperlinks>");
        }
        xml.push_str("</worksheet>");
    }
}

pub(super) fn write_sheets(
    sheets: &[Sheet<'_>],
    mut out: impl Write + Seek,
    check: &dyn Fn() -> io::Result<()>,
) -> Result<usize, SheetError> {
    let sheet_limit = MAX_PARTS - PACKAGE_PARTS;
    if sheets.len() > sheet_limit {
        return Err(SheetError::Sheets { limit: sheet_limit });
    }
    let mut names = HashSet::new();
    let mut widths = Vec::new();
    let mut cells = Vec::new();
    // Replay the same serializer without touching the output. Column widths
    // are known only after scanning the rows, so count the sheet wrapper last.
    let mut measured = Rows::new(io::sink(), 0);
    for sheet in sheets {
        check()?;
        if !is_sheet_name(sheet.name) || !names.insert(sheet.name.to_lowercase()) {
            return Err(SheetError::Name);
        }
        if sheet.rows >= MAX_ROW as usize {
            return Err(SheetError::Rows {
                limit: MAX_ROW as usize,
            });
        }
        Quantity::TableColumns
            .within(
                sheet.header.len() as u64,
                MAX_TABLE_COLUMNS.min(MAX_COLUMN as usize),
            )
            .map_err(SheetError::OverLimit)?;
        // The reader charges the rectangular area, including the header and blanks.
        Quantity::TableCells
            .within(
                (sheet.rows as u64 + 1) * sheet.header.len() as u64,
                MAX_TABLE_CELLS,
            )
            .map_err(SheetError::OverLimit)?;
        let mut text_bytes = 0;
        let mut width = vec![10; sheet.header.len()];
        for row in 0..=sheet.rows {
            check()?;
            sheet.row(row, &mut cells);
            if cells.len() != width.len() {
                return Err(SheetError::Kinds);
            }
            for (column, (cell, width)) in cells.iter().zip(&mut width).enumerate() {
                if cell.text.len() > MAX_CELL && cell.text.encode_utf16().count() > MAX_CELL {
                    return Err(SheetError::Cell { row, column });
                }
                text_bytes += readback_text_len(cell) as u64;
                Quantity::TableText
                    .within(text_bytes, MAX_TABLE_TEXT)
                    .map_err(SheetError::OverLimit)?;
                let longest = cell
                    .text
                    .lines()
                    .map(|s| s.chars().take(57).count())
                    .max()
                    .unwrap_or(0);
                let formatted = if matches!(cell.format, CellFormat::DateTime) {
                    22
                } else {
                    longest + 3
                };
                *width = (*width).max(formatted);
            }
            measured.add(row, &cells, sheet.linked(row), check)?;
        }
        Sheet::start(&mut measured.line, &width);
        sheet.end(&mut measured.line);
        measured.send()?;
        widths.push(width);
    }

    check()?;
    let position = out.stream_position()?;
    let mut zip = ZipWriter::new(LimitedZip {
        out,
        position,
        limit: MAX_TABLE_FILE_BYTES,
        exceeded: None,
    });
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (part, content) in package(sheets) {
        check()?;
        zip.start_file(part, options)?;
        zip.write_all(DECLARATION.as_bytes())?;
        zip.write_all(content.as_bytes())?;
    }
    let mut unfit = 0;
    let mut decoded = 0;
    for (at, (sheet, widths)) in sheets.iter().zip(widths).enumerate() {
        check()?;
        zip.start_file(format!("xl/worksheets/sheet{}.xml", at + 1), options)?;
        let mut rows = Rows::new(BufWriter::with_capacity(64 * 1024, &mut zip), decoded);
        Sheet::start(&mut rows.line, &widths);
        for row in 0..=sheet.rows {
            check()?;
            sheet.row(row, &mut cells);
            unfit += rows.add(row, &cells, sheet.linked(row), check)?;
        }
        sheet.end(&mut rows.line);
        rows.send()?;
        rows.out.flush()?;
        decoded = rows.size;
    }
    let mut out = zip.finish()?;
    check()?;
    out.flush()?;
    Ok(unfit)
}

// The reader turns numeric cells back into plain text. In particular, Excel
// date-times can read back longer than their serialized serial number.
fn readback_text_len(cell: &SheetCell<'_>) -> usize {
    let date = |number| {
        Data::DateTime(ExcelDateTime::new(
            number,
            ExcelDateTimeType::DateTime,
            false,
        ))
    };
    let value = match cell.kind {
        CellKind::Date => day_number(&cell.text).map(|day| date(day as f64)),
        CellKind::Number if is_number(&cell.text) => {
            let number = cell.text.parse().expect("validated decimal");
            Some(
                if matches!(cell.format, CellFormat::DateTime) && !cell.changed {
                    date(number)
                } else {
                    Data::Float(number)
                },
            )
        }
        _ => None,
    };
    value.map_or(cell.text.len(), |value| workbook::text(value).len())
}

#[derive(Debug)]
struct ZipLimit(Excess);

impl std::fmt::Display for ZipLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Workbook ZIP exceeds {} bytes", self.0.limit)
    }
}

impl std::error::Error for ZipLimit {}

struct LimitedZip<W> {
    out: W,
    position: u64,
    limit: usize,
    exceeded: Option<Excess>,
}

impl<W: Write> Write for LimitedZip<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // ZIP can seek back to update headers. Count the end offset of this
        // write so rewrites do not count twice. Keep refusing on ZIP drop.
        let end = self.position.saturating_add(bytes.len() as u64);
        if let Some(excess) = self
            .exceeded
            .or_else(|| Quantity::FileBytes.within(end, self.limit).err())
        {
            self.exceeded = Some(excess);
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                ZipLimit(excess),
            ));
        }
        let size = self.out.write(bytes)?;
        self.position += size as u64;
        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

impl<W: Seek> Seek for LimitedZip<W> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        if let Some(excess) = self.exceeded {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                ZipLimit(excess),
            ));
        }
        self.position = self.out.seek(to)?;
        Ok(self.position)
    }
}

struct Rows<W: Write> {
    out: W,
    line: String,
    size: usize,
}

impl<W: Write> Rows<W> {
    fn new(out: W, size: usize) -> Self {
        Self {
            out,
            line: String::new(),
            size,
        }
    }

    fn add(
        &mut self,
        row: usize,
        cells: &[SheetCell<'_>],
        linked: bool,
        check: &dyn Fn() -> io::Result<()>,
    ) -> Result<usize, SheetError> {
        let mut unfit = 0;
        write!(self.line, "<row r=\"{}\">", row + 1).expect("writing to String");
        for (column, cell) in cells.iter().enumerate() {
            if cell.text.is_empty() && !cell.changed && row != 0 {
                continue;
            }
            let day = (cell.kind == CellKind::Date)
                .then(|| day_number(&cell.text))
                .flatten();
            let number = cell.kind == CellKind::Number && is_number(&cell.text);
            let style = match (row == 0, cell.changed, day.is_some()) {
                (true, _, _) => 2,
                (_, true, false) => 3,
                (_, true, true) => 4,
                (_, false, true) => 1,
                _ if linked && column == 0 => 7,
                _ if number => match cell.format {
                    CellFormat::Plain => 0,
                    CellFormat::Signed if cell.text.contains('.') => 5,
                    CellFormat::Signed => 8,
                    CellFormat::DateTime => 6,
                },
                _ => 0,
            };
            let line = &mut self.line;
            line.push_str("<c r=\"");
            letters(column, line);
            write!(line, "{}\"", row + 1).expect("writing to String");
            if style != 0 {
                write!(line, " s=\"{style}\"").expect("writing to String");
            }
            if let Some(day) = day {
                write!(line, "><v>{day}</v></c>").expect("writing to String");
            } else if number {
                write!(line, "><v>{}</v></c>", cell.text).expect("writing to String");
            } else {
                unfit += usize::from(cell.kind != CellKind::Text && !cell.text.is_empty());
                line.push_str(" t=\"inlineStr\"><is><t xml:space=\"preserve\">");
                escape(&cell.text, line);
                line.push_str("</t></is></c>");
            }
            if line.len() > 64 * 1024 {
                check()?;
                self.send()?;
            }
        }
        self.line.push_str("</row>");
        self.send()?;
        Ok(unfit)
    }

    fn send(&mut self) -> Result<(), SheetError> {
        self.size += self.line.len();
        Quantity::DecodedBytes
            .within(self.size as u64, MAX_UNPACKED_CELLS)
            .map_err(SheetError::OverLimit)?;
        self.out.write_all(self.line.as_bytes())?;
        self.line.clear();
        Ok(())
    }
}

/// A display name for a group, with room for a suffix when the sources have
/// the same name (including after cleaning or truncation).
pub(super) fn group_name(prefix: &str, source: &str, suffix: &str) -> String {
    let mut name = String::new();
    let mut left = MAX_SHEET_NAME - suffix.len();
    let source = source.replace("_x", "-x");
    for ch in prefix.chars().chain(source.chars()) {
        if ch.len_utf16() > left {
            break;
        }
        name.push(
            if ch.is_control() || r":\/?*[]".contains(ch) || matches!(ch, '\u{fffe}' | '\u{ffff}') {
                ' '
            } else {
                ch
            },
        );
        left -= ch.len_utf16();
    }
    name.trim_end_matches(|ch: char| ch.is_whitespace() || ch == '\'')
        .to_owned()
        + suffix
}

fn escaped_location(name: &str) -> String {
    let mut escaped = String::new();
    escape(&name.replace('\'', "''"), &mut escaped);
    escaped
}

fn package(sheets: &[Sheet<'_>]) -> [(&'static str, String); PACKAGE_PARTS] {
    const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut types = TYPES.to_owned();
    let mut book = format!(
        r#"<workbook xmlns="{MAIN}" xmlns:r="{OFFICE}"><bookViews><workbookView/></bookViews><sheets>"#
    );
    let mut parts = PARTS.to_owned();
    let mut name = String::new();
    for (at, sheet) in sheets.iter().enumerate() {
        let id = at + 1;
        name.clear();
        escape(sheet.name, &mut name);
        write!(
            book,
            r#"<sheet name="{name}" sheetId="{id}" r:id="rId{id}"/>"#
        )
        .expect("writing to String");
        write!(types, r#"<Override PartName="/xl/worksheets/sheet{id}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#).expect("writing to String");
        write!(parts, r#"<Relationship Id="rId{id}" Type="{OFFICE}/worksheet" Target="worksheets/sheet{id}.xml"/>"#).expect("writing to String");
    }
    write!(
        parts,
        r#"<Relationship Id="styles" Type="{OFFICE}/styles" Target="styles.xml"/></Relationships>"#
    )
    .expect("writing to String");
    [
        ("[Content_Types].xml", types + "</Types>"),
        ("_rels/.rels", PACKAGE.to_owned()),
        ("xl/workbook.xml", book + "</sheets></workbook>"),
        ("xl/_rels/workbook.xml.rels", parts),
        ("xl/styles.xml", STYLES.to_owned()),
    ]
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
pub(super) fn is_number(text: &str) -> bool {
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
pub(super) fn day_number(text: &str) -> Option<i64> {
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

const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#;
const PACKAGE: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const PARTS: &str =
    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#;
/// Styles 1–7 are date, header, changed, changed date, signed decimal, date-time, link, and signed whole.
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="4"><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd"/><numFmt numFmtId="165" formatCode="+0.##############;-0.##############;0"/><numFmt numFmtId="166" formatCode="yyyy-mm-dd hh:mm:ss"/><numFmt numFmtId="167" formatCode="+0;-0;0"/></numFmts><fonts count="3"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font><font><u/><sz val="11"/><color rgb="FF0563C1"/><name val="Calibri"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFF0C7"/><bgColor indexed="64"/></patternFill></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="9"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/><xf numFmtId="0" fontId="0" fillId="2" borderId="0" xfId="0" applyFill="1"/><xf numFmtId="164" fontId="0" fillId="2" borderId="0" xfId="0" applyFill="1" applyNumberFormat="1"/><xf numFmtId="165" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="166" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0" applyFont="1"/><xf numFmtId="167" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#;
const SHEET: &str = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A2" sqref="A2"/></sheetView></sheetViews>"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn worksheet_cell_preflight_uses_the_reader_limit_including_the_header() {
        let header: Vec<_> = (0..49).map(|i| format!("column {i}")).collect();
        let output = &mut Cursor::new(Vec::new());
        let sheet = Sheet {
            name: "Differences",
            header: &header,
            rows: 50_000,
            links: &[],
            read: &|_, _| panic!("cell limit must be checked before reading rows"),
        };
        assert!(matches!(
            write_sheets(&[sheet], &mut *output, &|| Ok(())),
            Err(SheetError::OverLimit(excess))
                if excess.what == Quantity::TableCells
                    && excess.found == 2_450_049
                    && excess.limit == MAX_TABLE_CELLS as u64
        ));
        assert!(output.get_ref().is_empty());

        let calls = std::cell::Cell::new(0);
        let check = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            Ok(())
        };
        let fits = Sheet {
            name: "At the limit",
            header: &header[..2],
            rows: MAX_TABLE_CELLS / 2 - 1,
            links: &[],
            read: &|_, _| panic!("cancel before reading rows"),
        };
        assert!(matches!(write_sheets(&[fits], output, &check),
            Err(SheetError::Io(error)) if error.kind() == io::ErrorKind::Interrupted));
    }

    #[test]
    fn compressed_limit_interrupts_zip_writes_and_stops_after_rewinding() {
        let mut file = Cursor::new(Vec::new());
        let mut zip = ZipWriter::new(LimitedZip {
            out: &mut file,
            position: 0,
            limit: 256,
            exceeded: None,
        });
        zip.start_file(
            "data",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(&[0; 64]).unwrap();
        assert!(matches!(
            zip.write_all(&[0; 256]).map_err(SheetError::from),
            Err(SheetError::OverLimit(excess))
                if excess.what == Quantity::FileBytes && excess.limit == 256
        ));
        assert!(matches!(zip.finish().map_err(SheetError::from),
            Err(SheetError::OverLimit(excess)) if excess.what == Quantity::FileBytes));
        assert!(file.get_ref().len() < 256);
    }
}
