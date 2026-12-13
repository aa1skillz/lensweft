//! Private csv.read v1 proof for an opened UTF-8, comma-delimited file.
//! No schema supplied: all columns are non-null Text, including empty strings.
use crate::csv;
use std::collections::HashSet;
use std::io::{self, Read};

#[derive(Debug)]
pub(crate) struct Row {
    pub line: usize,
    pub cells: Vec<String>,
}

// Positions in these ordered vectors identify columns and rows in this snapshot.
#[derive(Debug)]
pub(crate) struct DataTable {
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
}

#[derive(Debug)]
pub(crate) enum Issue {
    Header,
    Width(usize),
    Syntax(usize),
}

impl Issue {
    pub fn location(&self) -> (usize, &'static str) {
        match self {
            Self::Header => (1, "schema"),
            Self::Width(line) => (*line, "missing or extra field"),
            Self::Syntax(line) => (*line, "malformed CSV"),
        }
    }
}

// Keep source order for the local B03 diagnostic pass. Never bind rejected
// records as a successful table or serialize their contents as diagnostics.
#[derive(Debug)]
pub(crate) enum Rejected {
    Header(Issue),
    Records {
        columns: Vec<String>,
        records: Vec<Result<Row, Issue>>,
    },
}

pub(crate) fn execute_v1(
    mut source: impl Read,
    mut check: impl FnMut() -> io::Result<()>,
) -> io::Result<Result<DataTable, Rejected>> {
    check()?;
    let mut text = String::new();
    source.read_to_string(&mut text)?;
    check()?;
    let mut input = csv::records(&text);
    let columns = match input.next() {
        Some((_, Ok(names)))
            if !names.is_empty() && names.iter().collect::<HashSet<_>>().len() == names.len() =>
        {
            names
        }
        Some((line, Err(()))) => return Ok(Err(Rejected::Header(Issue::Syntax(line)))),
        _ => return Ok(Err(Rejected::Header(Issue::Header))),
    };
    let mut records = Vec::new();
    for (line, record) in input {
        check()?;
        records.push(match record {
            Err(()) => Err(Issue::Syntax(line)),
            Ok(cells) if cells.len() != columns.len() => Err(Issue::Width(line)),
            Ok(cells) => Ok(Row { line, cells }),
        });
    }
    check()?;
    if records.iter().any(Result::is_err) {
        return Ok(Err(Rejected::Records { columns, records }));
    }
    let rows = records.into_iter().flatten().collect();
    Ok(Ok(DataTable { columns, rows }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_only_keeps_columns_but_missing_or_malformed_headers_fail() {
        let table = execute_v1(&b"z,a\r\n"[..], || Ok(())).unwrap().unwrap();
        assert_eq!(table.columns, ["z", "a"]);
        assert!(table.rows.is_empty());

        for (input, expected) in [
            ("", (1, "schema")),
            ("\u{feff}", (1, "schema")),
            ("\r\nid", (1, "schema")),
            ("\"id\r\nopen", (2, "malformed CSV")),
        ] {
            let result = execute_v1(input.as_bytes(), || Ok(())).unwrap();
            let Err(Rejected::Header(issue)) = result else {
                panic!("expected header rejection");
            };
            assert_eq!(issue.location(), expected);
        }
    }

    #[test]
    fn stream_boundaries_preserve_literal_cells_and_physical_lines() {
        let bytes = "\u{feff}id,note\r\n007,\"Đỗ\r\nA\"\r\n007,".as_bytes();
        for split in 0..=bytes.len() {
            let (left, right) = bytes.split_at(split);
            let table = execute_v1(left.chain(right), || Ok(())).unwrap().unwrap();
            assert_eq!(table.columns, ["id", "note"]);
            assert_eq!(table.rows.len(), 2);
            assert_eq!(table.rows[0].line, 3);
            assert_eq!(table.rows[0].cells, ["007", "Đỗ\r\nA"]);
            assert_eq!(table.rows[1].line, 4);
            assert_eq!(table.rows[1].cells, ["007", ""]);
        }
    }

    #[test]
    fn cancellation_before_read_leaves_source_untouched() {
        let bytes = &b"id\n1"[..];
        let mut source = bytes;
        let error = execute_v1(&mut source, || Err(io::ErrorKind::Interrupted.into())).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert_eq!(source, bytes);
    }

    #[test]
    fn final_deadline_check_prevents_returning_either_table_or_diagnostics() {
        for input in ["id\n1\n2", "id\n1\n2,extra"] {
            // Before and after reading, once per record, then before returning.
            let mut checks = 0;
            let error = execute_v1(input.as_bytes(), || {
                checks += 1;
                if checks == 5 {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                Ok(())
            })
            .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        }
    }

    #[test]
    fn cancellation_and_invalid_utf8_cannot_return_a_table() {
        let mut checks = 0;
        let error = execute_v1(&b"id\n1\n2"[..], || {
            checks += 1;
            if checks == 3 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        let error = execute_v1(&b"id\n\xff"[..], || Ok(())).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
