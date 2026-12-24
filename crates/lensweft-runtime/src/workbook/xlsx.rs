//! The current format. As with the old one, calamine never gets the content of
//! a user's sheets: what it makes of XML that Excel would not write cannot be
//! known before it runs. It gets an outline of the file, in which small parts
//! stand for the sheets and the shared strings. So it still says which part a
//! sheet is and which styles are dates. The cells and the strings are read here,
//! once, and only in the structure below. Anything else refuses the workbook.
//!
//! ```text
//! sst       = ( si | extLst )*                              and nothing after it
//! si, is    = ( t | r | rPh | phoneticPr | extLst )*
//! r         = ( rPr | t )*          rPh = ( t | r )*
//! sheetData = row*                  row = ( c | extLst )*
//! c         = f? v? is? extLst?
//! ```
//!
//! Names count without their prefix. Letters are only in `t`, `v` and `f`.
use super::{invalid, text, Check, Checked, Grid, PartKind, Quantity, ReadError, MAX_TABLE_TEXT};
use calamine::{CellErrorType, Data, DataRef, ExcelDateTime, ExcelDateTimeType, Reader as _, Xlsx};
use quick_xml::{
    escape::resolve_xml_entity,
    events::{BytesRef, BytesStart, Event},
    Reader,
};
use std::{
    borrow::Cow,
    io::{self, BufReader, Cursor, Read, Seek, Write},
};
use zip::{
    read::{ZipFile, ZipReadOptions},
    write::SimpleFileOptions,
    CompressionMethod, ZipArchive, ZipWriter,
};

const BROKEN: ReadError = ReadError::InvalidWorkbook;
const STRANGE: ReadError = ReadError::UnknownStructure;
const LARGE: usize = 1024 * 1024;
/// No real file comes near these. quick-xml keeps every open tag, every tag as
/// a whole and the names of all its attributes in memory.
const MAX_DEPTH: usize = 256;
const MAX_TAG: usize = 1024 * 1024;
const MAX_ATTRIBUTES: usize = 4096;
const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

/// What the workbook says about its sheets.
pub(super) fn sheets(
    reader: Checked<'_>,
    check: &Check<'_>,
) -> Result<Vec<calamine::Sheet>, ReadError> {
    let refused = reader.refused;
    let mut archive = ZipArchive::new(reader).map_err(invalid)?;
    let roles = roles(&mut archive, check)?;
    let outline = outline(&mut archive, &roles, &|_| String::new())?;
    let book: Xlsx<_> = Xlsx::new(Checked {
        bytes: Cursor::new(outline),
        check,
        refused,
    })
    .map_err(invalid)?;
    Ok(book.sheets_metadata().to_vec())
}

pub(super) fn read(
    reader: Checked<'_>,
    name: &str,
    grid: &mut Grid,
    check: &Check<'_>,
) -> Result<(), ReadError> {
    let refused = reader.refused;
    let mut archive = ZipArchive::new(reader).map_err(invalid)?;
    let open = |outline: Vec<u8>| {
        Xlsx::new(Checked {
            bytes: Cursor::new(outline),
            check,
            refused,
        })
        .map_err(invalid)
    };
    let plan = Plan::ask(&mut archive, name, &open, check)?;
    let strings = match plan.strings {
        Some(index) => {
            let part = entry(&mut archive, index)?;
            let most = part.size().min(super::MAX_UNPACKED_CELLS as u64) as usize;
            Strings::read(part, most, check)?
        }
        None => Strings::default(),
    };
    let part = entry(&mut archive, plan.sheet)?;
    Sheet { strings, plan }.read(part, grid, check)
}

/// A part, if both places that describe it in the archive agree. Otherwise another
/// program could find something else in the same file. calamine asks for it too.
fn entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    index: usize,
) -> Result<ZipFile<'_, R>, ReadError> {
    let options = ZipReadOptions::new().enforce_header_consistency(true);
    archive
        .by_index_with_options(index, options)
        .map_err(invalid)
}

/// What the library knows of the workbook around the cells.
struct Plan {
    /// The parts with the sheet and with the shared strings.
    sheet: usize,
    strings: Option<usize>,
    /// For each style whether its numbers are dates or durations.
    formats: Vec<Option<ExcelDateTimeType>>,
    from_1904: bool,
}

