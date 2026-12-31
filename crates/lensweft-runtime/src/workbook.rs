//! One sheet of an .xlsx or .xls workbook as a table, without Excel. The bounds
//! here come first, because a small workbook can unpack into, or describe, any
//! amount of data.
mod xls;
mod xlsx;

use crate::{
    csv::{DataTable, Row},
    limits::{Quantity, MAX_TABLE_CELLS, MAX_TABLE_COLUMNS, MAX_TABLE_FILE_BYTES, MAX_TABLE_TEXT},
    ReadError,
};
use calamine::{Data, ExcelDateTime, SheetType, SheetVisible};
use lensweft_editor::Scalar;
use std::{
    cell::Cell,
    collections::HashSet,
    io::{self, Cursor, Read, Seek, SeekFrom},
    panic::{catch_unwind, AssertUnwindSafe},
};
use zip::ZipArchive;

pub(crate) const MAX_PARTS: usize = 512;
/// calamine keeps the content of these parts in memory, many times larger.
const MAX_UNPACKED: usize = 8 * 1024 * 1024;
/// Sheets are read cell by cell. Shared strings take no more than they do there.
pub(crate) const MAX_UNPACKED_CELLS: usize = 128 * 1024 * 1024;
/// Each short style element becomes a much larger value in memory.
const MAX_STYLES: usize = 1024 * 1024;
pub(crate) const MAX_ROW: u32 = 1_048_576;
pub(crate) const MAX_COLUMN: u32 = 16_384;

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
    pub(crate) fn first_row(self) -> Option<u32> {
        self.rows.map(|(first, _)| first + 1)
    }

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
    populated_sheet(bytes, name, area, check)?.ok_or(ReadError::InvalidHeader)
}

/// An empty sheet is distinct from a populated sheet with an invalid header.
pub(crate) fn populated_sheet(
    bytes: &[u8],
    name: &str,
    area: Option<Area>,
    check: &Check<'_>,
) -> Result<Option<DataTable>, ReadError> {
    with_workbook(bytes, check, |kind, reader| {
        let mut grid = Grid::new(area);
        match kind {
            Kind::Current => xlsx::read(reader, name, &mut grid, check)?,
            Kind::Old => xls::read(reader, name, &mut grid, check)?,
        }
        grid.settle(check)?;
        if grid.rows.is_none() {
            return Ok(None);
        }
        grid.table(check).map(Some)
    })
}

/// A sheet with cells, by the exact name that a step uses for it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SheetName {
    pub name: String,
    /// Excel does not show it in its row of sheets.
    pub hidden: bool,
}

/// The sheets of a workbook in their order. Charts and other sheets without
/// cells are left out. No cell is read.
pub(crate) fn sheet_names(bytes: &[u8], check: &Check<'_>) -> Result<Vec<SheetName>, ReadError> {
    let mut all = with_workbook(bytes, check, |kind, reader| match kind {
        Kind::Current => xlsx::sheets(reader, check),
        Kind::Old => xls::sheets(reader, check),
    })?;
    all.retain(|sheet| sheet.typ == SheetType::WorkSheet);
    let sheets = all.into_iter().map(|sheet| SheetName {
        name: sheet.name,
        hidden: sheet.visible != SheetVisible::Visible,
    });
    Ok(sheets.collect())
}

#[derive(Clone, Copy)]
enum Kind {
    Current,
    Old,
}

/// Every reader of a file goes through here, with the same bounds.
fn with_workbook<T>(
    bytes: &[u8],
    check: &Check<'_>,
    read: impl FnOnce(Kind, Checked<'_>) -> Result<T, ReadError>,
) -> Result<T, ReadError> {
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
        if bytes.starts_with(b"PK\x03\x04") {
            unpacks_within_limits(checked())?;
            read(Kind::Current, checked())
        } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
            read(Kind::Old, checked())
        } else {
            Err(ReadError::InvalidWorkbook)
        }
    }))
    .unwrap_or(Err(ReadError::InvalidWorkbook));
    if let Some(reason) = refused.take() {
        return Err(reason);
    }
    check()?;
    read
}

