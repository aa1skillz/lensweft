//! The old binary format. calamine reads every sheet at once and cannot be
//! interrupted there, so its work is bounded before it starts: each cell record
//! belongs to one sheet only, shared text is counted once per cell that uses
//! it, and formulas, names and merged areas, which this version never shows,
//! are taken out.
use super::{invalid, Check, ReadError, MAX_TABLE_FILE_BYTES, MAX_TABLE_TEXT};
use cfb::CompoundFile;
use std::{
    collections::HashSet,
    io::{Cursor, Read, Seek, Write},
};

/// Counted as three bytes for each stored character.
const MAX_SHARED_TEXT: usize = 3 * MAX_TABLE_TEXT;

const FORMULA: u16 = 0x0006;
const END: u16 = 0x000A;
const EXTERN_SHEET: u16 = 0x0017;
const NAME: u16 = 0x0018;
const CONTINUE: u16 = 0x003C;
const BOUND_SHEET: u16 = 0x0085;
const MERGED: u16 = 0x00E5;
const SHARED_STRINGS: u16 = 0x00FC;
const SHARED_CELL: u16 = 0x00FD;
const ARRAY: u16 = 0x0221;
const SHARED_FORMULA: u16 = 0x04BC;
const BEGIN: u16 = 0x0809;

/// The same workbook, reduced to what calamine reads in bounded time and memory.
pub(super) fn bounded(reader: impl Read + Seek, check: &Check<'_>) -> Result<Vec<u8>, ReadError> {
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
    reduce(&mut stream, check)?;
    let mut file = CompoundFile::create(Cursor::new(Vec::new())).map_err(invalid)?;
    let mut book = file.create_stream("Workbook").map_err(invalid)?;
    book.write_all(&stream).map_err(invalid)?;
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

fn reduce(stream: &mut [u8], check: &Check<'_>) -> Result<(), ReadError> {
    let mut begins = HashSet::new();
    let mut sheets = Vec::new();
    let mut strings: Option<Vec<usize>> = None;
    let mut shared = 0;
    let mut globals = true;
    let mut at = 0;
    // Some writers pad the end. What follows the last whole record is not read.
    while let Some((kind, end)) = record(stream, at) {
        check()?;
        let content = at + 4;
        match kind {
            BEGIN => {
                begins.insert(at);
            }
            END => globals = false,
            BOUND_SHEET if globals => {
                sheets.push(long(&stream[..end], content).ok_or(ReadError::InvalidWorkbook)?);
            }
            SHARED_STRINGS if globals => {
                let mut parts = vec![&stream[content..end]];
                let mut next = end;
                while let Some((CONTINUE, end)) = record(stream, next) {
                    parts.push(&stream[next + 4..end]);
                    next = end;
                }
                let lengths = lengths(&parts).ok_or(ReadError::InvalidWorkbook)?;
                if strings.replace(lengths).is_some() {
                    return Err(ReadError::InvalidWorkbook);
                }
            }
            SHARED_CELL => {
                let index = long(&stream[..end], content + 6);
                let length = index.and_then(|index| strings.as_ref()?.get(index));
                // At most three bytes of UTF-8 for one stored character.
                shared += length.map_or(0, |length| length * 3);
                if shared > MAX_SHARED_TEXT {
                    return Err(ReadError::TooLarge);
                }
            }
            EXTERN_SHEET | NAME | MERGED | ARRAY | SHARED_FORMULA => {
                stream[at..at + 2].fill(0);
            }
            // The saved value stays; the length of the formula becomes zero.
            FORMULA if end >= content + 22 => stream[content + 20..content + 22].fill(0),
            _ => {}
        }
        at = end;
    }
    // Sheets that start inside one another would be read again and again.
    let mut seen = HashSet::new();
    if sheets
        .iter()
        .all(|start| begins.contains(start) && seen.insert(start))
    {
        Ok(())
    } else {
        Err(ReadError::InvalidWorkbook)
    }
}

/// The characters in each shared string. A string can go on in the next part,
/// where a new flag says how wide its remaining characters are.
fn lengths(parts: &[&[u8]]) -> Option<Vec<usize>> {
    let mut parts = parts.iter().copied();
    let mut left = parts.next()?.get(8..)?;
    let mut found = Vec::new();
    loop {
        if left.is_empty() {
            match parts.next() {
                None => return Some(found),
                Some(part) => left = part,
            }
        }
        let count = usize::from(word(left, 0)?);
        let flags = *left.get(2)?;
        left = &left[3..];
        let mut extra = 0;
        if flags & 8 != 0 {
            extra += usize::from(word(left, 0)?) * 4;
            left = &left[2..];
        }
        if flags & 4 != 0 {
            extra += long(left, 0)?;
            left = &left[4..];
        }
        let mut wide = flags & 1 != 0;
        let mut rest = count;
        loop {
            let width = if wide { 2 } else { 1 };
            let here = rest.min(left.len() / width);
            left = &left[here * width..];
            rest -= here;
            if rest == 0 {
                break;
            }
            let (flag, part) = parts.next()?.split_first()?;
            wide = flag & 1 != 0;
            left = part;
        }
        while extra > left.len() {
            extra -= left.len();
            left = parts.next()?;
        }
        left = &left[extra..];
        found.push(count);
    }
}
