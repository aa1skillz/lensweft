//! One sheet of an .xlsx or .xls workbook as a table, without Excel. Only
//! calamine interprets the content. The bounds here come first, because a
//! small workbook can unpack into, or describe, any amount of data.
mod long_text;
mod xls;

use crate::{
    csv::{DataTable, Row},
    limits::{Quantity, MAX_TABLE_CELLS, MAX_TABLE_COLUMNS, MAX_TABLE_FILE_BYTES, MAX_TABLE_TEXT},
    ReadError,
};
use calamine::{Data, DataRef, ExcelDateTime, Reader, Xlsx};
use lensweft_editor::Scalar;
use std::{
    borrow::Cow,
    cell::Cell,
    collections::HashSet,
    io::{self, Cursor, Read, Seek, SeekFrom},
    ops::Range,
    panic::{catch_unwind, AssertUnwindSafe},
};
use zip::ZipArchive;

const MAX_PARTS: usize = 512;
/// calamine keeps the content of these parts in memory, many times larger.
const MAX_UNPACKED: usize = 8 * 1024 * 1024;
/// Sheets are read cell by cell, and shared strings are little more than text.
const MAX_UNPACKED_CELLS: usize = 128 * 1024 * 1024;
/// The shortest shared string is five bytes there and 24 in memory. A usual
/// one has four tags.
const MAX_STRING_TAGS: usize = 4 * MAX_TABLE_CELLS;
/// Each short style element becomes a much larger value in memory.
const MAX_STYLES: usize = 1024 * 1024;
const MAX_ROW: u32 = 1_048_576;
const MAX_COLUMN: u32 = 16_384;

type LongTexts = Vec<(usize, Vec<Range<usize>>)>;
type Check<'a> = dyn Fn() -> Result<(), ReadError> + 'a;

fn invalid<E>(_: E) -> ReadError {
    ReadError::InvalidWorkbook
}

/// Part of a sheet, zero-based and inclusive: `B2:D40`, or whole columns `B:D`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Area {
    columns: (u32, u32),
    rows: Option<(u32, u32)>,
}

impl Area {
    /// The whole text is the range, in A1 style. Names, other sheets and lists
    /// of ranges are not.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (first, last) = text.split_once(':').unwrap_or((text, text));
        let (first, last) = (corner(first)?, corner(last)?);
        let rows = match (first.1, last.1) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            (None, None) if text.contains(':') => None,
            _ => return None,
        };
        let columns = (first.0.min(last.0), first.0.max(last.0));
        Some(Self { columns, rows })
    }

    fn contains(&self, (row, column): (u32, u32)) -> bool {
        (self.columns.0..=self.columns.1).contains(&column)
            && self.rows.is_none_or(|(a, b)| (a..=b).contains(&row))
    }
}

fn corner(text: &str) -> Option<(u32, Option<u32>)> {
    let text = text.strip_prefix('$').unwrap_or(text);
    let letters = text.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (letters, digits) = text.split_at(letters);
    if !(1..=3).contains(&letters.len()) {
        return None;
    }
    let column = letters.bytes().fold(0, |column, letter| {
        column * 26 + u32::from(letter.to_ascii_uppercase() - b'A') + 1
    });
    if column > MAX_COLUMN {
        return None;
    }
    if digits.is_empty() {
        return Some((column - 1, None));
    }
    let digits = digits.strip_prefix('$').unwrap_or(digits);
    if digits.starts_with('0') || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let row: u32 = digits.parse().ok()?;
    (row <= MAX_ROW).then_some((column - 1, Some(row - 1)))
}

/// Bytes in memory whose every read first asks whether the run may go on, so
/// that Stop and the deadline also end the work inside a library.
struct Checked<'a, T = Cursor<&'a [u8]>> {
    bytes: T,
    check: &'a Check<'a>,
    refused: &'a Cell<Option<ReadError>>,
}

impl<T: Read> Read for Checked<'_, T> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // Once refused, stay refused, whatever the library makes of the error.
        if self.refused.get().is_none() {
            self.refused.set((self.check)().err());
        }
        if self.refused.get().is_some() {
            return Err(io::Error::other("the run ended"));
        }
        let most = buffer.len().min(1024);
        self.bytes.read(&mut buffer[..most])
    }
}

