use super::*;
use lensweft_wait::{StopSignal, WaitError};
use std::cell::Cell;

#[test]
fn text_columns_preserve_snapshot_order_and_duplicate_rows() {
    let input = "\u{feff}z,id,note,amount\r\n1,007,\"Đỗ, \"\"A\"\"\r\nB\",0.10\r\n2,007,=1+2,\r\n2,007,=1+2,";
    let table = parse(input.as_bytes(), &|| Ok(())).unwrap();
    let columns = table
        .columns()
        .map(|column| {
            assert_eq!(column.ty, Scalar::Text);
            assert!(!column.nullable);
            (column.index, column.name)
        })
        .collect::<Vec<_>>();
    assert_eq!(columns, [(0, "z"), (1, "id"), (2, "note"), (3, "amount")]);
    let rows = table.rows();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].cells(), ["1", "007", "Đỗ, \"A\"\r\nB", "0.10"]);
    assert_eq!(rows[1].cells(), ["2", "007", "=1+2", ""]);
    assert_eq!(rows[1].cells(), rows[2].cells());
    assert_eq!(
        rows.iter().map(Row::end_line).collect::<Vec<_>>(),
        [3, 4, 5]
    );
    let header = parse(b"id,note\n", &|| Ok(())).unwrap();
    assert_eq!(header.columns().len(), 2);
    assert!(header.rows().is_empty());
}

#[test]
fn bad_header_width_utf8_or_quotes_never_return_a_prefix() {
    let row = |line, cells, expected| ReadError::CsvRow {
        line,
        cells,
        expected,
    };
    for (bytes, error) in [
        ("\nid,name\n1,a", ReadError::CsvColumnName { column: 1 }),
        ("", ReadError::InvalidCsv),
        ("\u{feff}", ReadError::InvalidCsv),
        ("id,id\n1,2", ReadError::CsvColumnName { column: 2 }),
        ("id,\"\"\n1,2", ReadError::CsvColumnName { column: 2 }),
        (" ,id", ReadError::CsvColumnName { column: 1 }),
        ("\"id", ReadError::InvalidCsv),
        ("id\n1\n\n", row(3, 0, 1)),
        ("id\n1\n2,3", row(3, 2, 1)),
        ("a,b\n1,2\n3", row(3, 1, 2)),
        // A row is named by the line where it begins.
        ("a,\"b\nc\"\n\"1\n2\",3\n\"4\n5\"\n6,7", row(5, 1, 2)),
        ("id\n1\n\"open", ReadError::InvalidCsv),
        ("id\n1\n\"bad\"x", ReadError::InvalidCsv),
    ] {
        assert_eq!(parse(bytes.as_bytes(), &|| Ok(())).unwrap_err(), error);
    }
    let wide = format!("a,b\n1,2\n{}", ",".repeat(MAX_TABLE_COLUMNS));
    assert_eq!(
        table(&wide, Delimiter::Comma, false, &|| Ok(())).unwrap_err(),
        row(3, MAX_TABLE_COLUMNS + 1, 2)
    );
    assert_eq!(
        parse(b"id\n1\n\xff", &|| Ok(())).unwrap_err(),
        ReadError::InvalidUtf8
    );
}

#[test]
fn the_host_byte_budget_includes_bom_and_utf8() {
    let mut bytes = "\u{feff}id\nĐ".as_bytes().to_vec();
    bytes.resize(MAX_BYTES, b'x');
    assert!(parse(&bytes, &|| Ok(())).is_ok());
    bytes.push(b'x');
    assert_eq!(parse(&bytes, &|| Ok(())).unwrap_err(), ReadError::TooLarge);
}