impl Plan {
    fn ask<R: Read + Seek, T: Read + Seek>(
        archive: &mut ZipArchive<R>,
        name: &str,
        open: &dyn Fn(Vec<u8>) -> Result<Xlsx<T>, ReadError>,
        check: &Check<'_>,
    ) -> Result<Self, ReadError> {
        let roles = roles(archive, check)?;
        // Each sheet holds the number of its part, and then the only string,
        // which is the number of the part with the strings.
        let numbered = |part| format!(r#"<row><c><v>{part}</v></c><c t="s"><v>0</v></c></row>"#);
        let mut book = open(outline(archive, &roles, &numbered)?)?;
        if !book.sheet_names().iter().any(|sheet| sheet == name) {
            return Err(ReadError::MissingSheet);
        }
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        let cell = cells.next_cell().map_err(invalid)?.ok_or(BROKEN)?;
        let DataRef::Float(sheet) = *cell.get_value() else {
            return Err(BROKEN);
        };
        let sheet = sheet as usize;
        // Without a part for strings, the library refuses this cell.
        let cell = cells.next_cell().ok().flatten();
        let strings = cell.and_then(|cell| match cell.get_value() {
            DataRef::SharedString(part) => part.parse().ok(),
            _ => None,
        });
        let mut styles = 0;
        for index in (0..roles.len()).filter(|&index| roles[index] == Role::Styles) {
            let part = entry(archive, index)?;
            styles = styles.max(count(part, "xf", usize::MAX, check)?);
        }
        // One cell in each style.
        let styled = |part| {
            let cell = |style| format!(r#"<c s="{style}"><v>1</v></c>"#);
            let styles = if part == sheet { styles } else { 0 };
            let cells: String = (0..styles).map(cell).collect();
            format!("<row>{cells}</row>")
        };
        let mut book = open(outline(archive, &roles, &styled)?)?;
        let from_1904 = book.has_1904_epoch();
        let mut formats = Vec::with_capacity(styles);
        let mut cells = book.worksheet_cells_reader(name).map_err(invalid)?;
        while let Some(cell) = cells.next_cell().map_err(invalid)? {
            formats.push(match cell.get_value() {
                DataRef::DateTime(time) if time.is_duration() => Some(ExcelDateTimeType::TimeDelta),
                DataRef::DateTime(_) => Some(ExcelDateTimeType::DateTime),
                _ => None,
            });
        }
        Ok(Self {
            sheet,
            strings,
            formats,
            from_1904,
        })
    }
}

/// What the outline has in the place of a part.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Itself,
    Styles,
    Sheet,
    Strings,
    Nothing,
}

/// Whatever the library could take for a sheet is one. It looks for `sheetData`.
fn roles<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    check: &Check<'_>,
) -> Result<Vec<Role>, ReadError> {
    let mut roles = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let part = entry(archive, index)?;
        let kind = PartKind::of(part.name_raw());
        roles.push(if kind == PartKind::Strings {
            Role::Strings
        } else {
            match (kind, count(part, "sheetData", 1, check)? > 0) {
                (PartKind::Styles, true) => return Err(STRANGE),
                (PartKind::Styles, false) => Role::Styles,
                (_, true) => Role::Sheet,
                (PartKind::Sheet, false) => Role::Nothing,
                _ => Role::Itself,
            }
        });
    }
    Ok(roles)
}

/// How many elements with this name begin before the XML ends or is broken. The
/// library reads the parts that stay as they are, so the limits of a tag are
/// for them too.
fn count(part: impl Read, name: &str, most: usize, check: &Check<'_>) -> Result<usize, ReadError> {
    let mut xml = Xml::new(part, check);
    // As in calamine, so that nothing is hidden from here that it would find.
    xml.reader.config_mut().check_end_names = false;
    let mut found = 0;
    while found < most {
        match xml.event() {
            Ok(Event::Start(start) | Event::Empty(start)) => {
                found += usize::from(start.local_name().as_ref() == name);
            }
            Ok(Event::Eof) | Err(BROKEN) => break,
            Ok(_) => {}
            Err(reason) => return Err(reason),
        }
    }
    Ok(found)
}

