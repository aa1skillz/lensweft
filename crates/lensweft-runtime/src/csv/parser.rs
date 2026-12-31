//! CSV records in decoded text. No schema or I/O.
//! Stop on a syntax error because subsequent record boundaries are uncertain.

use lensweft_editor::Scalar;
use std::sync::Arc;

#[cfg_attr(test, derive(Debug))]
#[derive(Clone, Eq, PartialEq)]
pub struct Row {
    pub(crate) line: usize,
    /// Shared by every table that a step only passes the row on to.
    pub(crate) cells: Arc<[String]>,
}

#[cfg_attr(test, derive(Debug))]
pub struct DataTable {
    pub(crate) columns: Vec<String>,
    /// One type per column. A cell keeps the text form of its type.
    pub(crate) kinds: Vec<Scalar>,
    pub(crate) rows: Vec<Row>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure<E> {
    Syntax,
    /// This record has more cells than allowed, and how many.
    Wide(usize),
    Check(E),
}

/// Whether the last record can end at the last byte of the supplied text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Extent {
    Whole,
    Prefix,
}

// Strict quoted fields, preserving embedded newlines. Locations use the last
// physical line of each record, including an unfinished record at EOF.
// A record keeps at most `most` cells in memory; a wider one ends the input.
pub(super) fn checked_records<'a, E: 'a>(
    input: &'a str,
    delimiter: char,
    extent: Extent,
    most: usize,
    mut check: impl FnMut() -> Result<(), E> + 'a,
) -> impl Iterator<Item = (usize, Result<Vec<String>, Failure<E>>)> + 'a {
    let mut chars = input.chars().peekable();
    let mut line = 1;
    let mut failed = false;
    // Used for every cell, so that a cell keeps no more memory than its text.
    let mut field = String::new();
    std::iter::from_fn(move || {
        if failed {
            return None;
        }
        chars.peek()?;
        let mut row = Vec::new();
        let mut count = 0;
        let mut until_check = 0;
        field.clear();
        let mut quoted = false;
        let mut closed = false;
        loop {
            let ch = chars.next();
            let crlf = ch == Some('\r') && chars.peek() == Some(&'\n');
            let escaped_quote = quoted && ch == Some('"') && chars.peek() == Some(&'"');
            // Charge source bytes, not decoded characters. Poll before applying
            // a token that would cross the budget, including both bytes of a pair.
            let width = ch.map_or(0, char::len_utf8) + usize::from(crlf || escaped_quote);
            if until_check == 0 || width > until_check {
                if let Err(error) = check() {
                    failed = true;
                    return Some((line, Err(Failure::Check(error))));
                }
                until_check = 256;
            }
            until_check -= width;
            if crlf || escaped_quote {
                chars.next();
            }
            match ch {
                None if extent == Extent::Prefix => return None,
                None if quoted => return Some((line, Err(Failure::Syntax))),
                Some('"') if escaped_quote => field.push('"'),
                Some('"') if quoted => {
                    quoted = false;
                    closed = true;
                }
                Some(c) if quoted => {
                    field.push(c);
                    if crlf {
                        field.push('\n');
                    }
                    if matches!(c, '\r' | '\n') && chars.peek().is_some() {
                        line += 1;
                    }
                }
                Some(c) if c == delimiter => {
                    count += 1;
                    if count <= most {
                        row.push(field.as_str().to_owned());
                    }
                    field.clear();
                    closed = false;
                }
                None | Some('\r' | '\n') => {
                    if count > 0 || !field.is_empty() || closed {
                        count += 1;
                        row.push(field.as_str().to_owned());
                    }
                    line += 1;
                    if count > most {
                        failed = true;
                        return Some((line - 1, Err(Failure::Wide(count))));
                    }
                    return Some((line - 1, Ok(row)));
                }
                _ if closed => {
                    failed = true;
                    return Some((line, Err(Failure::Syntax)));
                }
                Some('"') if field.is_empty() => quoted = true,
                Some(c) => field.push(c),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    fn records(input: &str) -> impl Iterator<Item = (usize, Result<Vec<String>, ()>)> + '_ {
        super::checked_records(
            input.strip_prefix('\u{feff}').unwrap_or(input),
            ',',
            super::Extent::Whole,
            usize::MAX,
            || Ok::<_, ()>(()),
        )
        .map(|(line, record)| (line, record.map_err(|_| ())))
    }

    #[test]
    fn preserves_text_and_distinguishes_blank_records_from_empty_fields() {
        let mut rows = records("\u{feff}0007,\"Đỗ, \"\"A\"\"\",=1+2,\r\n\r\n\"\"\n,");
        assert_eq!(
            rows.next().unwrap().1.unwrap(),
            ["0007", "Đỗ, \"A\"", "=1+2", ""]
        );
        assert_eq!(rows.next(), Some((2, Ok(vec![]))));
        assert_eq!(rows.next().unwrap().1.unwrap(), [""]);
        assert_eq!(rows.next().unwrap().1.unwrap(), ["", ""]);
        assert_eq!(rows.next(), None);
    }

    #[test]
    fn poll_before_a_multibyte_token_crosses_the_input_budget() {
        for (encoded, decoded, count, interrupted_line, end_line) in [
            ("Đ", "Đ", 128, 1, 1),
            ("🧵", "🧵", 64, 1, 1),
            ("\"\"", "\"", 128, 1, 1),
            ("\r\n", "\r\n", 128, 128, 129),
        ] {
            let input = format!("\"{}\"", encoded.repeat(count));
            assert_eq!(input.len(), 258);
            let mut polls = 0;
            let mut rows =
                super::checked_records(&input, ',', super::Extent::Whole, usize::MAX, || {
                    polls += 1;
                    if polls == 2 {
                        return Err("cancelled");
                    }
                    Ok(())
                });
            assert_eq!(
                rows.next(),
                Some((interrupted_line, Err(super::Failure::Check("cancelled"))))
            );
            assert_eq!(rows.next(), None);
            assert_eq!(
                records(&input).next(),
                Some((end_line, Ok(vec![decoded.repeat(count)])))
            );
        }
    }

    #[test]
    fn a_wide_record_is_counted_whole_but_not_kept() {
        for (input, expected) in [
            ("a,b,c", Ok(vec!["a".to_owned(), "b".into(), "c".into()])),
            ("a,b,c,", Err(super::Failure::Wide(4))),
            ("a,\"b,b\",c,d,e\nf", Err(super::Failure::Wide(5))),
        ] {
            let mut rows =
                super::checked_records(input, ',', super::Extent::Whole, 3, || Ok::<_, ()>(()));
            let wide = expected.is_err();
            assert_eq!(rows.next(), Some((1, expected)));
            assert_eq!(rows.next().is_none(), wide || input.len() == 5);
        }
    }

    #[test]
    fn malformed_record_ends_iteration_at_its_last_physical_line() {
        for input in ["\"a\r\nb\"x,c\r\nd,e", "\"a\nb\n"] {
            let mut rows = records(input);
            assert_eq!(rows.next(), Some((2, Err(()))));
            assert_eq!(rows.next(), None);
        }
    }
}
