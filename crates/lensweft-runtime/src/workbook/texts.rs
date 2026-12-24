//! The texts of one part of an .xlsx file, counted without keeping them. The
//! same XML reader with the same settings as in calamine reads them, so both
//! agree on where a text ends. What calamine would hold is known before it runs.
use super::{Quantity, ReadError, MAX_TABLE_TEXT};
use quick_xml::{
    escape::resolve_xml_entity,
    events::{BytesRef, BytesStart, Event},
    name::{LocalName, QName},
    Reader,
};
use std::io::BufRead;

/// Bytes that calamine takes for one part, by its way of reading.
#[derive(Default)]
pub(super) struct Need {
    /// Until the sheet is read.
    pub(super) kept: usize,
    /// At most at one time, `kept` included.
    pub(super) peak: usize,
}

/// `root` holds the texts: calamine reads nothing before or after it. What it
/// refuses ends the count without an error, because it may never read this part.
pub(super) fn need(reader: impl BufRead, root: &str) -> Result<Need, ReadError> {
    let mut reader = Reader::from_reader(reader);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.check_comments = false;
    let mut buffer = Vec::new();
    let mut count = Count::default();
    let mut inside = false;
    loop {
        buffer.clear();
        let Ok(event) = reader.read_event_into(&mut buffer) else {
            break;
        };
        match &event {
            Event::Eof => break,
            Event::Start(start) if start.local_name().as_ref() == root => inside = true,
            Event::End(end) if inside && end.local_name().as_ref() == root => break,
            Event::Empty(start) if start.local_name().as_ref() == root => break,
            event if inside => count.event(event)?,
            _ => {}
        }
        count.buffer(buffer.len());
    }
    // calamine can fail in the middle of a text too.
    let unfinished = count.text.as_ref().map_or(0, |text| text.decoded);
    count.peak(unfinished + count.string.as_ref().map_or(0, Pieces::held));
    Ok(count.need)
}

#[derive(Default)]
struct Count {
    need: Need,
    /// calamine has a buffer for each of: elements, strings, texts. None shrinks.
    buffers: [usize; 3],
    string: Option<Pieces>,
    /// The end tag of the string, and that of the text.
    string_name: String,
    text: Option<Text>,
    text_name: String,
}

/// A shared or inline string, which can be in pieces with their own format.
#[derive(Default)]
struct Pieces {
    rich: bool,
    phonetic: bool,
    length: usize,
    capacity: usize,
}

/// One text, while it is read.
#[derive(Default)]
struct Text {
    /// White space at both ends does not count.
    trimmed: bool,
    decoded: usize,
    length: usize,
    /// White space that counts only if something follows.
    after: usize,
}

impl Count {
    fn event(&mut self, event: &Event<'_>) -> Result<(), ReadError> {
        match (event, &mut self.text) {
            (Event::Start(start), None) => self.start(start),
            (Event::Empty(start), None) => {
                self.start(start);
                return self.end(start.name(), start.local_name());
            }
            (Event::Empty(start), Some(_)) => return self.end(start.name(), start.local_name()),
            (Event::End(end), _) => return self.end(end.name(), end.local_name()),
            (Event::Text(part), Some(text)) => text.add(&part.xml10_content()),
            (Event::CData(part), Some(text)) => text.add(&part.xml10_content()),
            (Event::GeneralRef(entity), Some(text)) => text.entity(entity),
            _ => {}
        }
        Ok(())
    }

    fn start(&mut self, start: &BytesStart<'_>) {
        let local = start.local_name();
        match (local.as_ref(), &mut self.string) {
            ("si" | "is", None) => {
                self.string = Some(Pieces::default());
                self.string_name.clear();
                self.string_name.push_str(start.name().as_ref());
            }
            ("r", Some(string)) => string.rich = true,
            ("rPh", Some(string)) => string.phonetic = true,
            ("t" | "v", Some(string)) if string.phonetic => {}
            (kind @ ("t" | "v"), _) => {
                let space = start.try_get_attribute("xml:space").ok().flatten();
                let kept = space.is_some_and(|space| space.value.as_ref() == "preserve");
                self.text = Some(Text {
                    trimmed: kind == "t" && !kept,
                    ..Text::default()
                });
                self.text_name.clear();
                self.text_name.push_str(start.name().as_ref());
            }
            _ => {}
        }
    }