fn outline<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    roles: &[Role],
    sheet: &dyn Fn(usize) -> String,
) -> Result<Vec<u8>, ReadError> {
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (index, role) in roles.iter().enumerate() {
        let mut part = entry(archive, index)?;
        // The library looks for names that are text.
        let Ok(name) = String::from_utf8(part.name_raw().to_vec()) else {
            continue;
        };
        if *role == Role::Nothing || part.is_dir() {
            continue;
        }
        out.start_file(name, stored).map_err(invalid)?;
        match role {
            Role::Sheet => {
                let cells = sheet(index);
                write!(out, "<worksheet><sheetData>{cells}</sheetData></worksheet>")
            }
            Role::Strings => write!(out, "<sst><si><t>{index}</t></si></sst>"),
            _ => io::copy(&mut part, &mut out).map(|_| ()),
        }
        .map_err(invalid)?;
    }
    Ok(out.finish().map_err(invalid)?.into_inner())
}

/// The names that have a meaning in sheets and strings.
#[derive(Clone, Copy, PartialEq)]
enum Name {
    Strings,
    String,
    Inline,
    Run,
    RunStyle,
    Phonetic,
    PhoneticStyle,
    Letters,
    Extension,
    Data,
    Row,
    Cell,
    Formula,
    Value,
    Other,
}

impl Name {
    fn of(start: &BytesStart<'_>) -> Self {
        match start.local_name().as_ref() {
            "sst" => Self::Strings,
            "si" => Self::String,
            "is" => Self::Inline,
            "r" => Self::Run,
            "rPr" => Self::RunStyle,
            "rPh" => Self::Phonetic,
            "phoneticPr" => Self::PhoneticStyle,
            "t" => Self::Letters,
            "extLst" => Self::Extension,
            "sheetData" => Self::Data,
            "row" => Self::Row,
            "c" => Self::Cell,
            "f" => Self::Formula,
            "v" => Self::Value,
            _ => Self::Other,
        }
    }
}

/// How the value of a cell is written, by its attribute `t`.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Missing,
    Number,
    Shared,
    Bool,
    Text,
    Error,
    Date,
    Inline,
    Unknown,
}

struct Element {
    name: Name,
    empty: bool,
    row: Option<u32>,
    column: Option<u32>,
    style: Option<usize>,
    kind: Kind,
    /// White space at both ends of the letters counts.
    kept: bool,
}

impl Element {
    /// Every attribute has a name of its own, a sign and a value in quotes.
    fn of(start: &BytesStart<'_>, empty: bool) -> Result<Self, ReadError> {
        let mut element = Self {
            name: Name::of(start),
            empty,
            row: None,
            column: None,
            style: None,
            kind: Kind::Missing,
            kept: false,
        };
        for attribute in start.attributes() {
            let attribute = attribute.map_err(|_| STRANGE)?;
            let value = attribute.value.as_ref();
            match (element.name, attribute.key.as_ref()) {
                (Name::Row, "r") => element.row = Some(line(value)?),
                (Name::Cell, "r") => {
                    let letters = value.bytes().take_while(u8::is_ascii_alphabetic).count();
                    let (letters, digits) = value.split_at(letters);
                    element.column = Some(column(letters)?);
                    element.row = Some(line(digits)?);
                }
                // Some programs write nothing between the quotes.
                (Name::Cell, "s") if value.is_empty() => element.style = Some(0),
                (Name::Cell, "s") => element.style = Some(number(value)?),
                (Name::Cell, "t") => {
                    element.kind = match value {
                        "n" => Kind::Number,
                        "s" => Kind::Shared,
                        "b" => Kind::Bool,
                        "str" => Kind::Text,
                        "e" => Kind::Error,
                        "d" => Kind::Date,
                        "inlineStr" | "is" => Kind::Inline,
                        _ => Kind::Unknown,
                    }
                }
                (Name::Letters, "xml:space") => element.kept = value == "preserve",
                _ => {}
            }
        }
        Ok(element)
    }
}

