//! Bounded CSV suggestions from a file explicitly chosen for inspection.
use super::{
    parser::{self, Extent},
    Delimiter,
};
use crate::{
    check_budget,
    file_encoding::{DecodeInput, FileEncoding},
    limits::{MAX_TABLE_COLUMNS, MAX_TABLE_FILE_BYTES},
    Check, ReadError, SelectedFile,
};
use encoding_rs::{Encoding, UTF_8};
use lensweft_wait::{Deadline, WaitControl};
use std::{borrow::Cow, collections::HashSet, sync::Arc};

const SAMPLE_BYTES: usize = 32 * 1024;
const CHECK_ROWS: usize = 8;
const DISPLAY_ROWS: usize = 4;
const DISPLAY_COLUMNS: usize = 8;
const DISPLAY_CHARACTERS: usize = 80;

/// Why the sample suggests this encoding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EncodingReason {
    ByteOrderMark,
    ValidUtf8,
    VietnameseMarks,
    WindowsEncoding,
}

/// A sample for the current form only. Columns or rows can be clipped for display.
pub struct CsvPreview {
    pub encoding: FileEncoding,
    pub encoding_reason: EncodingReason,
    pub delimiter: Option<Delimiter>,
    /// Every viable split gives a single column, including the comma split.
    pub single_column: bool,
    pub matched_rows: usize,
    pub column_count: usize,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl std::fmt::Debug for CsvPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CsvPreview")
            .field("encoding", &self.encoding)
            .field("encoding_reason", &self.encoding_reason)
            .field("delimiter", &self.delimiter)
            .field("column_count", &self.column_count)
            .finish_non_exhaustive()
    }
}

/// Inspect a bounded prefix of the exact local file the user just picked or
/// explicitly confirmed with Check file. Only a trusted host can make that
/// decision. The selection never produces a run grant.
pub fn check_selected(
    path: String,
    control: Arc<WaitControl>,
    deadline: Deadline,
) -> Result<CsvPreview, ReadError> {
    let check = || check_budget(&control, deadline);
    let held = SelectedFile::hold_up_to(
        path,
        MAX_TABLE_FILE_BYTES as u64,
        Arc::clone(&control),
        deadline,
    )?;
    inspect(held, &check)
}

/// Inspect a bounded prefix of a file already held by the trusted picker.
pub fn check_held(
    held: &SelectedFile,
    control: &WaitControl,
    deadline: Deadline,
) -> Result<CsvPreview, ReadError> {
    inspect(held.share()?, &|| check_budget(control, deadline))
}

fn inspect(held: SelectedFile, check: &Check<'_>) -> Result<CsvPreview, ReadError> {
    let pinned = held.capture_prefix(SAMPLE_BYTES, check)?;
    let complete = pinned.source_len == pinned.bytes.len();
    let preview = propose(&pinned.bytes, complete, check);
    pinned.compare(check)?;
    preview
}

/// Whether the text has Vietnamese tone marks and each one stands on a vowel.
/// The same bytes are letters in a Western European file, and "ò" (the dot
/// below) stands behind a vowel in common words such as "può". That mark alone
/// needs one of the letters that only Vietnamese has.
fn has_vietnamese_marks(text: &str) -> bool {
    const VOWELS: &str = "aăâeêioôơuưyAĂÂEÊIOÔƠUƯY";
    let mut previous = ' ';
    let (mut found, mut sure) = (false, false);
    for ch in text.chars() {
        sure |= "đăơưĐĂƠƯ".contains(ch);
        if matches!(
            ch,
            '\u{0300}' | '\u{0301}' | '\u{0303}' | '\u{0309}' | '\u{0323}'
        ) {
            if !VOWELS.contains(previous) {
                return false;
            }
            found = true;
            sure |= !matches!(ch, '\u{0309}' | '\u{0323}');
        }
        previous = ch;
    }
    found && sure
}

fn text<'a>(
    bytes: &'a [u8],
    complete: bool,
    check: &Check<'_>,
) -> Result<(Cow<'a, str>, FileEncoding, EncodingReason), ReadError> {
    use EncodingReason::{ByteOrderMark, ValidUtf8, VietnameseMarks, WindowsEncoding};
    use FileEncoding::{Utf16, Utf8, Windows1252, Windows1258};
    let input = if complete {
        DecodeInput::CsvSample
    } else {
        DecodeInput::CsvPrefix
    };
    let decode = |encoding: FileEncoding| encoding.decode(bytes, SAMPLE_BYTES * 3, input, check);
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        let choice = if encoding == UTF_8 { Utf8 } else { Utf16 };
        return Ok((decode(choice)?, choice, ByteOrderMark));
    }
    match decode(Utf8) {
        Ok(text) => return Ok((text, Utf8, ValidUtf8)),
        Err(ReadError::InvalidEncoding { .. }) => (),
        Err(error) => return Err(error),
    }
    let western = decode(Windows1252);
    match decode(Windows1258) {
        Ok(vietnamese) if has_vietnamese_marks(&vietnamese) => {
            Ok((vietnamese, Windows1258, VietnameseMarks))
        }
        Ok(vietnamese) => match western {
            Ok(western) => Ok((western, Windows1252, WindowsEncoding)),
            Err(ReadError::InvalidEncoding { .. }) => {
                Ok((vietnamese, Windows1258, WindowsEncoding))
            }
            Err(error) => Err(error),
        },
        Err(ReadError::InvalidEncoding { .. }) => Ok((western?, Windows1252, WindowsEncoding)),
        Err(error) => Err(error),
    }
}