#[test]
fn interruption_inside_one_quoted_field_propagates_the_host_reason() {
    // Without an intra-field poll this would instead return InvalidCsv at EOF.
    let input = format!("id\n\"{}", "x".repeat(1024));
    for reason in [
        WaitError::Stopped,
        WaitError::Cancelled,
        WaitError::TimedOut,
    ] {
        let stop = StopSignal::default();
        let control = stop.control();
        let calls = Cell::new(0);
        let result = parse(input.as_bytes(), &|| {
            calls.set(calls.get() + 1);
            if calls.get() == 5 {
                match reason {
                    WaitError::Stopped => stop.stop(),
                    WaitError::Cancelled => control.cancel(),
                    _ => return Err(ReadError::Wait(reason)),
                }
            }
            control.check().map_err(ReadError::Wait)
        });
        assert_eq!(result.unwrap_err(), ReadError::Wait(reason));
    }
}

#[test]
fn interrupted_wide_record_discards_prior_rows_before_a_late_syntax_error() {
    let input = format!("id\nprior\n\"{}", "Đ".repeat(128));
    let polls = Cell::new(0);
    let control = StopSignal::default().control();
    let result = parse(input.as_bytes(), &|| {
        polls.set(polls.get() + 1);
        // Initial check, header, column name, prior row and quoted row start
        // precede this intra-record poll. No completed prefix may escape.
        if polls.get() == 6 {
            control.cancel();
        }
        control.check().map_err(ReadError::Wait)
    });
    assert_eq!(result.unwrap_err(), ReadError::Wait(WaitError::Cancelled));
    assert_eq!(
        parse(input.as_bytes(), &|| Ok(())).unwrap_err(),
        ReadError::InvalidCsv
    );
}

#[test]
fn final_check_can_veto_a_complete_result() {
    let calls = Cell::new(0);
    let check = || {
        calls.set(calls.get() + 1);
        Ok(())
    };
    let input = b"id\n007";
    parse(input, &check).unwrap();
    let remaining = Cell::new(calls.get());
    let result = parse(input, &|| {
        remaining.set(remaining.get() - 1);
        if remaining.get() == 0 {
            Err(ReadError::Denied)
        } else {
            Ok(())
        }
    });
    assert_eq!(result.unwrap_err(), ReadError::Denied);
}