fn number(digits: &str) -> Result<usize, ReadError> {
    if !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return Err(STRANGE);
    }
    digits.parse().map_err(|_| STRANGE)
}

fn line(digits: &str) -> Result<u32, ReadError> {
    match number(digits)? {
        line @ 1..=0x10_0000 => Ok(line as u32 - 1),
        _ => Err(STRANGE),
    }
}

fn column(letters: &str) -> Result<u32, ReadError> {
    if !(1..=3).contains(&letters.len()) {
        return Err(STRANGE);
    }
    let column = letters.bytes().fold(0, |column, letter| {
        column * 26 + u32::from(letter.to_ascii_uppercase() - b'A') + 1
    });
    (column <= super::MAX_COLUMN)
        .then(|| column - 1)
        .ok_or(STRANGE)
}

/// What may stand between the tags of an element that holds letters.
#[derive(Clone, Copy, PartialEq)]
enum Letters {
    All,
    /// No CDATA, which calamine leaves out here.
    Value,
    /// A number: nothing but its own characters.
    Plain,
}

/// Ends the reading inside a tag that is too long, before all of it is in memory.
struct Tags<R> {
    part: R,
    /// How the present event begins, as far as it is known.
    begin: [u8; 2],
    known: usize,
    /// What was read since then.
    used: usize,
    too_long: bool,
}

impl<R> Tags<R> {
    fn begins(&mut self, bytes: &[u8]) {
        for byte in bytes {
            if self.known == 2 {
                break;
            }
            // The mark at the start of a file is not part of the first tag.
            if !b"\xEF\xBB\xBF".contains(byte) {
                self.begin[self.known] = *byte;
                self.known += 1;
            }
        }
    }
}

impl<R: Read> Read for Tags<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // Comments, CDATA and instructions are as long as a text can be.
        if self.used > MAX_TAG && self.begin[0] == b'<' && !matches!(self.begin[1], b'!' | b'?') {
            self.too_long = true;
            return Err(io::Error::other("a tag is too long"));
        }
        let read = self.part.read(buffer)?;
        self.begins(&buffer[..read]);
        self.used += read;
        Ok(read)
    }
}

struct Xml<'a, R> {
    reader: Reader<BufReader<Tags<R>>>,
    buffer: Vec<u8>,
    check: &'a Check<'a>,
    events: u8,
    depth: usize,
}

impl<'a, R: Read> Xml<'a, R> {
    fn new(part: R, check: &'a Check<'a>) -> Self {
        let mut reader = Reader::from_reader(BufReader::new(Tags {
            part,
            begin: [0; 2],
            known: 0,
            used: 0,
            too_long: false,
        }));
        reader.config_mut().check_comments = false;
        Self {
            reader,
            buffer: Vec::new(),
            check,
            events: 0,
            depth: 0,
        }
    }

