//! UTF-8 CSV with optional leading BOM and comma separators. No schema or I/O.
//! Stop on a syntax error because subsequent record boundaries are uncertain.

use lensweft_editor::Scalar;

#[cfg_attr(test, derive(Debug))]
#[derive(Clone)]
pub struct Row {
    pub(crate) line: usize,
    pub(crate) cells: Vec<String>,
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
    Check(E),
}

// Strict quoted fields, preserving embedded newlines. Locations use the last
// physical line of each record, including an unfinished record at EOF.
pub(crate) fn checked_records<'a, E: 'a>(
    input: &'a str,
    mut check: impl FnMut() -> Result<(), E> + 'a,
) -> impl Iterator<Item = (usize, Result<Vec<String>, Failure<E>>)> + 'a {
    let mut chars = input
        .strip_prefix('\u{feff}')
        .unwrap_or(input)
        .chars()
        .peekable();
    let mut line = 1;
    let mut failed = false;
    std::iter::from_fn(move || {
        if failed {
            return None;
        }
        chars.peek()?;
        let mut row = Vec::new();
        let mut until_check = 0;
        let mut field = String::new();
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
                Some(',') => {
                    row.push(std::mem::take(&mut field));
                    closed = false;
                }
                None | Some('\r' | '\n') => {
                    if !row.is_empty() || !field.is_empty() || closed {
                        row.push(field);
                    }
                    line += 1;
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
        super::checked_records(input, || Ok::<_, ()>(()))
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
            let mut rows = super::checked_records(&input, || {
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
    fn malformed_record_ends_iteration_at_its_last_physical_line() {
        for input in ["\"a\r\nb\"x,c\r\nd,e", "\"a\nb\n"] {
            let mut rows = records(input);
            assert_eq!(rows.next(), Some((2, Err(()))));
            assert_eq!(rows.next(), None);
        }
    }
}
