//! One sheet of an .xlsx or .xls workbook as a table, without Excel. Only
//! calamine interprets the content. The bounds here come first, because a
//! small workbook can unpack into, or describe, any amount of data.
mod xls;

use crate::{
    csv::{DataTable, Row},
    ReadError,
};
use calamine::{Data, ExcelDateTime, Reader, Xls, XlsError, XlsOptions, Xlsx};
use lensweft_editor::Scalar;
use std::{
    cell::Cell,
    collections::HashSet,
    io::{self, Cursor, Read, Seek, SeekFrom},
    panic::{catch_unwind, AssertUnwindSafe},
};
use zip::ZipArchive;

/// The largest workbook file a run reads.
pub const MAX_WORKBOOK_BYTES: usize = 1024 * 1024;
/// The most cells one step delivers, empty ones and the header included.
pub const MAX_SHEET_CELLS: usize = 4096;
/// The most text those cells hold together.
pub const MAX_SHEET_TEXT: usize = 16 * 1024;

const MAX_PARTS: usize = 512;
const MAX_UNPACKED: usize = 8 * 1024 * 1024;
/// Each short style element becomes a much larger value in memory.
const MAX_STYLES: usize = 1024 * 1024;
/// calamine lays out every sheet of an .xls file, gaps included.
const MAX_XLS_CELLS: usize = 1_000_000;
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
struct Checked<'a> {
    bytes: Cursor<&'a [u8]>,
    check: &'a Check<'a>,
    refused: &'a Cell<Option<ReadError>>,
}

impl<'a> Checked<'a> {
    fn new(bytes: &'a [u8], check: &'a Check<'a>, refused: &'a Cell<Option<ReadError>>) -> Self {
        Self {
            bytes: Cursor::new(bytes),
            check,
            refused,
        }
    }
}

impl Read for Checked<'_> {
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

impl Seek for Checked<'_> {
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
    if bytes.len() > MAX_WORKBOOK_BYTES {
        return Err(ReadError::TooLarge);
    }
    let refused = Cell::new(None);
    // A broken file must end this step, not the application.
    let read = catch_unwind(AssertUnwindSafe(|| {
        let mut grid = Grid::new(area);
        if bytes.starts_with(b"PK\x03\x04") {
            unpacks_within_limits(Checked::new(bytes, check, &refused))?;
            read_xlsx(Checked::new(bytes, check, &refused), name, &mut grid, check)?;
        } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
            let bounded = xls::bounded(Checked::new(bytes, check, &refused), check)?;
            read_xls(
                Checked::new(&bounded, check, &refused),
                name,
                &mut grid,
                check,
            )?;
        } else {
            return Err(ReadError::InvalidWorkbook);
        }
        grid.table()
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
    let mut left = MAX_UNPACKED;
    let mut buffer = [0; 4096];
    for index in 0..archive.len() {
        let mut part = archive.by_index(index).map_err(invalid)?;
        let styles = part
            .name_raw()
            .to_ascii_lowercase()
            .ends_with(b"styles.xml");
        let mut most = if styles { left.min(MAX_STYLES) } else { left };
        loop {
            let read = part.read(&mut buffer).map_err(invalid)?;
            if read == 0 {
                break;
            }
            most = most.checked_sub(read).ok_or(ReadError::TooLarge)?;
            left -= read;
        }
    }
    Ok(())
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
            grid.add(cell.get_position(), cell.get_value().clone().into())?;
        }
    }
    Ok(())
}

fn read_xls(
    reader: Checked<'_>,
    name: &str,
    grid: &mut Grid,
    check: &Check<'_>,
) -> Result<(), ReadError> {
    let mut options = XlsOptions::default();
    options.max_cells = MAX_XLS_CELLS;
    let mut book = Xls::new_with_options(reader, options).map_err(|error| match error {
        XlsError::CellLimitExceeded { .. } => ReadError::TooLarge,
        _ => ReadError::InvalidWorkbook,
    })?;
    if !book.sheet_names().iter().any(|sheet| sheet == name) {
        return Err(ReadError::MissingSheet);
    }
    let range = book.worksheet_range(name).map_err(invalid)?;
    let Some((top, left)) = range.start() else {
        return Ok(());
    };
    for (row, column, value) in range.used_cells() {
        check()?;
        let row = u32::try_from(row).map_err(invalid)?;
        let column = u32::try_from(column).map_err(invalid)?;
        if grid.wants((top + row, left + column)) {
            grid.add((top + row, left + column), value.clone())?;
        }
    }
    Ok(())
}

struct Grid {
    area: Option<Area>,
    cells: Vec<((u32, u32), String)>,
    text: usize,
}

impl Grid {
    fn new(area: Option<Area>) -> Self {
        Self {
            area,
            cells: Vec::new(),
            text: 0,
        }
    }

    fn wants(&self, at: (u32, u32)) -> bool {
        self.area.is_none_or(|area| area.contains(at))
    }

    fn add(&mut self, at: (u32, u32), value: Data) -> Result<(), ReadError> {
        let text = text(value);
        if text.is_empty() {
            return Ok(());
        }
        self.text = self.text.saturating_add(text.len());
        if self.text > MAX_SHEET_TEXT || self.cells.len() == MAX_SHEET_CELLS {
            return Err(ReadError::TooLarge);
        }
        self.cells.push((at, text));
        Ok(())
    }

    /// Blank rows after the last value are not part of the table. Blank cells
    /// between values are empty text.
    fn table(self) -> Result<DataTable, ReadError> {
        let bounds = |all: &mut dyn Iterator<Item = u32>| {
            all.fold(None, |found, at| match found {
                None => Some((at, at)),
                Some((low, high)) => Some((at.min(low), at.max(high))),
            })
        };
        let rows = bounds(&mut self.cells.iter().map(|((row, _), _)| *row));
        let columns = bounds(&mut self.cells.iter().map(|((_, column), _)| *column));
        let (Some((first, last)), Some(columns)) = (rows, columns) else {
            return Err(ReadError::InvalidHeader);
        };
        let columns = self.area.map_or(columns, |area| area.columns);
        let first = self
            .area
            .and_then(|area| area.rows)
            .map_or(first, |rows| rows.0);
        let (height, width) = (last - first + 1, columns.1 - columns.0 + 1);
        if u64::from(height) * u64::from(width) > MAX_SHEET_CELLS as u64 {
            return Err(ReadError::TooLarge);
        }
        let mut rows = (first..=last).map(|row| Row {
            line: row as usize + 1,
            cells: vec![String::new(); width as usize],
        });
        let mut header = rows.next().ok_or(ReadError::InvalidHeader)?;
        let mut rows: Vec<_> = rows.collect();
        for ((row, column), text) in self.cells {
            let row = match (row - first) as usize {
                0 => &mut header,
                below => &mut rows[below - 1],
            };
            row.cells[(column - columns.0) as usize] = text;
        }
        let mut names = HashSet::new();
        if !header
            .cells
            .iter()
            .all(|name| !name.trim().is_empty() && names.insert(name))
        {
            return Err(ReadError::InvalidHeader);
        }
        Ok(DataTable {
            kinds: vec![Scalar::Text; header.cells.len()],
            columns: header.cells,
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
        Ok(rounded) if rounded == 0.0 => "0".into(),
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
