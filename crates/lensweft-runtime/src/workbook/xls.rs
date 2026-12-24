//! The old binary format. calamine reads every sheet of a file at once, keeps
//! every shared string and cannot be interrupted, so it never gets the file.
//! The records are walked here, a fixed number of times from start to end. The
//! library then interprets small workbooks, one after another, with some of the
//! wanted cells each. Shared strings are plain text and are taken as they are.
use super::{
    invalid, text, Area, Check, Checked, Grid, Quantity, ReadError, MAX_TABLE_CELLS,
    MAX_TABLE_FILE_BYTES, MAX_TABLE_TEXT,
};
use calamine::{Reader, Xls};
use cfb::CompoundFile;
use std::collections::HashSet;
use std::io::{Cursor, Read, Seek, Write};

/// Names of sheets, formats and styles. The library reads them for each batch.
const MAX_GLOBALS: usize = 1024 * 1024;
/// What the library gets at once.
const BATCH_CELLS: usize = 64 * 1024;
const BATCH_BYTES: usize = 4 * 1024 * 1024;
/// The cells of a batch are laid out without gaps, in rows of this many.
const BATCH_WIDTH: usize = 256;

const FORMULA: u16 = 0x0006;
const END: u16 = 0x000A;
const DATE_MODE: u16 = 0x0022;
const PASSWORD: u16 = 0x002F;
const CONTINUE: u16 = 0x003C;
const CODE_PAGE: u16 = 0x0042;
const BOUND_SHEET: u16 = 0x0085;
const MANY_NUMBERS: u16 = 0x00BD;
const RICH_LABEL: u16 = 0x00D6;
const STYLE: u16 = 0x00E0;
const SHARED_STRINGS: u16 = 0x00FC;
const SHARED_CELL: u16 = 0x00FD;
const NUMBER: u16 = 0x0203;
const LABEL: u16 = 0x0204;
const BOOL_OR_ERROR: u16 = 0x0205;
const FORMULA_TEXT: u16 = 0x0207;
const SHORT_NUMBER: u16 = 0x027E;
const FORMAT: u16 = 0x041E;
const BEGIN: u16 = 0x0809;

const BROKEN: ReadError = ReadError::InvalidWorkbook;

/// What the workbook says about its sheets. Of two with one name, a step finds
/// the last.
pub(super) fn sheets(
    reader: Checked<'_>,
    check: &Check<'_>,
) -> Result<Vec<calamine::Sheet>, ReadError> {
    let refused = reader.refused;
    let stream = stream(reader)?;
    let names = Book::find(&stream, check)?.names()?;
    let book: Xls<_> = Xls::new(Checked {
        bytes: Cursor::new(compound(&names)?),
        check,
        refused,
    })
    .map_err(invalid)?;
    let mut later = HashSet::new();
    let all = book.sheets_metadata().iter().rev();
    let mut kept: Vec<_> = all.filter(|sheet| later.insert(&sheet.name)).collect();
    kept.reverse();
    Ok(kept.into_iter().cloned().collect())
}

pub(super) fn read(
    reader: Checked<'_>,
    name: &str,
    grid: &mut Grid,
    check: &Check<'_>,
) -> Result<(), ReadError> {
    let refused = reader.refused;
    let stream = stream(reader)?;
    let book = Book::find(&stream, check)?;
    let open = |stream: &[u8]| -> Result<_, ReadError> {
        let bytes = Cursor::new(compound(stream)?);
        Xls::new(Checked {
            bytes,
            check,
            refused,
        })
        .map_err(invalid)
    };
    let names = open(&book.names()?)?.sheet_names();
    // Of two sheets with one name, the library keeps the last.
    let sheet = names.iter().rposition(|sheet| sheet == name);
    let sheet = sheet.ok_or(ReadError::MissingSheet)?;
    let strings = book.strings_of(sheet, grid.area, check)?;
    let cells = Cells {
        book: &book,
        area: grid.area,
        strings: &strings,
        check,
    };
    cells.within_limits(sheet)?;
    let globals = book.only(sheet);
    let interpret = |batch: Batch, grid: &mut Grid| {
        let mut part = open(&batch.workbook(&globals)?)?;
        let range = part.worksheet_range(name).map_err(invalid)?;
        let (top, left) = range.start().unwrap_or_default();
        let place = |row, column| (top as usize + row) * BATCH_WIDTH + left as usize + column;
        let values = range.used_cells();
        let mut values = values
            .map(|(row, column, value)| (place(row, column), value))
            .peekable();
        for (place, (at, string)) in batch.places.into_iter().enumerate() {
            check()?;
            let value = match string {
                Some(string) => strings[string].decoded(&stream).ok_or(BROKEN)?,
                None => match values.next_if(|(found, _)| *found == place) {
                    Some((_, value)) => text(value.clone()),
                    None => String::new(),
                },
            };
            if value.is_empty() {
                grid.clear(at, check)?;
            } else {
                grid.add(at, &value);
            }
        }
        Ok(())
    };
    let mut batch = Batch::default();
    cells.values(sheet, &mut |at, value| {
        batch.add(at, value)?;
        if batch.places.len() >= BATCH_CELLS || batch.cells.len() >= BATCH_BYTES {
            interpret(std::mem::take(&mut batch), grid)?;
        }
        Ok(())
    })?;
    interpret(batch, grid)
}