    /// The next event, within the limits.
    fn event(&mut self) -> Result<Event<'_>, ReadError> {
        self.buffer.clear();
        // What one long text needed is not needed for the next.
        if self.buffer.capacity() > LARGE {
            self.buffer.shrink_to(LARGE);
        }
        self.events = self.events.wrapping_add(1);
        if self.events == 0 {
            (self.check)()?;
        }
        let part = self.reader.get_mut();
        let begin = match part.buffer() {
            [first, second, ..] => Some([*first, *second]),
            _ => None,
        };
        let one = part.buffer().first().copied();
        let tags = part.get_mut();
        tags.used = 0;
        if let Some(begin) = begin {
            (tags.begin, tags.known) = (begin, 2);
        } else {
            (tags.begin, tags.known) = ([0; 2], 0);
            tags.begins(one.as_slice());
        }
        let Ok(event) = self.reader.read_event_into(&mut self.buffer) else {
            let too_long = self.reader.get_ref().get_ref().too_long;
            return Err(if too_long { STRANGE } else { BROKEN });
        };
        let start = match &event {
            Event::Start(start) => {
                self.depth += 1;
                start
            }
            Event::Empty(start) => start,
            Event::End(_) => {
                self.depth = self.depth.saturating_sub(1);
                return Ok(event);
            }
            _ => return Ok(event),
        };
        // The shortest attribute has four signs.
        let many = start.len() > 4 * MAX_ATTRIBUTES
            && start.attributes().with_checks(false).count() > MAX_ATTRIBUTES;
        if many || start.len() > MAX_TAG || self.depth > MAX_DEPTH {
            return Err(STRANGE);
        }
        Ok(event)
    }

    /// The next element inside the one that is open, or its end.
    fn child(&mut self) -> Result<Option<Element>, ReadError> {
        loop {
            match self.event()? {
                Event::Start(start) => return Element::of(&start, false).map(Some),
                Event::Empty(start) => return Element::of(&start, true).map(Some),
                Event::End(_) => return Ok(None),
                Event::Text(text) if text.trim_matches(SPACE).is_empty() => {}
                Event::Comment(_) | Event::PI(_) => {}
                Event::Eof => return Err(BROKEN),
                _ => return Err(STRANGE),
            }
        }
    }

    /// The next element inside `outer`, which may have no inside.
    fn inside(&mut self, outer: &Element) -> Result<Option<Element>, ReadError> {
        if outer.empty {
            return Ok(None);
        }
        self.child()
    }

    /// The first element, or nothing up to the end of the part.
    fn root(&mut self) -> Result<Option<Element>, ReadError> {
        loop {
            match self.event()? {
                Event::Start(start) => return Element::of(&start, false).map(Some),
                Event::Empty(start) => return Element::of(&start, true).map(Some),
                Event::Text(text) if text.trim_matches(SPACE).is_empty() => {}
                Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
                Event::Eof => return Ok(None),
                _ => return Err(STRANGE),
            }
        }
    }

    /// Pass over what is inside this element. No text of a cell is in there.
    fn skip(&mut self, element: &Element) -> Result<(), ReadError> {
        let mut depth = usize::from(!element.empty);
        while depth > 0 {
            let (start, deeper) = match self.event()? {
                Event::Start(start) => (start, 1),
                Event::Empty(start) => (start, 0),
                Event::End(_) => {
                    depth -= 1;
                    continue;
                }
                Event::Eof => return Err(BROKEN),
                Event::DocType(_) | Event::Decl(_) => return Err(STRANGE),
                _ => continue,
            };
            if !matches!(
                Name::of(&start),
                Name::Other | Name::Extension | Name::RunStyle | Name::PhoneticStyle
            ) {
                return Err(STRANGE);
            }
            depth += deeper;
        }
        Ok(())
    }

    /// Give the letters of this element to `each`.
    fn letters(
        &mut self,
        element: &Element,
        kind: Letters,
        each: &mut dyn FnMut(&str),
    ) -> Result<(), ReadError> {
        if element.empty {
            return Ok(());
        }
        loop {
            match self.event()? {
                Event::End(_) => return Ok(()),
                Event::Text(text) if kind == Letters::Plain => each(&text),
                Event::Text(text) => lines(&text, each),
                Event::CData(text) if kind == Letters::All => lines(&text, each),
                Event::GeneralRef(entity) if kind != Letters::Plain => {
                    letter(&entity, each)?;
                }
                Event::Comment(_) | Event::PI(_) if kind != Letters::Plain => {}
                Event::Eof => return Err(BROKEN),
                _ => return Err(STRANGE),
            }
        }
    }

    /// The content of `si` or `is`, added to `words`.
    fn string(&mut self, element: &Element, words: &mut Words) -> Result<(), ReadError> {
        let from = words.all.len();
        let mut length = 0;
        while let Some(part) = self.inside(element)? {
            match part.name {
                Name::Letters => length += self.text(&part, words)?,
                Name::Run => {
                    while let Some(part) = self.inside(&part)? {
                        match part.name {
                            Name::Letters => length += self.text(&part, words)?,
                            Name::RunStyle => self.skip(&part)?,
                            _ => return Err(STRANGE),
                        }
                    }
                }
                Name::Phonetic => self.phonetic(&part)?,
                Name::PhoneticStyle | Name::Extension => self.skip(&part)?,
                _ => return Err(STRANGE),
            }
            if length > MAX_TABLE_TEXT {
                // Only its length is still of interest.
                words.all.truncate(from);
            }
        }
        Quantity::TableText.within(length as u64, MAX_TABLE_TEXT)?;
        Ok(())
    }

    /// How the text is spoken. It is not part of it. Some files have `r` in it.
    fn phonetic(&mut self, element: &Element) -> Result<(), ReadError> {
        let mut depth = usize::from(!element.empty);
        while depth > 0 {
            match self.child()? {
                None => depth -= 1,
                Some(part) => match part.name {
                    Name::Letters => self.letters(&part, Letters::All, &mut |_| {})?,
                    Name::Run if depth == 1 => depth += usize::from(!part.empty),
                    Name::RunStyle if depth == 2 => self.skip(&part)?,
                    _ => return Err(STRANGE),
                },
            }
        }
        Ok(())
    }

    fn text(&mut self, element: &Element, words: &mut Words) -> Result<usize, ReadError> {
        words.begin(!element.kept);
        self.letters(element, Letters::All, &mut |part| words.add(part))?;
        words.end(true, self.check)
    }
}

