//! Very long texts in an .xlsx file. The library holds a text three times at
//! once while it reads it. One that is longer than a whole table may be is
//! therefore replaced by a mark with its length before the library sees it.
use super::{invalid, Checked, PartKind, ReadError, MAX_TABLE_TEXT};
use std::{
    io::{Cursor, Read, Write},
    ops::Range,
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

/// Around the length in a mark. No character of any language.
const MARK: char = '\u{F8FF}';

/// Finds the long texts of one part: all that is between two tags.
#[derive(Default)]
pub(super) struct Finder {
    at: usize,
    /// Where the text began that `at` is in, or the last one.
    start: usize,
    inside: Inside,
    /// The last three bytes.
    last: [u8; 3],
    pub(super) found: Vec<Range<usize>>,
}

/// Comments and quoted parts belong to the text around them, whatever they
/// contain.
#[derive(Clone, Copy, Default, PartialEq)]
enum Inside {
    #[default]
    Text,
    /// After `<`, and after `<!`.
    Open,
    Special,
    Tag,
    Until(&'static [u8]),
}

impl Finder {
    pub(super) fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.last = [self.last[1], self.last[2], byte];
            self.at += 1;
            self.inside = match (self.inside, byte) {
                (Inside::Text, b'<') => Inside::Open,
                (Inside::Open, b'!') => Inside::Special,
                (Inside::Open, b'?') => Inside::Until(b"?>"),
                (Inside::Open, _) => {
                    let end = self.at - 2;
                    if end - self.start > MAX_TABLE_TEXT {
                        self.found.push(self.start..end);
                    }
                    Inside::Tag
                }
                (Inside::Special, b'-') => Inside::Until(b"-->"),
                (Inside::Special, b'[') => Inside::Until(b"]]>"),
                (Inside::Special, _) => Inside::Until(b">"),
                (Inside::Until(end), b'>') if self.last.ends_with(end) => Inside::Text,
                (Inside::Tag, b'>') => {
                    self.start = self.at;
                    Inside::Text
                }
                (inside, _) => inside,
            };
        }
    }
}

/// The same workbook with a mark for each of these texts, by part.
pub(super) fn marked(
    reader: Checked<'_>,
    found: &[(usize, Vec<Range<usize>>)],
) -> Result<Vec<u8>, ReadError> {
    let mut archive = ZipArchive::new(reader).map_err(invalid)?;
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let Some((_, texts)) = found.iter().find(|(part, _)| *part == index) else {
            let part = archive.by_index_raw(index).map_err(invalid)?;
            out.raw_copy_file(part).map_err(invalid)?;
            continue;
        };
        let mut part = archive.by_index(index).map_err(invalid)?;
        let options = SimpleFileOptions::default();
        let name = part.name().map_err(invalid)?.into_owned();
        out.start_file(name, options).map_err(invalid)?;
        let mut at = 0;
        for text in texts {
            let kept = (text.start - at) as u64;
            std::io::copy(&mut part.by_ref().take(kept), &mut out).map_err(invalid)?;
            write!(out, "{MARK}{}{MARK}", text.len()).map_err(invalid)?;
            let left_out = &mut part.by_ref().take(text.len() as u64);
            std::io::copy(left_out, &mut std::io::sink()).map_err(invalid)?;
            at = text.end;
        }
        std::io::copy(&mut part, &mut out).map_err(invalid)?;
    }
    Ok(out.finish().map_err(invalid)?.into_inner())
}

/// The length of a text in which marks stand for what was left out.
pub(super) fn length(text: &str) -> usize {
    let parts = text.split(MARK).enumerate();
    parts.fold(0, |all, (index, part)| {
        let left_out = if index % 2 == 1 {
            part.parse().ok()
        } else {
            None
        };
        all.saturating_add(left_out.unwrap_or(part.len()))
    })
}

impl PartKind {
    /// Whether the library keeps the texts of this part.
    pub(super) fn has_texts(self) -> bool {
        matches!(self, Self::Sheet | Self::Strings)
    }
}
