//! One sheet of an .xlsx or .xls workbook as a table, without Excel. Only
//! calamine interprets the content. The bounds here come first, because a
//! small workbook can unpack into, or describe, any amount of data.
mod texts;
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
    io::{self, BufReader, Cursor, Read, Seek, SeekFrom},
    panic::{catch_unwind, AssertUnwindSafe},
};
use zip::ZipArchive;

const MAX_PARTS: usize = 512;
/// calamine keeps the content of these parts in memory, many times larger.
const MAX_UNPACKED: usize = 8 * 1024 * 1024;
/// Sheets are read cell by cell, and shared strings are little more than text.
const MAX_UNPACKED_CELLS: usize = 128 * 1024 * 1024;
/// What calamine may hold of texts while it reads: all shared strings, and up
/// to four copies of the text that it is at.
const MAX_TEXTS_HELD: usize = 196 * 1024 * 1024;
/// Each short style element becomes a much larger value in memory.
const MAX_STYLES: usize = 1024 * 1024;
const MAX_ROW: u32 = 1_048_576;
const MAX_COLUMN: u32 = 16_384;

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
            unpacks_within_limits(checked())?;
            read_xlsx(checked(), name, &mut grid, check)?;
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
/// states about itself prove nothing.
fn unpacks_within_limits(reader: Checked<'_>) -> Result<(), ReadError> {
    let mut archive = ZipArchive::new(reader).map_err(invalid)?;
    if archive.len() > MAX_PARTS {
        return Err(ReadError::TooLarge);
    }
    let large = !hides_a_workbook(&mut archive)?;
    let (mut left, mut left_cells) = (MAX_UNPACKED, MAX_UNPACKED_CELLS);
    let mut texts = Vec::new();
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
        if matches!(kind, PartKind::Sheet | PartKind::Strings) {
            texts.push((index, kind, size));
        }
    }
    texts_within_limits(&mut archive, &texts)
}

/// Refuse a text that is larger than a whole table may be, on any sheet, and
/// texts that take too much memory together, before calamine reads them.
fn texts_within_limits(
    archive: &mut ZipArchive<Checked<'_>>,
    parts: &[(usize, PartKind, usize)],
) -> Result<(), ReadError> {
    let largest = |of: PartKind| {
        let sizes = parts.iter().filter(|(_, kind, _)| *kind == of);
        sizes.map(|(_, _, size)| *size).max().unwrap_or(0)
    };
    let (strings, sheet) = (largest(PartKind::Strings), largest(PartKind::Sheet));
    // `<si/>` is five bytes there and 24 in memory. Most files are small enough
    // whatever they contain, and are not read once more.
    if strings.max(sheet) <= MAX_TABLE_TEXT && 5 * strings + 4 * sheet <= MAX_TEXTS_HELD {
        return Ok(());
    }
    let (mut kept, mut strings, mut sheet) = (0, 0, 0);
    for (index, kind, _) in parts {
        let part = BufReader::new(archive.by_index(*index).map_err(invalid)?);
        if *kind == PartKind::Strings {
            let need = texts::need(part, "sst")?;
            kept = need.kept.max(kept);
            strings = need.peak.max(strings);
        } else {
            sheet = texts::need(part, "sheetData")?.peak.max(sheet);
        }
    }
    if strings.max(kept + sheet) > MAX_TEXTS_HELD {
        return Err(ReadError::TooLarge);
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
        self.measure(at, text.len());
        if self.text > MAX_TABLE_TEXT || self.count > MAX_TABLE_CELLS {
            // Only count from here on, to say how large the sheet is.
            self.cells = Vec::new();
        } else {
            let mut text = text.into_owned();
            text.shrink_to_fit();
            self.cells.push((at, text));
        }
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
        self.text = self.text.saturating_add(length);
        self.count += 1;
    }

    /// An empty text that replaces a value from before, if there is one.
    fn clear(&mut self, at: (u32, u32)) {
        if self.text <= MAX_TABLE_TEXT && self.count <= MAX_TABLE_CELLS {
            self.cells.push((at, String::new()));
        }
    }

    /// Of two texts for one cell, the last counts.
    fn settle(&mut self, check: &Check<'_>) -> Result<(), ReadError> {
        if self.cells.is_sorted_by(|a, b| a.0 < b.0) {
            return Ok(());
        }
        // The sort of all finds parts that are in order, and only merges them.
        for part in self.cells.chunks_mut(MAX_TABLE_CELLS / 8) {
            check()?;
            part.sort_by_key(|cell| cell.0);
        }
        check()?;
        self.cells.sort_by_key(|cell| cell.0);
        check()?;
        let mut last = std::mem::take(&mut self.cells);
        last.reverse();
        last.dedup_by_key(|cell| cell.0);
        last.reverse();
        *self = Self {
            cells: last,
            ..Self::new(self.area)
        };
        for index in 0..self.cells.len() {
            let ((row, column), text) = &self.cells[index];
            let (row, column, length) = (*row, *column, text.len());
            self.measure((row, column), length);
        }
        Ok(())
    }

    /// Blank rows after the last value are not part of the table. Blank cells
    /// between values are empty text.
    fn table(mut self, check: &Check<'_>) -> Result<DataTable, ReadError> {
        self.settle(check)?;
        self.cells.retain(|cell| !cell.1.is_empty());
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
            while self.cells.last().is_some_and(|((at, _), _)| *at == row) {
                if let Some(((_, column), text)) = self.cells.pop() {
                    cells[(column - columns.0) as usize] = text;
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
