use super::{
    ordered_rows, ordered_window, Direction, Error, Key, MAX_BYTES, MAX_KEYS, MAX_WINDOW_ROWS,
};
use crate::csv::{
    parse,
    transform::{select, Filter, Mapping, Test},
};
use crate::ReadError;
use lensweft_wait::{StopSignal, WaitError};

fn asc(alias: &str) -> Key<'_> {
    Key {
        alias,
        direction: Direction::Ascending,
    }
}

fn desc(alias: &str) -> Key<'_> {
    Key {
        alias,
        direction: Direction::Descending,
    }
}

fn map<'a>(source: &'a str, target: &'a str) -> Mapping<'a> {
    Mapping { source, target }
}

#[test]
fn filtered_ledger_uses_aliases_with_mixed_directions_and_stable_physical_positions() {
    let data = concat!(
        "id,amount,note,region\r\n",
        "02,2,first,VN\r\n",
        "01,10,intermediate,VN\r\n",
        "01,2,\"two\r\nlines\",VN\r\n",
        "00,3,excluded,US\r\n",
        "01,2,second,VN\r\n",
        "01,,missing,VN"
    );
    let table = parse(data.as_bytes(), &|| Ok(())).unwrap();
    let view = select(
        &table,
        &[
            map("amount", "Value"),
            map("id", "Invoice"),
            map("note", "Note"),
        ],
        &[Filter {
            source: "region",
            test: Test::Equal("VN"),
        }],
        || Ok(()),
    )
    .unwrap();
    let sorted = ordered_rows(&view, &[asc("Invoice"), desc("Value")], || Ok(())).unwrap();
    let actual: Vec<_> = sorted
        .iter()
        .map(|r| (r.source_index, r.end_line, r.cells()))
        .collect();
    assert_eq!(
        actual,
        [
            (2, 5, &["2", "01", "two\r\nlines"][..]),
            (4, 7, &["2", "01", "second"][..]),
            (1, 3, &["10", "01", "intermediate"][..]),
            (5, 8, &["", "01", "missing"][..]),
            (0, 2, &["2", "02", "first"][..]),
        ]
    );
    assert!(std::ptr::eq(sorted[0], &view.rows()[2]));
    assert_eq!(view.rows()[0].source_index, 0);
    assert_eq!(view.columns()[0].source_index, 1);
    assert_eq!(table.rows().len(), 6);
}

#[test]
fn exact_text_keys_keep_unicode_forms_whitespace_and_case_distinct() {
    let table = parse("key\né\ne\u{301}\nÉ\n é\nE\ne".as_bytes(), &|| Ok(())).unwrap();
    let view = select(&table, &[map("key", "Mã")], &[], || Ok(())).unwrap();
    let rows = ordered_rows(&view, &[asc("Mã")], || Ok(())).unwrap();
    let values: Vec<_> = rows.iter().map(|row| row.cells()[0]).collect();
    assert_eq!(values, [" é", "E", "e", "e\u{301}", "É", "é"]);
}