/// XML has one sign for the end of a line, however the file writes it.
fn lines(mut text: &str, each: &mut dyn FnMut(&str)) {
    // Short lines go on together, or many of them would take long.
    let mut short = String::new();
    while let Some((line, rest)) = text.split_once('\r') {
        if short.len() + line.len() >= 4096 {
            each(&short);
            short.clear();
        }
        if line.len() >= 4096 {
            each(line);
        } else {
            short.push_str(line);
        }
        short.push('\n');
        text = rest.strip_prefix('\n').unwrap_or(rest);
    }
    each(&short);
    each(text);
}

fn letter(entity: &BytesRef<'_>, each: &mut dyn FnMut(&str)) -> Result<(), ReadError> {
    if let Some(text) = resolve_xml_entity(entity) {
        each(text);
    } else {
        let letter = entity.resolve_char_ref().map_err(invalid)?.ok_or(STRANGE)?;
        each(letter.encode_utf8(&mut [0; 4]));
    }
    Ok(())
}

/// Texts one after another. Of a text that is longer than a table may be, only
/// the length is known in the end.
#[derive(Default)]
struct Words {
    all: String,
    /// Where the present text begins.
    start: usize,
    trimmed: bool,
    length: usize,
    /// Its length without the white space at the end.
    last: usize,
    /// All of it is in `all` so far.
    whole: bool,
}

impl Words {
    fn begin(&mut self, trimmed: bool) {
        *self = Self {
            start: self.all.len(),
            trimmed,
            whole: true,
            all: std::mem::take(&mut self.all),
            ..Self::default()
        };
    }

    fn add(&mut self, mut part: &str) {
        let mut content = part.len();
        if self.trimmed {
            if self.length == 0 {
                part = part.trim_start_matches(SPACE);
            }
            content = part.trim_end_matches(SPACE).len();
        }
        if content > 0 {
            self.last = self.length + content;
        }
        self.length += part.len();
        if self.whole {
            let room = MAX_TABLE_TEXT - (self.all.len() - self.start);
            if part.len() <= room {
                self.all.push_str(part);
            } else {
                // White space that is too long counts only if more follows.
                self.whole = false;
                if content <= room {
                    self.all.push_str(&part[..content]);
                }
            }
        }
    }

    /// The length as it is written. Escapes only make a text shorter.
    fn end(&mut self, escaped: bool, check: &Check<'_>) -> Result<usize, ReadError> {
        if self.last > MAX_TABLE_TEXT {
            self.all.truncate(self.start);
            return Ok(self.last);
        }
        self.all.truncate(self.start + self.last);
        if escaped {
            if let Some(text) = unescaped(&self.all[self.start..], check)? {
                self.all.truncate(self.start);
                self.all.push_str(&text);
            }
        }
        Ok(self.last)
    }
}