fn display_cell(cell: String) -> String {
    let mut chars = cell.chars();
    let mut shown: String = chars.by_ref().take(DISPLAY_CHARACTERS).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    shown
}

struct Sample {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
    matched_rows: usize,
}

fn read(
    text: &str,
    delimiter: Delimiter,
    extent: Extent,
    check: &Check<'_>,
) -> Result<Option<Sample>, ReadError> {
    let mut records = parser::checked_records(
        text,
        delimiter.character(),
        extent,
        MAX_TABLE_COLUMNS,
        check,
    );
    let columns = match records.next() {
        Some((_, Ok(columns))) if !columns.is_empty() => columns,
        Some((_, Err(parser::Failure::Check(error)))) => return Err(error),
        _ => return Ok(None),
    };
    let mut names = HashSet::new();
    if columns
        .iter()
        .any(|name| name.trim().is_empty() || !names.insert(name))
    {
        return Ok(None);
    }
    let mut rows = Vec::new();
    let mut matched_rows = 0;
    for (_, record) in records.take(CHECK_ROWS) {
        match record {
            Ok(cells) if cells.len() == columns.len() => {
                matched_rows += 1;
                if rows.len() < DISPLAY_ROWS {
                    rows.push(
                        cells
                            .into_iter()
                            .take(DISPLAY_COLUMNS)
                            .map(display_cell)
                            .collect(),
                    );
                }
            }
            Err(parser::Failure::Check(error)) => return Err(error),
            _ => return Ok(None),
        }
    }
    Ok(Some(Sample {
        columns,
        rows,
        matched_rows,
    }))
}

/// Only a uniquely matching multi-column sample warrants a runtime refusal.
pub(super) fn different_separator(
    text: &str,
    selected: Delimiter,
    check: &Check<'_>,
) -> Result<Option<Delimiter>, ReadError> {
    let end = text.floor_char_boundary(text.len().min(SAMPLE_BYTES));
    let extent = if end == text.len() {
        Extent::Whole
    } else {
        Extent::Prefix
    };
    let mut found = None;
    for delimiter in Delimiter::ALL
        .into_iter()
        .filter(|&choice| choice != selected)
    {
        if read(&text[..end], delimiter, extent, check)?
            .is_some_and(|sample| sample.columns.len() > 1 && sample.matched_rows > 0)
        {
            if found.is_some() {
                return Ok(None);
            }
            found = Some(delimiter);
        }
    }
    Ok(found)
}