pub(super) fn encode_fixture(text: &str, encoding: FileEncoding, reverse: bool) -> Vec<u8> {
    match encoding {
        FileEncoding::Utf8 if reverse => [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat(),
        FileEncoding::Utf8 => text.as_bytes().to_vec(),
        FileEncoding::Utf16 => {
            let mut result = if reverse {
                vec![0xfe, 0xff]
            } else {
                vec![0xff, 0xfe]
            };
            for unit in text.encode_utf16() {
                result.extend(if reverse {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                });
            }
            result
        }
        FileEncoding::Windows1252 | FileEncoding::Windows1258 => {
            let writer = if encoding == FileEncoding::Windows1252 {
                encoding_rs::WINDOWS_1252
            } else {
                encoding_rs::WINDOWS_1258
            };
            let (bytes, _, errors) = writer.encode(text);
            assert!(!errors, "{encoding:?}: {text}");
            bytes.into_owned()
        }
    }
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

#[test]
fn round_trip_delimiters_encodings_quotes_and_line_endings() {
    for delimiter in Delimiter::ALL {
        for encoding in FileEncoding::ALL {
            let name = match encoding {
                FileEncoding::Windows1252 => "Café €",
                FileEncoding::Windows1258 => "Đô\u{0323}ng",
                _ => "Động 🧵",
            };
            for (variant, ending) in ["\r\n", "\n", "\r"].into_iter().enumerate() {
                for seed in 0..12 {
                    let literal = format!("{seed} {} \"quoted\"{ending}second", delimiter.id());
                    let input = [
                        format!("Name{}Value", delimiter.id()),
                        format!("{}{}{}", quote(name), delimiter.id(), quote(&literal)),
                        format!("0{}{}", delimiter.id(), quote("")),
                    ]
                    .join(ending);
                    let bytes = encode_fixture(&input, encoding, seed % 2 == 1);
                    let table = parse_file(&bytes, Some(delimiter), encoding, &|| Ok(()))
                        .unwrap_or_else(|error| {
                            panic!("{delimiter:?}/{encoding:?}/{variant}/{seed}: {error:?}")
                        });
                    assert_eq!(table.columns, ["Name", "Value"]);
                    assert_eq!(table.rows[0].cells(), [name, &literal]);
                    assert_eq!(table.rows[1].cells(), ["0", ""]);
                    assert_eq!(table.rows[0].end_line(), 3);
                }
            }
        }
    }
}

#[test]
fn rejects_invalid_bytes_and_expansion_without_a_table() {
    for (bytes, encoding, error) in [
        (
            &b"\xff\xfe\x41\x00\x00\xd8"[..],
            FileEncoding::Utf16,
            ReadError::InvalidEncoding { byte: 4 },
        ),
        (
            b"\xfe\xff\x00",
            FileEncoding::Utf16,
            ReadError::InvalidEncoding { byte: 2 },
        ),
        (
            b"\xef\xbb\xbfA",
            FileEncoding::Windows1252,
            ReadError::EncodingMark,
        ),
        (
            b"\xff\xfeA\x00",
            FileEncoding::Utf8,
            ReadError::EncodingMark,
        ),
        (b"plain", FileEncoding::Utf16, ReadError::EncodingMark),
        (
            b"a\n\0",
            FileEncoding::Windows1252,
            ReadError::InvalidEncoding { byte: 2 },
        ),
        (
            b"\xef\xbb\xbfa\n\xff",
            FileEncoding::Utf8,
            ReadError::InvalidEncoding { byte: 5 },
        ),
    ] {
        assert_eq!(
            parse_file(bytes, None, encoding, &|| Ok(())).unwrap_err(),
            error
        );
    }

    let table = parse_file(b"a\n\0", None, FileEncoding::Utf8, &|| Ok(())).unwrap();
    assert_eq!(*table.rows[0].cells, ["\0"]);
    let mixed = parse_file(
        b"a;b\r\n1;2\r3;4\n5;6",
        Some(Delimiter::Semicolon),
        FileEncoding::Utf8,
        &|| Ok(()),
    )
    .unwrap();
    assert_eq!(
        mixed.rows().iter().map(Row::end_line).collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert!(matches!(
        FileEncoding::Windows1252.decode(&[0x80; 64], 64, DecodeInput::Csv, &|| Ok(())),
        Err(ReadError::OverLimit(excess)) if excess.what == Quantity::DecodedBytes && excess.found == 192
    ));
    let endless = vec![b'a'; 1024 * 1024];
    let checks = std::cell::Cell::new(0);
    assert_eq!(
        parse_file(&endless, None, FileEncoding::Utf8, &|| {
            checks.set(checks.get() + 1);
            if checks.get() == 200 {
                Err(ReadError::Denied)
            } else {
                Ok(())
            }
        })
        .unwrap_err(),
        ReadError::Denied
    );
}

#[test]
fn a_wrong_separator_has_a_fix_and_a_quoted_single_column_still_reads() {
    for delimiter in [Delimiter::Semicolon, Delimiter::Tab, Delimiter::Pipe] {
        let sep = delimiter.id();
        let text = format!("Name{sep}Value\nHue{sep}7\n");
        assert_eq!(
            parse_file(text.as_bytes(), None, FileEncoding::Utf8, &|| Ok(())).unwrap_err(),
            ReadError::CsvDelimiter(delimiter)
        );
        let single = format!("\"Name{sep}Value\"\n\"Hue{sep}7\"\n");
        let table = parse_file(single.as_bytes(), None, FileEncoding::Utf8, &|| Ok(())).unwrap();
        assert_eq!(table.columns, [format!("Name{sep}Value")]);
        // A delimiter that the step names is used as it is.
        let comma = Some(Delimiter::Comma);
        let table = parse_file(text.as_bytes(), comma, FileEncoding::Utf8, &|| Ok(())).unwrap();
        assert_eq!(table.columns, [format!("Name{sep}Value")]);
        assert_eq!(*table.rows[0].cells, [format!("Hue{sep}7")]);
    }
}