impl<T: Seek> Seek for Checked<'_, T> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.bytes.seek(to)
    }
}

/// The table on the sheet with exactly this name. Its first row names the
/// columns. Formulas give the value that was saved with them.
pub(crate) fn sheet(
    bytes: &[u8],
    name: &str,
    area: Option<Area>,
    check: &Check<'_>,
) -> Result<DataTable, ReadError> {
    check()?;
    Quantity::FileBytes.within(bytes.len() as u64, MAX_TABLE_FILE_BYTES)?;
    let refused = Cell::new(None);
    let checked = || Checked {
        bytes: Cursor::new(bytes),
        check,
        refused: &refused,
    };
    // A broken file must end this step, not the application.
    let read = catch_unwind(AssertUnwindSafe(|| {
        let mut grid = Grid::new(area);
        if bytes.starts_with(b"PK\x03\x04") {
            let long = unpacks_within_limits(checked())?;
            if long.is_empty() {
                read_xlsx(checked(), name, &mut grid, check)?;
            } else {
                let marked = long_text::marked(checked(), &long)?;
                let reader = Checked {
                    bytes: Cursor::new(&marked[..]),
                    check,
                    refused: &refused,
                };
                grid.marked = true;
                read_xlsx(reader, name, &mut grid, check)?;
            }
        } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
            xls::read(checked(), name, &mut grid, check)?;
        } else {
            return Err(ReadError::InvalidWorkbook);
        }
        grid.table(check)
    }))
    .unwrap_or(Err(ReadError::InvalidWorkbook));
    if let Some(reason) = refused.take() {
        return Err(reason);
    }
    check()?;
    read
}

/// Unpack every part once and count what comes out. Sizes that the archive
/// states about itself prove nothing. Gives the texts that are too long for any
/// table, by part.
fn unpacks_within_limits(reader: Checked<'_>) -> Result<LongTexts, ReadError> {
    let mut archive = ZipArchive::new(reader).map_err(invalid)?;
    if archive.len() > MAX_PARTS {
        return Err(ReadError::TooLarge);
    }
    let large = !hides_a_workbook(&mut archive)?;
    let (mut left, mut left_cells) = (MAX_UNPACKED, MAX_UNPACKED_CELLS);
    let mut tags = 0;
    let mut long = Vec::new();
    let mut buffer = [0; 4096];
    for index in 0..archive.len() {
        let mut part = archive.by_index(index).map_err(invalid)?;
        let kind = PartKind::of(part.name_raw());
        let left = match kind {
            PartKind::Sheet | PartKind::Strings if large => &mut left_cells,
            _ => &mut left,
        };
        let mut most = match kind {
            PartKind::Styles => MAX_STYLES.min(*left),
            _ => *left,
        };
        let mut texts = long_text::Finder::default();
        loop {
            let read = part.read(&mut buffer).map_err(invalid)?;
            if read == 0 {
                break;
            }
            most = most.checked_sub(read).ok_or(ReadError::TooLarge)?;
            *left -= read;
            if kind.has_texts() {
                texts.feed(&buffer[..read]);
            }
            if kind == PartKind::Strings {
                tags += buffer[..read].iter().filter(|byte| **byte == b'<').count();
                if tags > MAX_STRING_TAGS {
                    return Err(ReadError::TooLarge);
                }
            }
        }
        if !texts.found.is_empty() {
            long.push((index, texts.found));
        }
    }
    Ok(long)
}

/// What calamine takes a part for, by the name it looks for.
#[derive(Clone, Copy, PartialEq)]
enum PartKind {
    Styles,
    Strings,
    Sheet,
    Other,
}

/// calamine finds parts in either case and with either separator.
fn normal(name: &[u8]) -> Vec<u8> {
    let slash = |byte: &u8| if *byte == b'\\' { b'/' } else { *byte };
    name.to_ascii_lowercase().iter().map(slash).collect()
}

fn mentions(text: &[u8], word: &[u8]) -> bool {
    text.windows(word.len()).any(|part| part == word)
}