/// Unpack every part once and count what comes out. Sizes that the archive
/// states about itself prove nothing.
fn unpacks_within_limits(reader: Checked<'_>) -> Result<(), ReadError> {
    let mut archive = ZipArchive::new(reader).map_err(invalid)?;
    if archive.len() > MAX_PARTS {
        return Err(ReadError::TooLarge);
    }
    let large = !hides_a_workbook(&mut archive)?;
    let (mut left, mut left_cells) = (MAX_UNPACKED, MAX_UNPACKED_CELLS);
    let mut buffer = [0; 4096];
    for index in 0..archive.len() {
        let mut part = archive.by_index(index).map_err(invalid)?;
        let kind = PartKind::of(part.name_raw());
        let left = match kind {
            PartKind::Sheet | PartKind::Strings if large => &mut left_cells,
            _ => &mut left,
        };
        let most = match kind {
            PartKind::Styles => MAX_STYLES.min(*left),
            _ => *left,
        };
        let mut size = 0;
        loop {
            let read = part.read(&mut buffer).map_err(invalid)?;
            if read == 0 {
                break;
            }
            size += read;
            if size > most {
                return Err(ReadError::TooLarge);
            }
        }
        *left -= size;
    }
    Ok(())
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

/// The place of a cell and of its text in the texts of all cells.
#[derive(Clone, Copy)]
struct Place {
    at: (u32, u32),
    start: u32,
    end: u32,
}

impl Place {
    fn text(self) -> std::ops::Range<usize> {
        self.start as usize..self.end as usize
    }
}

/// Two million texts of their own would take four times the memory, while the
/// shared strings are still there.
struct Grid {
    area: Option<Area>,
    /// Both only while the sheet is within the limits.
    cells: Vec<Place>,
    texts: String,
    count: usize,
    text: usize,
    /// The first and last row and column with a value.
    rows: Option<(u32, u32)>,
    columns: Option<(u32, u32)>,
    /// The last place with a value, by rows.
    last: Option<(u32, u32)>,
    /// Empty texts in `cells`.
    cleared: usize,
}

impl Grid {
    fn new(area: Option<Area>) -> Self {
        Self {
            area,
            cells: Vec::new(),
            texts: String::new(),
            count: 0,
            text: 0,
            rows: None,
            columns: None,
            last: None,
            cleared: 0,
        }
    }

    fn wants(&self, at: (u32, u32)) -> bool {
        self.area.is_none_or(|area| area.contains(at))
    }

    fn add(&mut self, at: (u32, u32), text: &str) {
        if text.is_empty() {
            return;
        }
        self.measure(at, text.len());
        if self.text > MAX_TABLE_TEXT || self.count > MAX_TABLE_CELLS {
            // Only count from here on, to say how large the sheet is.
            self.cells = Vec::new();
            self.texts = String::new();
        } else {
            self.push(at, text);
        }
    }

    /// The texts are never longer than `MAX_TABLE_TEXT`.
    fn push(&mut self, at: (u32, u32), text: &str) {
        let start = self.texts.len() as u32;
        self.texts.push_str(text);
        let end = self.texts.len() as u32;
        self.cells.push(Place { at, start, end });
    }

    fn measure(&mut self, at: (u32, u32), length: usize) {
        if length == 0 {
            return;
        }
        let widen = |span: Option<(u32, u32)>, at: u32| match span {
            None => Some((at, at)),
            Some((low, high)) => Some((at.min(low), at.max(high))),
        };
        self.rows = widen(self.rows, at.0);
        self.columns = widen(self.columns, at.1);
        self.last = self.last.max(Some(at));
        self.text = self.text.saturating_add(length);
        self.count += 1;
    }

    /// An empty text that replaces a value from before, if there is one.
    fn clear(&mut self, at: (u32, u32), check: &Check<'_>) -> Result<(), ReadError> {
        let counting = self.text > MAX_TABLE_TEXT || self.count > MAX_TABLE_CELLS;
        if counting || self.last < Some(at) {
            return Ok(());
        }
        self.push(at, "");
        self.cleared += 1;
        if self.cleared > MAX_TABLE_CELLS / 4 {
            self.settle(check)?;
        }
        Ok(())
    }

    /// Put the cells in order. Of two texts for one cell, the last counts, and
    /// an empty one is no value.
    fn settle(&mut self, check: &Check<'_>) -> Result<(), ReadError> {
        if self.cleared == 0 && self.cells.is_sorted_by(|a, b| a.at < b.at) {
            return Ok(());
        }
        // The sort of all finds parts that are in order, and only merges them.
        for part in self.cells.chunks_mut(MAX_TABLE_CELLS / 8) {
            check()?;
            part.sort_by_key(|cell| cell.at);
        }
        check()?;
        self.cells.sort_by_key(|cell| cell.at);
        check()?;
        let cells = std::mem::take(&mut self.cells);
        let texts = std::mem::take(&mut self.texts);
        *self = Self::new(self.area);
        self.cells.reserve_exact(cells.len());
        for (index, cell) in cells.iter().enumerate() {
            if index % 1024 == 0 {
                check()?;
            }
            if cells.get(index + 1).is_none_or(|next| next.at != cell.at) {
                self.add(cell.at, &texts[cell.text()]);
            }
        }
        Ok(())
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
        // From the end, so that the memory for cells is given back on the way.
        let mut rows = Vec::with_capacity(height as usize);
        for row in (first..=last).rev() {
            check()?;
            let mut cells = vec![String::new(); width as usize];
            while let Some(cell) = self.cells.pop_if(|cell| cell.at.0 == row) {
                cells[(cell.at.1 - columns.0) as usize] = self.texts[cell.text()].to_owned();
                self.texts.truncate(cell.start as usize);
            }
            if self.cells.len() < self.cells.capacity() / 2 {
                self.cells.shrink_to_fit();
            }
            if self.texts.len() < self.texts.capacity() / 2 {
                self.texts.shrink_to_fit();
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
pub(crate) fn text(value: Data) -> String {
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