/// Excel writes some characters as `_x000D_`: a unit of UTF-16 in hexadecimal.
/// A half of a pair without the other half is no character.
fn unescaped(text: &str, check: &Check<'_>) -> Result<Option<String>, ReadError> {
    let unit = |at: usize| {
        let bytes = text.as_bytes().get(at..at + 7)?;
        let [b'_', b'x', digits @ .., b'_'] = bytes else {
            return None;
        };
        digits.iter().try_fold(0, |unit, digit| {
            let digit = char::from(*digit).to_digit(16)?;
            Some(unit * 16 + digit as u16)
        })
    };
    let next = |from: usize| {
        let mut signs = text[from..].match_indices("_x");
        signs.find_map(|(at, _)| Some((from + at, unit(from + at)?)))
    };
    let Some(mut found) = next(0) else {
        return Ok(None);
    };
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for count in 1_usize.. {
        if count % 4096 == 0 {
            check()?;
        }
        let (at, first) = found;
        out.push_str(&text[copied..at]);
        copied = at + 7;
        let second = unit(copied).filter(|unit| (0xDC00..0xE000).contains(unit));
        let pair = match second {
            Some(second) if (0xD800..0xDC00).contains(&first) => {
                copied += 7;
                [first, second]
            }
            _ => [first, 0],
        };
        let letter = char::decode_utf16(pair).next();
        out.push(
            letter
                .and_then(Result::ok)
                .unwrap_or(char::REPLACEMENT_CHARACTER),
        );
        let Some(more) = next(copied) else { break };
        found = more;
    }
    out.push_str(&text[copied..]);
    Ok(Some(out))
}

/// The shared strings, all in one text.
#[derive(Default)]
pub(super) struct Strings {
    all: String,
    ends: Vec<u32>,
}

impl Strings {
    /// The letters are at most `most`, the size of the part.
    pub(super) fn read(part: impl Read, most: usize, check: &Check<'_>) -> Result<Self, ReadError> {
        let mut xml = Xml::new(part, check);
        let root = xml.root()?.ok_or(BROKEN)?;
        if root.name != Name::Strings {
            return Err(STRANGE);
        }
        let mut ends = Vec::new();
        let mut words = Words::default();
        words.all.reserve_exact(most);
        while let Some(part) = xml.inside(&root)? {
            match part.name {
                Name::String => {
                    xml.string(&part, &mut words)?;
                    ends.push(u32::try_from(words.all.len()).map_err(invalid)?);
                }
                Name::Extension => xml.skip(&part)?,
                _ => return Err(STRANGE),
            }
        }
        if xml.root()?.is_some() {
            return Err(STRANGE);
        }
        Ok(Self {
            all: words.all,
            ends,
        })
    }

    pub(super) fn get(&self, index: usize) -> Option<&str> {
        let end = *self.ends.get(index)? as usize;
        let start = index.checked_sub(1).map_or(0, |last| self.ends[last]) as usize;
        self.all.get(start..end)
    }
}

/// What a cell holds.
enum Found {
    Nothing,
    /// The letters that were read last.
    Words,
    Shared(usize),
    Value(Data),
}

struct Sheet {
    strings: Strings,
    plan: Plan,
}

impl Sheet {
    fn read(&self, part: impl Read, grid: &mut Grid, check: &Check<'_>) -> Result<(), ReadError> {
        let mut xml = Xml::new(part, check);
        let root = xml.root()?.ok_or(BROKEN)?;
        if root.empty {
            return Err(BROKEN);
        }
        let data = loop {
            let element = xml.child()?.ok_or(BROKEN)?;
            if element.name == Name::Data {
                break element;
            }
            xml.skip(&element)?;
        };
        if data.empty {
            return Ok(());
        }
        let mut words = Words::default();
        // A row or a cell without a position follows the one before.
        let (mut at_row, mut at_column) = (0_u32, 0_u32);
        while let Some(row) = xml.child()? {
            if row.name != Name::Row {
                return Err(STRANGE);
            }
            at_row = row.row.unwrap_or(at_row);
            while let Some(cell) = xml.inside(&row)? {
                match cell.name {
                    Name::Cell => {}
                    Name::Extension => {
                        xml.skip(&cell)?;
                        continue;
                    }
                    _ => return Err(STRANGE),
                }
                at_column = cell.column.unwrap_or(at_column);
                let at = (cell.row.unwrap_or(at_row), at_column);
                at_column = at_column.saturating_add(1);
                let value = match self.cell(&mut xml, &cell, &mut words)? {
                    _ if !grid.wants(at) => continue,
                    Found::Nothing => continue,
                    Found::Words => Cow::Borrowed(words.all.as_str()),
                    Found::Shared(index) => self.strings.get(index).ok_or(BROKEN)?.into(),
                    Found::Value(value) => text(value).into(),
                };
                if value.is_empty() {
                    grid.clear(at, check)?;
                } else {
                    grid.add(at, &value);
                }
            }
            at_row = at_row.saturating_add(1);
            at_column = 0;
        }
        // calamine reads nothing after the cells either.
        Ok(())
    }