fn stream(reader: impl Read + Seek) -> Result<Vec<u8>, ReadError> {
    let mut file = CompoundFile::open(reader).map_err(invalid)?;
    let book = match file.open_stream("Workbook") {
        Ok(book) => book,
        Err(_) => file.open_stream("Book").map_err(invalid)?,
    };
    let mut stream = Vec::new();
    book.take(MAX_TABLE_FILE_BYTES as u64 + 1)
        .read_to_end(&mut stream)
        .map_err(invalid)?;
    if stream.len() > MAX_TABLE_FILE_BYTES {
        return Err(ReadError::TooLarge);
    }
    Ok(stream)
}

fn compound(stream: &[u8]) -> Result<Vec<u8>, ReadError> {
    let mut file = CompoundFile::create(Cursor::new(Vec::new())).map_err(invalid)?;
    let mut book = file.create_stream("Workbook").map_err(invalid)?;
    book.write_all(stream).map_err(invalid)?;
    book.flush().map_err(invalid)?;
    drop(book);
    Ok(file.into_inner().into_inner())
}

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    let bytes = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at + 4)?;
    usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
}

/// The kind of the record at `at`, and where its content ends.
fn record(stream: &[u8], at: usize) -> Option<(u16, usize)> {
    let end = at + 4 + usize::from(word(stream, at + 2)?);
    (end <= stream.len()).then_some((word(stream, at)?, end))
}

/// The same, or nothing at the end of the stream. A file that was cut off
/// inside a record is broken.
fn next_record(stream: &[u8], at: usize) -> Result<Option<(u16, usize)>, ReadError> {
    match record(stream, at) {
        None if at < stream.len() => Err(BROKEN),
        found => Ok(found),
    }
}

fn add(out: &mut Vec<u8>, kind: u16, content: &[&[u8]]) -> Result<(), ReadError> {
    let length: usize = content.iter().map(|part| part.len()).sum();
    let length = u16::try_from(length).map_err(invalid)?;
    out.extend(kind.to_le_bytes());
    out.extend(length.to_le_bytes());
    for part in content {
        out.extend(*part);
    }
    Ok(())
}

/// Where the parts of a workbook are in its stream.
struct Book<'a> {
    stream: &'a [u8],
    /// Start and end of the records that every batch needs, in their order.
    globals: Vec<(usize, usize)>,
    /// The first byte of each sheet, in the order of their names.
    sheets: Vec<usize>,
    shared: Option<Shared<'a>>,
}

impl<'a> Book<'a> {
    fn find(stream: &'a [u8], check: &Check<'_>) -> Result<Self, ReadError> {
        let mut book = Self {
            stream,
            globals: Vec::new(),
            sheets: Vec::new(),
            shared: None,
        };
        let (mut at, mut size) = (0, 0);
        while let Some((kind, end)) = next_record(stream, at)? {
            check()?;
            match kind {
                END => break,
                // The content of every record is encrypted, in one way or another.
                PASSWORD => return Err(BROKEN),
                BEGIN | CODE_PAGE | DATE_MODE | FORMAT | STYLE | BOUND_SHEET => {
                    size += end - at;
                    if size > MAX_GLOBALS {
                        return Err(ReadError::TooLarge);
                    }
                    book.globals.push((at, end));
                    if kind == BOUND_SHEET {
                        let start = long(&stream[..end], at + 4).ok_or(BROKEN)?;
                        book.sheets.push(start);
                    }
                }
                SHARED_STRINGS => {
                    let strings = Shared { stream, at, end };
                    if end < at + 12 || book.shared.replace(strings).is_some() {
                        return Err(BROKEN);
                    }
                }
                _ => {}
            }
            at = end;
        }
        // Every sheet starts at a beginning of its own.
        let mut starts = book.sheets.clone();
        starts.sort_unstable();
        let mut left = starts.iter().peekable();
        let mut at = 0;
        while let (Some(start), Some((kind, end))) = (left.peek(), record(stream, at)) {
            check()?;
            if **start == at && kind == BEGIN {
                left.next();
            }
            at = end;
        }
        if left.next().is_some() {
            return Err(BROKEN);
        }
        Ok(book)
    }

