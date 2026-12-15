use super::*;
use crate::csv::{invoice_sample, parse};
use lensweft_editor::Scalar;
use lensweft_wait::{StopSignal, WaitError};

fn map<'a>(source: &'a str, target: &'a str) -> Mapping<'a> {
    Mapping { source, target }
}

fn filter<'a>(source: &'a str, test: Test<'a>) -> Filter<'a> {
    Filter { source, test }
}

fn fixture(csv: &str) -> DataTable {
    parse(csv.as_bytes(), &|| Ok(())).unwrap()
}

#[test]
fn ledger_projection_applies_all_filters_and_preserves_source_coordinates() {
    // Expected rows are hand-selected from the literals, not derived from
    // the implementation. None of the filter-only columns should survive.
    let table = fixture(concat!(
        "amount,status,id,region,note\r\n",
        "10000000000000001.09,open,007,VN-1,\"Đỗ, A\r\nB\"\r\n",
        "2.71,closed,008,VN-1,closed\r\n",
        "0.10,open,007,VN-2,=1+2\r\n",
        "0.10,open,007,VN-2,=1+2\r\n",
        "3,open,010,US-1,elsewhere\r\n",
        "4,open,,VN-1,missing-key"
    ));
    let view = select(
        &table,
        &[
            map("id", "Mã"),
            map("note", "Ghi chú"),
            map("amount", "Số tiền"),
        ],
        &[
            filter("status", Test::Equal("open")),
            filter("region", Test::StartsWith("VN-")),
            filter("id", Test::NotEqual("")),
        ],
        || Ok(()),
    )
    .unwrap();
    let columns: Vec<_> = view
        .columns()
        .iter()
        .map(|col| {
            assert_eq!(col.output.ty, Scalar::Text);
            assert!(!col.output.nullable);
            (col.output.index, col.source_index, col.output.name)
        })
        .collect();
    assert_eq!(
        columns,
        [(0, 2, "Mã"), (1, 4, "Ghi chú"), (2, 0, "Số tiền")]
    );
    let rows: Vec<_> = view
        .rows()
        .iter()
        .map(|row| (row.source_index, row.end_line, row.cells()))
        .collect();
    assert_eq!(
        rows,
        [
            (0, 3, &["007", "Đỗ, A\r\nB", "10000000000000001.09"][..]),
            (2, 5, &["007", "=1+2", "0.10"][..]),
            (3, 6, &["007", "=1+2", "0.10"][..]),
        ]
    );
    assert_eq!(table.rows().len(), 6);
    assert_eq!(table.rows()[1].cells()[4], "closed");
}

#[test]
fn exact_text_is_not_normalized_coerced_or_rebound_to_output_names() {
    let input = fixture("key,other\né,A\ne\u{301},B\nÉ,C\n é,D\n,E\n ,F");
    for (literal, expected) in [("é", "A"), ("e\u{301}", "B"), ("", "E"), (" ", "F")] {
        let view = select(
            &input,
            &[map("other", "key")],
            &[filter("key", Test::Equal(literal))],
            || Ok(()),
        )
        .unwrap();
        assert_eq!(view.rows().len(), 1);
        assert_eq!(view.rows()[0].cells(), [expected]);
    }
}

#[test]
fn header_only_and_empty_results_retain_mapped_schema() {
    for input in [fixture("id,value"), fixture("id,value\nA,123")] {
        let view = select(
            &input,
            &[map("value", "amount")],
            &[filter("id", Test::Equal("B"))],
            || Ok(()),
        )
        .unwrap();
        assert!(view.rows().is_empty());
        assert_eq!(view.columns()[0].output.name, "amount");
    }
}

#[test]
fn all_names_are_validated_even_for_no_rows_and_dead_filters() {
    let input = fixture("id,value");
    let invalid = |maps: &[Mapping<'_>], filters: &[Filter<'_>]| {
        select(&input, maps, filters, || Ok(())).err().unwrap()
    };
    let id = map("id", "key");
    assert_eq!(invalid(&[], &[]), Error::NoColumns);
    assert_eq!(
        invalid(&[id, map("ID", "id")], &[]),
        Error::UnknownMappingSource(1)
    );
    assert_eq!(
        invalid(&[id, map("id", "other")], &[]),
        Error::DuplicateMappingSource(1)
    );
    assert_eq!(
        invalid(&[id, map("value", "key")], &[]),
        Error::DuplicateTarget(1)
    );
    assert_eq!(invalid(&[map("id", " \t")], &[]), Error::BlankTarget(0));
    assert_eq!(
        invalid(
            &[id],
            &[
                filter("id", Test::Equal("x")),
                filter("key", Test::Equal("y"))
            ]
        ),
        Error::UnknownFilterSource(1)
    );
    let mut masked = fixture("id,value,hidden");
    masked.columns[1] = "[redacted]".into();
    masked.columns[2] = "[redacted]".into();
    assert_eq!(
        select(&masked, &[id], &[], || Ok(())).err(),
        Some(Error::AmbiguousSchema(2))
    );
}