#[test]
fn empty_selection_refuses_hidden_source_unknown_duplicate_and_oversize_keys() {
    let table = parse(b"raw,private\none,hidden", &|| Ok(())).unwrap();
    let view = select(
        &table,
        &[map("raw", "Visible")],
        &[Filter {
            source: "private",
            test: Test::Equal("absent"),
        }],
        || Ok(()),
    )
    .unwrap();
    let invalid = |keys: &[Key<'_>]| ordered_rows(&view, keys, || Ok(())).err().unwrap();
    assert!(ordered_rows(&view, &[asc("Visible")], || Ok(()))
        .unwrap()
        .is_empty());
    assert_eq!(invalid(&[]), Error::NoKeys);
    for wrong in ["private", "raw", "visible", ""] {
        assert_eq!(
            invalid(&[asc("Visible"), asc(wrong)]),
            Error::UnknownAlias(1)
        );
    }
    assert_eq!(
        invalid(&[asc("Visible"), desc("Visible")]),
        Error::DuplicateAlias(1)
    );
    assert_eq!(invalid(&[asc("Visible"); MAX_KEYS + 1]), Error::TooLarge);
    assert_eq!(
        invalid(&[asc("Visible"), asc(&"é".repeat(MAX_BYTES / 2))]),
        Error::TooLarge
    );
}

#[test]
fn key_limit_and_full_byte_budget_keep_every_tie_in_input_order() {
    let names: Vec<_> = (0..MAX_KEYS).map(|i| format!("k{i}")).collect();
    let record = vec!["x"; MAX_KEYS].join(",");
    let input = format!("{}\n{record}\n{record}", names.join(","));
    let table = parse(input.as_bytes(), &|| Ok(())).unwrap();
    let mappings: Vec<_> = names.iter().map(|n| map(n, n)).collect();
    let keys: Vec<_> = names.iter().map(|n| desc(n)).collect();
    let view = select(&table, &mappings, &[], || Ok(())).unwrap();
    assert_eq!(
        ordered_rows(&view, &keys, || Ok(())).unwrap()[1].source_index,
        1
    );

    let input = format!("k\n{}", "v\n".repeat(MAX_BYTES / 2 - 1));
    assert_eq!(input.len(), MAX_BYTES);
    let table = parse(input.as_bytes(), &|| Ok(())).unwrap();
    let view = select(&table, &[map("k", "k")], &[], || Ok(())).unwrap();
    let ties = ordered_rows(&view, &[desc("k")], || Ok(())).unwrap();
    assert_eq!(ties.len(), MAX_BYTES / 2 - 1);
    assert!(ties
        .iter()
        .enumerate()
        .all(|(i, row)| row.source_index == i));
}

#[test]
fn caller_veto_cannot_release_rows_even_at_delivery_or_with_an_empty_view() {
    for input in ["key", "key\nZ\nA\nA"] {
        let table = parse(input.as_bytes(), &|| Ok(())).unwrap();
        let view = select(&table, &[map("key", "Key")], &[], || Ok(())).unwrap();
        let keys = [desc("Key")];
        let mut polls = 0;
        ordered_rows(&view, &keys, || {
            polls += 1;
            Ok(())
        })
        .unwrap();
        // Entry, at least one check per input and returned row, final delivery.
        assert!(polls >= view.rows().len() * 2 + 2);
        for veto in 1..=polls {
            let mut called = 0;
            let result = ordered_rows(&view, &keys, || {
                called += 1;
                if called == veto {
                    Err(ReadError::Denied)
                } else {
                    Ok(())
                }
            });
            assert_eq!(result.err(), Some(Error::Interrupted(ReadError::Denied)));
            assert_eq!(called, veto);
        }
        for expected in [
            WaitError::Cancelled,
            WaitError::Stopped,
            WaitError::TimedOut,
        ] {
            let stop = StopSignal::default();
            let control = stop.control();
            let mut called = 0;
            let result = ordered_rows(&view, &keys, || {
                called += 1;
                if called == polls {
                    if expected == WaitError::TimedOut {
                        return Err(ReadError::Wait(WaitError::TimedOut));
                    }
                    control.cancel();
                    if expected == WaitError::Stopped {
                        stop.stop();
                    }
                }
                control.check().map_err(ReadError::Wait)
            });
            assert_eq!(
                result.err(),
                Some(Error::Interrupted(ReadError::Wait(expected)))
            );
        }
    }
}

#[test]
fn ordered_window_can_page_contains_matches_without_changing_ties_or_source_identity() {
    let source = concat!(
        "invoice,amount,note\r\n",
        "X05,2,lower\r\n",
        "X05,8,\"first\r\nsource\"\r\n",
        "X09,9,filtered out\r\n",
        "X05,8,second\r\n",
        "X05,1,lowest"
    );
    let table = parse(source.as_bytes(), &|| Ok(())).unwrap();
    let view = select(
        &table,
        &[map("invoice", "Invoice"), map("amount", "Value")],
        &[Filter {
            source: "invoice",
            test: Test::Contains("05"),
        }],
        || Ok(()),
    )
    .unwrap();
    let keys = [asc("Invoice"), desc("Value")];
    let first = ordered_window(&view, &keys, 0, 1, || Ok(())).unwrap();
    let next = ordered_window(&view, &keys, 1, 2, || Ok(())).unwrap();
    let last = ordered_window(&view, &keys, 3, 2, || Ok(())).unwrap();
    assert_eq!((first[0].source_index, first[0].end_line), (1, 4));
    assert_eq!((next[0].source_index, next[0].end_line), (3, 6));
    assert_eq!(first[0].cells(), ["X05", "8"]);
    assert_eq!(next[0].cells(), ["X05", "8"]);
    assert_eq!(next[1].source_index, 0);
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].source_index, 4);
    assert!(std::ptr::eq(next[0], &view.rows()[2]));
    assert!(ordered_window(&view, &keys, 4, 2, || Ok(()))
        .unwrap()
        .is_empty());
}