    /// The globals with the names of all sheets, which are empty here.
    fn names(&self) -> Result<Vec<u8>, ReadError> {
        let mut out = Vec::new();
        let mut starts = Vec::new();
        for &(at, end) in &self.globals {
            if word(self.stream, at) == Some(BOUND_SHEET) {
                starts.push(out.len() + 4);
            }
            out.extend(&self.stream[at..end]);
        }
        let last = u32::try_from(out.len()).map_err(invalid)?;
        for start in starts {
            out[start..start + 4].copy_from_slice(&last.to_le_bytes());
        }
        add(&mut out, END, &[])?;
        Ok(out)
    }

    /// The globals with one sheet, and where its start has to be filled in.
    fn only(&self, sheet: usize) -> (Vec<u8>, usize) {
        let (mut out, mut start, mut sheets) = (Vec::new(), 0, 0);
        for &(at, end) in &self.globals {
            if word(self.stream, at) == Some(BOUND_SHEET) {
                sheets += 1;
                if sheets != sheet + 1 {
                    continue;
                }
                start = out.len() + 4;
            }
            out.extend(&self.stream[at..end]);
        }
        (out, start)
    }

    /// Give the records of one sheet to `each`: kind and content. Charts inside
    /// the sheet have records of cells too, which are not its own.
    fn records(
        &self,
        sheet: usize,
        check: &Check<'_>,
        each: &mut dyn FnMut(u16, &'a [u8]) -> Result<(), ReadError>,
    ) -> Result<(), ReadError> {
        let mut at = self.sheets[sheet];
        let mut depth = 0_usize;
        while let Some((kind, end)) = next_record(self.stream, at)? {
            check()?;
            match kind {
                BEGIN => depth += 1,
                END if depth <= 1 => break,
                END => depth -= 1,
                _ if depth == 1 => each(kind, &self.stream[at + 4..end])?,
                _ => {}
            }
            at = end;
        }
        Ok(())
    }

    /// The shared strings that wanted cells of this sheet use, by their index.
    fn strings_of(
        &self,
        sheet: usize,
        area: Option<Area>,
        check: &Check<'_>,
    ) -> Result<Vec<Text>, ReadError> {
        let mut used = Vec::new();
        self.records(sheet, check, &mut |kind, content| {
            if kind == SHARED_CELL {
                let at = position(content)?;
                let index = long(content, 6).ok_or(BROKEN)?;
                if area.is_none_or(|area| area.contains(at)) {
                    used.push(u32::try_from(index).map_err(invalid)?);
                }
            }
            Ok(())
        })?;
        used.sort_unstable();
        used.dedup();
        let Some(mut shared) = self.shared else {
            return Ok(Vec::new());
        };
        // The number of strings, stated twice, proves nothing.
        shared.at += 12;
        let mut found = Vec::with_capacity(used.len());
        let mut wanted = used.into_iter().peekable();
        let mut index = 0;
        while wanted.peek().is_some() {
            check()?;
            if shared.at == shared.end && shared.turn().is_none() {
                break;
            }
            let (at, end) = (shared.at, shared.end);
            let (bytes, extra) = shared.string(&mut |_| ()).ok_or(BROKEN)?;
            shared.skip(extra).ok_or(BROKEN)?;
            if wanted.next_if_eq(&index).is_some() {
                let short = |value: usize| u32::try_from(value).map_err(invalid);
                found.push(Text {
                    index,
                    at: short(at)?,
                    end: short(end)?,
                    bytes: short(bytes)?,
                });
            }
            index += 1;
        }
        Ok(found)
    }
}

fn position(content: &[u8]) -> Result<(u32, u32), ReadError> {
    let row = word(content, 0).ok_or(BROKEN)?;
    let column = word(content, 2).ok_or(BROKEN)?;
    Ok((row.into(), column.into()))
}

/// A place in the shared strings. They go on over any number of records.
#[derive(Clone, Copy)]
struct Shared<'a> {
    stream: &'a [u8],
    at: usize,
    /// Of the record that `at` is in.
    end: usize,
}

/// One shared string: where it starts, where that record ends, and its length
/// as UTF-8. There can be millions.
struct Text {
    index: u32,
    at: u32,
    end: u32,
    bytes: u32,
}