#[test]
fn aggregate_utf8_and_filter_budgets_are_exact() {
    let table = fixture("a\nx");
    let mapping = map("a", "b");
    let text = "á".repeat((MAX_BYTES - 4) / 2);
    let exact = format!("{text}x");
    let over = format!("{text}xx");
    let query = |literal| {
        select(
            &table,
            &[mapping],
            &[filter("a", Test::Equal(literal))],
            || Ok(()),
        )
        .err()
    };
    assert_eq!(query(&exact), None);
    assert_eq!(query(&over), Some(Error::TooLarge));
    let predicates = [filter("a", Test::NotEqual("")); MAX_FILTERS + 1];
    assert_eq!(
        select(&table, &[mapping], &predicates, || Ok(())).err(),
        Some(Error::TooLarge)
    );
    let full = select(&table, &[mapping], &predicates[..MAX_FILTERS], || Ok(())).unwrap();
    assert_eq!(full.rows().len(), 1);
}

#[test]
fn host_can_interrupt_mid_scan_or_veto_complete_output() {
    let (input, _) = invoice_sample().unwrap();
    let mappings = [map("invoice_id", "id"), map("amount", "value")];
    let mut count = 0;
    let all = select(&input, &mappings, &[], || {
        count += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(all.rows().len(), 8);
    let assert_veto = |mut left: usize, reason: fn() -> ReadError| {
        let result = select(&input, &mappings, &[], || {
            left -= 1;
            if left == 0 {
                Err(reason())
            } else {
                Ok(())
            }
        });
        assert_eq!(result.err(), Some(Error::Interrupted(reason())));
        assert_eq!(left, 0);
    };
    assert_veto(1, || ReadError::Wait(WaitError::Stopped));
    assert_veto(count - 3, || ReadError::Wait(WaitError::Cancelled));
    assert_veto(count - 1, || ReadError::Wait(WaitError::TimedOut));
    assert_veto(count, || ReadError::Denied);
}

fn wide_table() -> DataTable {
    let fields = (0..129)
        .map(|i| format!("c{i}"))
        .collect::<Vec<_>>()
        .join(",");
    fixture(&format!(
        "pick,{fields}\nkeep,{fields}\nskip,{fields}\nkeep,{fields}"
    ))
}

#[test]
fn wide_rows_recheck_per_additional_batch_without_changing_cell_order() {
    let table = wide_table();
    let mut mappings: Vec<_> = table
        .columns()
        .skip(1)
        .map(|c| map(c.name, c.name))
        .collect();
    mappings.reverse();
    for (width, extra) in [(64, 0), (65, 1), (128, 1), (129, 2)] {
        let project = |literal| {
            let mut checks = 0;
            let view = select(
                &table,
                &mappings[..width],
                &[filter("pick", Test::Equal(literal))],
                || {
                    checks += 1;
                    Ok(())
                },
            )
            .unwrap();
            (view, checks)
        };
        let (empty, skipped) = project("none");
        assert!(empty.rows().is_empty());
        assert_eq!(empty.columns().len(), width);
        let (view, checked) = project("keep");
        assert_eq!(checked, skipped + 2 * extra);
        assert_eq!(view.rows().len(), 2);
        for (row, source) in view.rows().iter().zip([0, 2]) {
            assert_eq!((row.source_index, row.end_line), (source, source + 2));
            let original = table.rows()[source].cells();
            assert!(row.cells().iter().copied().eq(original
                .iter()
                .rev()
                .take(width)
                .map(String::as_str)));
        }
    }
}

#[test]
fn cancellation_during_the_last_wide_row_discards_the_entire_selection() {
    let table = wide_table();
    let mappings: Vec<_> = table
        .columns()
        .skip(1)
        .map(|c| map(c.name, c.name))
        .collect();
    let filters = [filter("pick", Test::Equal("keep"))];
    let control = StopSignal::default().control();
    let mut checks = 0;
    // Admission and descriptor checks, then three checks for the first
    // match, one skipped row and the second check of the last match.
    let cancel_at = 1 + table.columns().len() + mappings.len() + filters.len() + 3 + 1 + 2;
    let result = select(&table, &mappings, &filters, || {
        checks += 1;
        if checks == cancel_at {
            control.cancel();
        }
        control.check().map_err(ReadError::Wait)
    });
    assert_eq!(
        result.err(),
        Some(Error::Interrupted(ReadError::Wait(WaitError::Cancelled)))
    );
    assert_eq!(checks, cancel_at);
}