    /// calamine takes the last of the parts, Excel the only one that counts.
    fn cell<R: Read>(
        &self,
        xml: &mut Xml<'_, R>,
        cell: &Element,
        words: &mut Words,
    ) -> Result<Found, ReadError> {
        words.all.clear();
        let mut found = Found::Nothing;
        let mut order = 0;
        while let Some(part) = xml.inside(cell)? {
            let place = match part.name {
                Name::Formula => 1,
                Name::Value => 2,
                Name::Inline => 3,
                Name::Extension => 4,
                _ => return Err(STRANGE),
            };
            if place <= order {
                return Err(STRANGE);
            }
            order = place;
            match part.name {
                Name::Formula => xml.letters(&part, Letters::All, &mut |_| {})?,
                Name::Value => found = self.value(xml, cell, &part, words)?,
                Name::Inline => {
                    words.all.clear();
                    xml.string(&part, words)?;
                    found = Found::Words;
                }
                _ => xml.skip(&part)?,
            }
        }
        Ok(found)
    }

    fn value<R: Read>(
        &self,
        xml: &mut Xml<'_, R>,
        cell: &Element,
        part: &Element,
        words: &mut Words,
    ) -> Result<Found, ReadError> {
        let letters = match cell.kind {
            Kind::Missing | Kind::Number | Kind::Shared | Kind::Bool => Letters::Plain,
            Kind::Text | Kind::Error | Kind::Date => Letters::Value,
            Kind::Inline => {
                // The text is in `is`.
                xml.letters(part, Letters::All, &mut |_| {})?;
                return Ok(Found::Nothing);
            }
            Kind::Unknown => return Err(STRANGE),
        };
        words.begin(false);
        xml.letters(part, letters, &mut |part| words.add(part))?;
        let length = words.end(cell.kind == Kind::Text, xml.check)?;
        Quantity::TableText.within(length as u64, MAX_TABLE_TEXT)?;
        let value = words.all.as_str();
        if letters == Letters::Plain && value.is_empty() {
            return Ok(Found::Nothing);
        }
        Ok(match cell.kind {
            Kind::Shared => match value.trim_ascii() {
                "" => return Err(STRANGE),
                index => match number(index)? {
                    index if self.strings.get(index).is_some() => Found::Shared(index),
                    _ => return Err(BROKEN),
                },
            },
            Kind::Bool => match value.trim() {
                "" => Found::Nothing,
                "0" => Found::Value(Data::Bool(false)),
                "1" => Found::Value(Data::Bool(true)),
                word if word.eq_ignore_ascii_case("false") => Found::Value(Data::Bool(false)),
                word if word.eq_ignore_ascii_case("true") => Found::Value(Data::Bool(true)),
                _ => return Err(BROKEN),
            },
            Kind::Error => match value.parse::<CellErrorType>() {
                Ok(error) => Found::Value(Data::Error(error)),
                Err(_) => Found::Words,
            },
            Kind::Missing | Kind::Number => match value.trim_ascii().parse() {
                Ok(number) => Found::Value(self.number(number, cell.style)),
                Err(_) if cell.kind == Kind::Missing => Found::Words,
                Err(_) => return Err(BROKEN),
            },
            _ => Found::Words,
        })
    }

    fn number(&self, number: f64, style: Option<usize>) -> Data {
        match style.and_then(|style| *self.plan.formats.get(style)?) {
            Some(kind) => Data::DateTime(ExcelDateTime::new(number, kind, self.plan.from_1904)),
            None => Data::Float(number),
        }
    }
}