impl Text {
    fn decoded(&self, stream: &[u8]) -> Option<String> {
        let mut text = String::with_capacity(self.bytes as usize);
        let mut place = Shared {
            stream,
            at: self.at as usize,
            end: self.end as usize,
        };
        place.string(&mut |letter| text.push(letter))?;
        Some(text)
    }
}

impl<'a> Shared<'a> {
    /// Go to the next record, if that one continues this one.
    fn turn(&mut self) -> Option<()> {
        let (kind, end) = record(self.stream, self.end)?;
        if kind != CONTINUE {
            return None;
        }
        self.at = self.end + 4;
        self.end = end;
        Some(())
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let part = self.stream[..self.end].get(self.at..self.at + count)?;
        self.at += count;
        Some(part)
    }

    /// Read one string, give its letters to `each`, and tell its length as
    /// UTF-8 and how many bytes of formatting and phonetics follow. Nothing if
    /// it is broken.
    fn string(&mut self, each: &mut dyn FnMut(char)) -> Option<(usize, usize)> {
        // An empty record where a string should start is an empty string.
        if self.at == self.end {
            return Some((0, 0));
        }
        let head = self.take(3)?;
        let (count, flags) = (word(head, 0)?, head[2]);
        let mut extra = 0;
        if flags & 8 != 0 {
            extra += usize::from(word(self.take(2)?, 0)?) * 4;
        }
        if flags & 4 != 0 {
            extra += long(self.take(4)?, 0)?;
        }
        let mut wide = flags & 1 != 0;
        let mut rest = usize::from(count);
        let mut size = 0;
        let mut letter = |letter: char| {
            size += letter.len_utf8();
            each(letter);
        };
        loop {
            let width = if wide { 2 } else { 1 };
            let here = rest.min((self.end - self.at) / width);
            let part = self.take(here * width)?;
            if wide {
                let units = part.as_chunks().0.iter().copied().map(u16::from_le_bytes);
                char::decode_utf16(units)
                    .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .for_each(&mut letter);
            } else {
                part.iter().copied().map(char::from).for_each(&mut letter);
            }
            rest -= here;
            if rest == 0 {
                break;
            }
            // Where a string goes on, a new flag says how wide it is there.
            self.turn()?;
            wide = self.take(1)?[0] & 1 != 0;
            // Records without a letter could be passed again for every cell.
            if self.at + usize::from(wide) >= self.end {
                return None;
            }
        }
        Some((size, extra))
    }

    fn skip(&mut self, mut extra: usize) -> Option<()> {
        while extra > self.end - self.at {
            extra -= self.end - self.at;
            self.turn()?;
        }
        self.at += extra;
        Some(())
    }
}

/// What a wanted cell holds.
enum Value<'a> {
    /// An empty text. It counts for nothing, but replaces a value from before.
    Empty,
    /// The place of its text in the list of strings.
    Shared(usize),
    /// A record for the library, without a formula and without its position.
    Record(u16, [&'a [u8]; 3]),
}

type EachCell<'a> = dyn FnMut((u32, u32), Value<'_>) -> Result<(), ReadError> + 'a;

struct Cells<'a> {
    book: &'a Book<'a>,
    area: Option<Area>,
    strings: &'a [Text],
    check: &'a Check<'a>,
}