    fn end(&mut self, name: QName<'_>, local: LocalName<'_>) -> Result<(), ReadError> {
        if self.text.is_some() {
            if name.as_ref() == self.text_name {
                return self.end_of_text();
            }
        } else if let Some(string) = &mut self.string {
            if name.as_ref() == self.string_name {
                self.need.kept += size_of::<String>() + string.held();
                self.string = None;
            } else if local.as_ref() == "rPh" {
                string.phonetic = false;
            }
        }
        Ok(())
    }

    /// calamine holds the text decoded, trimmed, and in its string: never more
    /// than now, until the next text ends.
    fn end_of_text(&mut self) -> Result<(), ReadError> {
        let Some(text) = self.text.take() else {
            return Ok(());
        };
        Quantity::TableText.within(text.length as u64, MAX_TABLE_TEXT)?;
        let mut held = text.decoded + text.length;
        if let Some(string) = &mut self.string {
            string.add(text.length);
            held += string.held();
        }
        self.peak(held);
        Ok(())
    }

    fn buffer(&mut self, length: usize) {
        let place = match (&self.string, &self.text) {
            (_, Some(_)) => 2,
            (Some(_), _) => 1,
            _ => 0,
        };
        if length > self.buffers[place] {
            self.buffers[place] = length;
        }
    }

    fn peak(&mut self, held: usize) {
        let [elements, strings, texts] = self.buffers;
        let held = self.need.kept + elements + strings + texts + held;
        self.need.peak = self.need.peak.max(held);
    }
}

impl Pieces {
    /// The first text is taken as it is. A string in pieces grows as strings do.
    fn add(&mut self, piece: usize) {
        self.length += piece;
        if self.length > self.capacity {
            self.capacity = if self.rich {
                self.length.max(2 * self.capacity).max(8)
            } else {
                self.length
            };
            self.rich = true;
        }
    }

    fn held(&self) -> usize {
        // The unused end of a large block is never touched.
        let used = match self.capacity {
            0 => return 0,
            small @ 0..0x10_0000 => small,
            _ => self.length,
        };
        (used + 8).next_multiple_of(16).max(32)
    }
}

impl Text {
    fn entity(&mut self, entity: &BytesRef<'_>) {
        if let Some(text) = resolve_xml_entity(entity) {
            self.add(text);
        } else if let Ok(Some(letter)) = entity.resolve_char_ref() {
            self.add(letter.encode_utf8(&mut [0; 4]));
        }
    }

    fn add(&mut self, part: &str) {
        self.decoded += part.len();
        let mut part = part;
        if self.trimmed {
            const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];
            if self.length == 0 {
                part = part.trim_start_matches(SPACE);
            }
            let end = part.trim_end_matches(SPACE);
            let after = part.len() - end.len();
            if end.is_empty() {
                self.after += after;
                return;
            }
            self.length += std::mem::replace(&mut self.after, after);
            part = end;
        }
        self.length += unescaped(part);
    }
}

/// The length without the escapes of Excel: `_x0041_` is one letter. One that a
/// comment or an entity cuts in two is counted as it is written.
fn unescaped(text: &str) -> usize {
    let mut length = text.len();
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        let digits = rest.get(at + 2..at + 6);
        let digits = digits.filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()));
        let unit = digits.and_then(|digits| u16::from_str_radix(digits, 16).ok());
        match unit {
            Some(unit) if rest.as_bytes().get(at + 6) == Some(&b'_') => {
                length -= 7;
                length += match unit {
                    0..0x80 => 1,
                    // Half of a pair, which is four bytes.
                    0x80..0x800 | 0xD800..0xE000 => 2,
                    _ => 3,
                };
                rest = &rest[at + 7..];
            }
            _ => rest = &rest[at + 1..],
        }
    }
    length
}