impl PartKind {
    fn of(name: &[u8]) -> Self {
        let name = normal(name);
        if name.ends_with(b"styles.xml") {
            Self::Styles
        } else if name.ends_with(b"sharedstrings.xml") {
            Self::Strings
        } else if mentions(&name, b"worksheets/") {
            Self::Sheet
        } else {
            Self::Other
        }
    }
}

/// The package names the part that is the workbook. calamine keeps that one in
/// memory, so it must not pass for a sheet or for shared strings. A name that is
/// escaped, or not in single bytes, could be any.
fn hides_a_workbook(archive: &mut ZipArchive<Checked<'_>>) -> Result<bool, ReadError> {
    for index in 0..archive.len() {
        let part = archive.by_index(index).map_err(invalid)?;
        if normal(part.name_raw()) != b"_rels/.rels" {
            continue;
        }
        let mut text = Vec::new();
        part.take(MAX_STYLES as u64 + 1)
            .read_to_end(&mut text)
            .map_err(invalid)?;
        if text.len() > MAX_STYLES {
            return Err(ReadError::TooLarge);
        }
        let text = normal(&text);
        if [&b"&"[..], b"\0", b"worksheets", b"sharedstrings"]
            .iter()
            .any(|word| mentions(&text, word))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn read_xlsx(
    reader: Checked<'_>,
    name: &str,
    grid: &mut Grid,
    check: &Check<'_>,
) -> Result<(), ReadError> {
    let mut book = Xlsx::new(reader).map_err(invalid)?;
    if !book.sheet_names().iter().any(|sheet| sheet == name) {
        return Err(ReadError::MissingSheet);
    }
    let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
    while let Some(cell) = cells.next_cell().map_err(invalid)? {
        check()?;
        if grid.wants(cell.get_position()) {
            let value = match cell.get_value() {
                // Not copied before it is known to fit.
                DataRef::SharedString(text) => Cow::Borrowed(*text),
                value => text(value.clone().into()).into(),
            };
            grid.add(cell.get_position(), value);
        }
    }
    Ok(())
}

struct Grid {
    area: Option<Area>,
    /// Whether a text can stand for a longer one that was left out.
    marked: bool,
    /// Only while the sheet is within the limits.
    cells: Vec<((u32, u32), String)>,
    count: usize,
    text: usize,
    /// The first and last row and column with a value.
    rows: Option<(u32, u32)>,
    columns: Option<(u32, u32)>,
}

impl Grid {
    fn new(area: Option<Area>) -> Self {
        Self {
            area,
            marked: false,
            cells: Vec::new(),
            count: 0,
            text: 0,
            rows: None,
            columns: None,
        }
    }

    fn wants(&self, at: (u32, u32)) -> bool {
        self.area.is_none_or(|area| area.contains(at))
    }

    fn add(&mut self, at: (u32, u32), text: Cow<'_, str>) {
        if text.is_empty() {
            return;
        }
        let widen = |span: Option<(u32, u32)>, at: u32| match span {
            None => Some((at, at)),
            Some((low, high)) => Some((at.min(low), at.max(high))),
        };
        self.rows = widen(self.rows, at.0);
        self.columns = widen(self.columns, at.1);
        let left_out = if self.marked {
            long_text::left_out(&text)
        } else {
            0
        };
        self.text = self.text.saturating_add(text.len().max(left_out));
        self.count += 1;
        if self.text > MAX_TABLE_TEXT || self.count > MAX_TABLE_CELLS {
            // Only count from here on, to say how large the sheet is.
            self.cells = Vec::new();
        } else {
            let mut text = text.into_owned();
            text.shrink_to_fit();
            self.cells.push((at, text));
        }
    }

    /// Blank rows after the last value are not part of the table. Blank cells
    /// between values are empty text.
    fn table(mut self, check: &Check<'_>) -> Result<DataTable, ReadError> {
        let (Some((first, last)), Some(columns)) = (self.rows, self.columns) else {
            return Err(ReadError::InvalidHeader);
        };
        let columns = self.area.map_or(columns, |area| area.columns);
        let first = self
            .area
            .and_then(|area| area.rows)
            .map_or(first, |rows| rows.0);
        let (height, width) = (last - first + 1, columns.1 - columns.0 + 1);
        Quantity::TableColumns.within(width.into(), MAX_TABLE_COLUMNS)?;
        let area = u64::from(height) * u64::from(width);
        Quantity::TableCells.within(area.max(self.count as u64), MAX_TABLE_CELLS)?;
        Quantity::TableText.within(self.text as u64, MAX_TABLE_TEXT)?;
        // Usually they are in order. Of two values for one cell, the last counts.
        if !self.cells.is_sorted_by_key(|cell| cell.0) {
            self.cells.sort_by_key(|cell| cell.0);
        }
        // From the end, so that the memory for cells is given back on the way.
        let mut rows = Vec::with_capacity(height as usize);
        for row in (first..=last).rev() {
            check()?;
            let mut cells = vec![String::new(); width as usize];
            while self.cells.last().is_some_and(|((at, _), _)| *at == row) {
                if let Some(((_, column), text)) = self.cells.pop() {
                    let cell = &mut cells[(column - columns.0) as usize];
                    if cell.is_empty() {
                        *cell = text;
                    }
                }
            }
            if self.cells.len() < self.cells.capacity() / 2 {
                self.cells.shrink_to_fit();
            }
            rows.push(Row {
                line: row as usize + 1,
                cells: cells.into(),
            });
        }
        let header = rows.pop().ok_or(ReadError::InvalidHeader)?.cells;
        rows.reverse();
        rows.shrink_to_fit();
        let mut names = HashSet::new();
        if !header
            .iter()
            .all(|name| !name.trim().is_empty() && names.insert(name))
        {
            return Err(ReadError::InvalidHeader);
        }
        Ok(DataTable {
            kinds: vec![Scalar::Text; header.len()],
            columns: header.to_vec(),
            rows,
        })
    }
}

/// What the cell holds, not how the sheet formats it: a table column is Text.
fn text(value: Data) -> String {
    match value {
        Data::Empty => String::new(),
        Data::String(text) | Data::DateTimeIso(text) | Data::DurationIso(text) => text,
        Data::Int(number) => number.to_string(),
        Data::Float(number) => decimal(number),
        Data::Bool(true) => "TRUE".into(),
        Data::Bool(false) => "FALSE".into(),
        Data::DateTime(time) => date(&time),
        Data::Error(error) => error.to_string(),
    }
}

/// A plain decimal with the 15 digits that Excel keeps, so 0.1+0.2 is 0.3.
fn decimal(number: f64) -> String {
    match format!("{number:.14e}").parse::<f64>() {
        Ok(0.0) => "0".into(),
        Ok(rounded) if rounded.is_finite() => rounded.to_string(),
        _ => "#NUM!".into(),
    }
}

/// `2026-12-23`, `2026-12-23 08:05:09`, or only a time for a value below one
/// day. A duration counts hours past 24. Numbers that are no date stay numbers.
fn date(time: &ExcelDateTime) -> String {
    let days = time.as_f64();
    // The day after 9999-12-31, where dates end in Excel.
    if !(0.0..2_958_466.0).contains(&days) {
        return decimal(days);
    }
    let clock = |hour: u64, minute: u64, second: u64, milli: u64| {
        let fraction = if milli == 0 {
            String::new()
        } else {
            format!(".{milli:03}")
        };
        format!("{hour:02}:{minute:02}:{second:02}{fraction}")
    };
    if time.is_duration() {
        let all = (days * 86_400_000.0).round() as u64;
        let seconds = all / 1000;
        return clock(seconds / 3600, seconds / 60 % 60, seconds % 60, all % 1000);
    }
    let (year, month, day, hour, minute, second, milli) = time.to_ymd_hms_milli();
    let clock = clock(hour.into(), minute.into(), second.into(), milli.into());
    if days < 1.0 {
        return clock;
    }
    let day = format!("{year:04}-{month:02}-{day:02}");
    if clock == "00:00:00" {
        day
    } else {
        format!("{day} {clock}")
    }
}

#[cfg(test)]
mod tests;