impl Cells<'_> {
    /// Give every wanted cell to `each`.
    fn values(&self, sheet: usize, each: &mut EachCell<'_>) -> Result<(), ReadError> {
        let mut give = |at: (u32, u32), value: Value<'_>| {
            if self.area.is_none_or(|area| area.contains(at)) {
                each(at, value)?;
            }
            Ok(())
        };
        // The text of a formula is in a record of its own, after others.
        let mut formula = (0, 0);
        self.book.records(sheet, self.check, &mut |kind, content| {
            let none: &[u8] = &[];
            match kind {
                NUMBER | SHORT_NUMBER | BOOL_OR_ERROR | LABEL | RICH_LABEL => {
                    let at = position(content)?;
                    let text = matches!(kind, LABEL | RICH_LABEL);
                    if text && word(content, 6) == Some(0) {
                        return give(at, Value::Empty);
                    }
                    give(at, Value::Record(kind, [&content[4..], none, none]))
                }
                MANY_NUMBERS => {
                    let (row, first) = position(content)?;
                    let numbers = content.get(4..content.len() - 2).ok_or(BROKEN)?;
                    let last = word(content, content.len() - 2).ok_or(BROKEN)?;
                    let count = u64::from(last) + 1 - u64::from(first).min(u64::from(last) + 1);
                    if numbers.len() as u64 != count * 6 {
                        return Err(BROKEN);
                    }
                    for (column, number) in (first..).zip(numbers.chunks(6)) {
                        let value = Value::Record(SHORT_NUMBER, [number, none, none]);
                        give((row, column), value)?;
                    }
                    Ok(())
                }
                SHARED_CELL => {
                    let at = position(content)?;
                    let index = long(content, 6).ok_or(BROKEN)?;
                    let known = |known: &Text| (known.index as usize).cmp(&index);
                    match self.strings.binary_search_by(known) {
                        Ok(known) if self.strings[known].bytes == 0 => give(at, Value::Empty),
                        Ok(known) => give(at, Value::Shared(known)),
                        Err(_) => Ok(()),
                    }
                }
                FORMULA => {
                    if content.len() < 20 {
                        return Err(BROKEN);
                    }
                    formula = position(content)?;
                    let (style, value) = (&content[4..6], &content[6..14]);
                    let (kind, content) = match *value {
                        // Text, which follows, or blank.
                        [0, .., 0xFF, 0xFF] => return Ok(()),
                        [3, .., 0xFF, 0xFF] => return give(formula, Value::Empty),
                        [1, .., 0xFF, 0xFF] => (BOOL_OR_ERROR, [style, &value[2..3], &[0]]),
                        [2, .., 0xFF, 0xFF] => (BOOL_OR_ERROR, [style, &value[2..3], &[1]]),
                        [.., 0xFF, 0xFF] => return Err(BROKEN),
                        _ => (NUMBER, [style, value, none]),
                    };
                    give(formula, Value::Record(kind, content))
                }
                FORMULA_TEXT if word(content, 0) == Some(0) => give(formula, Value::Empty),
                FORMULA_TEXT => give(formula, Value::Record(LABEL, [&[0, 0], content, none])),
                _ => Ok(()),
            }
        })
    }

    /// Know how large the table and its shared text are before anything of it
    /// is kept.
    fn within_limits(&self, sheet: usize) -> Result<(), ReadError> {
        let (mut rows, mut columns) = ((u32::MAX, 0), (u32::MAX, 0));
        let mut size = 0;
        self.values(sheet, &mut |(row, column), value| {
            if matches!(value, Value::Empty) {
                return Ok(());
            }
            rows = (row.min(rows.0), row.max(rows.1));
            columns = (column.min(columns.0), column.max(columns.1));
            if let Value::Shared(string) = value {
                size += u64::from(self.strings[string].bytes);
            }
            Ok(())
        })?;
        if rows.0 <= rows.1 {
            let cells = u64::from(rows.1 - rows.0 + 1) * u64::from(columns.1 - columns.0 + 1);
            Quantity::TableCells.within(cells, MAX_TABLE_CELLS)?;
        }
        Quantity::TableText.within(size, MAX_TABLE_TEXT)?;
        Ok(())
    }
}

/// Some cells in their order: where each is in the sheet, and its shared text
/// or a record for the library.
#[derive(Default)]
struct Batch {
    places: Vec<((u32, u32), Option<usize>)>,
    cells: Vec<u8>,
}

impl Batch {
    fn add(&mut self, at: (u32, u32), value: Value<'_>) -> Result<(), ReadError> {
        let place = self.places.len();
        let (kind, [a, b, c]) = match value {
            Value::Shared(string) => {
                self.places.push((at, Some(string)));
                return Ok(());
            }
            Value::Empty => {
                self.places.push((at, None));
                return Ok(());
            }
            Value::Record(kind, content) => (kind, content),
        };
        self.places.push((at, None));
        let small = |place: usize| u16::try_from(place).map_err(invalid);
        let row = small(place / BATCH_WIDTH)?.to_le_bytes();
        let column = small(place % BATCH_WIDTH)?.to_le_bytes();
        add(&mut self.cells, kind, &[&row, &column, a, b, c])
    }

    fn workbook(&self, (globals, start): &(Vec<u8>, usize)) -> Result<Vec<u8>, ReadError> {
        let mut out = globals.clone();
        add(&mut out, END, &[])?;
        let sheet = u32::try_from(out.len()).map_err(invalid)?;
        out[*start..start + 4].copy_from_slice(&sheet.to_le_bytes());
        add(&mut out, BEGIN, &[&[0, 6, 0x10, 0]])?;
        out.extend(&self.cells);
        add(&mut out, END, &[])?;
        Ok(out)
    }
}
