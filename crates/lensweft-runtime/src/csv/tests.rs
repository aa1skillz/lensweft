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
    for bytes in [
        "",
        "\u{feff}",
        "id,id\n1,2",
        "id,\"\"\n1,2",
        " ,id",
        "\"id",
        "id\n1\n\n",
        "id\n1\n2,3",
        "a,b\n1,2\n3",
        "id\n1\n\"open",
        "id\n1\n\"bad\"x",
    ] {
        assert_eq!(
            parse(bytes.as_bytes(), &|| Ok(())).unwrap_err(),
            ReadError::InvalidCsv
        );
    }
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
