//! UTF-8 CSV with optional leading BOM and comma separators. No schema or I/O.
//! Stop on a syntax error because subsequent record boundaries are uncertain.

// Strict quoted fields, preserving embedded newlines. Locations use the last
// physical line of each record, including an unfinished record at EOF.
pub(crate) fn records(input: &str) -> impl Iterator<Item = (usize, Result<Vec<String>, ()>)> + '_ {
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
        let mut field = String::new();
        let mut quoted = false;
        let mut closed = false;
        loop {
            let ch = chars.next();
            let crlf = ch == Some('\r') && chars.peek() == Some(&'\n');
            if crlf {
                chars.next();
            }
            match ch {
                None if quoted => return Some((line, Err(()))),
                Some('"') if quoted && chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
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
                    return Some((line, Err(())));
                }
                Some('"') if field.is_empty() => quoted = true,
                Some(c) => field.push(c),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::records;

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
    fn malformed_record_ends_iteration_at_its_last_physical_line() {
        for input in ["\"a\r\nb\"x,c\r\nd,e", "\"a\nb\n"] {
            let mut rows = records(input);
            assert_eq!(rows.next(), Some((2, Err(()))));
            assert_eq!(rows.next(), None);
        }
    }
}