#[test]
fn ordered_window_caps_materialized_output_without_revealing_hidden_keys() {
    let input = format!("key,hidden\n{}", "A,sample\n".repeat(MAX_WINDOW_ROWS + 4));
    let table = parse(input.as_bytes(), &|| Ok(())).unwrap();
    let view = select(&table, &[map("key", "Visible")], &[], || Ok(())).unwrap();
    let keys = [desc("Visible")];
    let rows = ordered_window(&view, &keys, 2, MAX_WINDOW_ROWS, || Ok(())).unwrap();
    assert_eq!(rows.len(), MAX_WINDOW_ROWS);
    assert!(rows
        .iter()
        .enumerate()
        .all(|(i, row)| row.source_index == i + 2));
    for (offset, limit) in [(0, 0), (0, MAX_WINDOW_ROWS + 1), (usize::MAX, 1)] {
        assert_eq!(
            ordered_window(&view, &keys, offset, limit, || Ok(())).err(),
            Some(Error::InvalidWindow)
        );
    }
    assert_eq!(
        ordered_window(&view, &[asc("hidden")], MAX_BYTES, 1, || Ok(())).err(),
        Some(Error::UnknownAlias(0))
    );
    assert!(ordered_window(&view, &keys, MAX_BYTES, 1, || Ok(()))
        .unwrap()
        .is_empty());
}

#[test]
fn ordered_window_preserves_every_poll_and_final_veto_even_when_empty() {
    let table = parse(b"key\nZ\nA\nA", &|| Ok(())).unwrap();
    let view = select(&table, &[map("key", "Key")], &[], || Ok(())).unwrap();
    let keys = [desc("Key")];
    let mut baseline_polls = 0;
    ordered_rows(&view, &keys, || {
        baseline_polls += 1;
        Ok(())
    })
    .unwrap();
    for (offset, expected_rows) in [(1, 1), (3, 0)] {
        let mut calls = 0;
        let result = ordered_window(&view, &keys, offset, 1, || {
            calls += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!((calls, result.len()), (baseline_polls, expected_rows));

        let stop = StopSignal::default();
        let control = stop.control();
        let mut calls = 0;
        let vetoed = ordered_window(&view, &keys, offset, 1, || {
            calls += 1;
            if calls == baseline_polls {
                stop.stop();
            }
            control.check().map_err(ReadError::Wait)
        });
        assert_eq!(calls, baseline_polls);
        assert_eq!(
            vetoed.err(),
            Some(Error::Interrupted(ReadError::Wait(WaitError::Stopped)))
        );
    }

    let mut calls = 0;
    let denied = ordered_window(&view, &[asc("hidden")], 0, 1, || {
        calls += 1;
        if calls == 4 {
            Err(ReadError::Denied)
        } else {
            Ok(())
        }
    });
    assert_eq!(denied.err(), Some(Error::Interrupted(ReadError::Denied)));
    assert_eq!(calls, 4);
}