fn propose(bytes: &[u8], complete: bool, check: &Check<'_>) -> Result<CsvPreview, ReadError> {
    let (text, encoding, encoding_reason) = text(bytes, complete, check)?;
    let extent = if complete {
        Extent::Whole
    } else {
        Extent::Prefix
    };
    let mut samples = Vec::new();
    for delimiter in Delimiter::ALL {
        if let Some(sample) = read(&text, delimiter, extent, check)? {
            samples.push((delimiter, sample));
        }
    }
    // Require a unique multi-column split. A decimal comma in a value cannot
    // win over a delimiter whose header and sampled rows split consistently.
    let multi = samples
        .iter()
        .filter(|(_, sample)| sample.columns.len() > 1)
        .count();
    let single_column = multi == 0 && samples.iter().any(|(d, _)| *d == Delimiter::Comma);
    let (selected, sample) = if multi == 1 {
        let (delimiter, sample) = samples
            .into_iter()
            .find(|(_, sample)| sample.columns.len() > 1)
            .ok_or(ReadError::InvalidCsv)?;
        (Some(delimiter), sample)
    } else {
        let sample = samples
            .into_iter()
            .find(|(delimiter, _)| *delimiter == Delimiter::Comma)
            .map(|(_, sample)| sample);
        (
            None,
            sample.unwrap_or(Sample {
                columns: Vec::new(),
                rows: Vec::new(),
                matched_rows: 0,
            }),
        )
    };
    check()?;
    Ok(CsvPreview {
        encoding,
        encoding_reason,
        delimiter: selected,
        single_column,
        matched_rows: sample.matched_rows,
        column_count: sample.columns.len(),
        columns: sample
            .columns
            .into_iter()
            .take(DISPLAY_COLUMNS)
            .map(display_cell)
            .collect(),
        rows: sample.rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_formats_for_vietnamese_and_decimal_commas_in_48_exports() {
        for (delimiter, encoding) in Delimiter::ALL.into_iter().flat_map(|delimiter| {
            [
                FileEncoding::Utf8,
                FileEncoding::Utf16,
                FileEncoding::Windows1258,
            ]
            .map(|encoding| (delimiter, encoding))
        }) {
            for seed in 0..4 {
                let sep = delimiter.id();
                let text =
                    format!("Name{sep}Amount\r\nĐô\u{0323}ng{sep}\"{seed},25\"\r\nAn{sep}100");
                let bytes = super::super::tests::encode_fixture(&text, encoding, seed % 2 == 0);
                let sample = propose(&bytes, true, &|| Ok(())).unwrap();
                assert_eq!(
                    (sample.delimiter, sample.encoding),
                    (Some(delimiter), encoding)
                );
                assert_eq!(sample.columns, ["Name", "Amount"]);
                assert_eq!(sample.rows[0], ["Đô\u{0323}ng", &format!("{seed},25")]);
            }
        }
    }

    #[test]
    fn proposal_respects_prefix_clipping_and_does_not_guess_between_two_splits() {
        let sample = propose(b"left|right\n1|2\n\"incomplete\nquoted", false, &|| Ok(())).unwrap();
        assert_eq!(sample.delimiter, Some(Delimiter::Pipe));
        assert_eq!(sample.rows, [vec!["1", "2"]]);
        let sample = propose(b"a;b|c\n1;2|3", true, &|| Ok(())).unwrap();
        assert_eq!(sample.delimiter, None);
        let sample = propose(&vec![b'x'; SAMPLE_BYTES], false, &|| Ok(())).unwrap();
        assert!(sample.columns.is_empty());
    }

    #[test]
    fn western_letters_are_not_taken_for_vietnamese_marks() {
        for (word, bytes) in [
            ("però", &b"nome,nota\nA,per\xf2\n"[..]),
            ("così", b"nome,nota\nA,cos\xec\n"),
            ("può", b"nome,nota\nA,pu\xf2\n"),
            ("CIÒ", b"nome,nota\nA,CI\xd2\n"),
        ] {
            let sample = propose(bytes, true, &|| Ok(())).unwrap();
            assert_eq!(sample.encoding, FileEncoding::Windows1252);
            assert_eq!(sample.rows, [["A", word]]);
        }
    }

    fn long_file() -> (tempfile::TempDir, String) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("long.csv");
        std::fs::write(
            &path,
            "name;amount\n".to_owned() + &"Hue;1,50\n".repeat(9000),
        )
        .unwrap();
        // Windows can name the temporary folder in the short form.
        let path = path.canonicalize().unwrap();
        let path = path.to_str().unwrap();
        let path = path.strip_prefix(r"\\?\").unwrap_or(path).to_owned();
        (folder, path)
    }

    fn hold(path: &str) -> SelectedFile {
        SelectedFile::hold_up_to(
            path.to_owned(),
            MAX_TABLE_FILE_BYTES as u64,
            Arc::new(lensweft_wait::StopSignal::default().control()),
            Deadline::after(std::time::Duration::from_secs(60)).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn a_file_longer_than_the_sample_has_a_proposal() {
        let (_folder, path) = long_file();
        let sample = inspect(hold(&path), &|| Ok(())).unwrap();
        assert_eq!(sample.delimiter, Some(Delimiter::Semicolon));
        assert_eq!(sample.matched_rows, CHECK_ROWS);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_that_grows_during_the_check_gives_no_sample() {
        use std::{cell::Cell, io::Write as _};

        for at in 1.. {
            let (_folder, path) = long_file();
            let held = hold(&path);
            let seen = Cell::new(0);
            let result = inspect(held, &|| {
                seen.set(seen.get() + 1);
                if seen.get() == at {
                    // Past the clock step of the file system.
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    let file = std::fs::File::options().append(true).open(&path);
                    file.unwrap().write_all(b"x;1\n").unwrap();
                }
                Ok(())
            });
            if seen.get() < at {
                assert!(at > 5 && result.is_ok());
                break;
            }
            // Only the last two checks come after the last look at the file:
            // one in `verify` and one at the end of `compare`.
            assert!(
                matches!(result, Err(ReadError::Changed)) || seen.get() - at <= 1,
                "check {at} of {}",
                seen.get()
            );
        }
    }
}
