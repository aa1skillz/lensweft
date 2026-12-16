use super::*;
use crate::csv::{invoice_sample, parse};
use lensweft_editor::Scalar;
use lensweft_wait::{StopSignal, WaitError};
use std::cell::Cell;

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

#[test]
fn schema_validation_matches_select_on_aliases_filters_and_invalid_plans() {
    type ValidationCase<'a> = (&'a [Mapping<'a>], &'a [Filter<'a>], fn() -> Error);

    let table = fixture("clé,amount,status\n001,9007199254740993.0100,open\n002, 0.00,closed");
    let mapped = [map("clé", "amount"), map("amount", "Số tiền")];
    let original_names = [filter("status", Test::Equal("open"))];
    assert_eq!(
        validate_plan(&table, &mapped, &original_names, || Ok(())),
        Ok(())
    );
    let selected = select(&table, &mapped, &original_names, || Ok(())).unwrap();
    assert_eq!(selected.rows()[0].cells(), ["001", "9007199254740993.0100"]);
    assert_eq!(selected.rows().len(), 1);

    let decomposed = [map("cle\u{301}", "normalized")];
    let duplicate = [map("clé", "amount"), map("status", "amount")];
    let alias_as_source = [filter("Số tiền", Test::Equal("0.00"))];
    let oversized = "á".repeat(MAX_BYTES / 2);
    let budget = [filter("status", Test::StartsWith(&oversized))];
    let cases: &[ValidationCase<'_>] = &[
        (&decomposed, &[], || Error::UnknownMappingSource(0)),
        (&duplicate, &[], || Error::DuplicateTarget(1)),
        (&mapped, &alias_as_source, || Error::UnknownFilterSource(0)),
        (&mapped, &budget, || Error::TooLarge),
    ];
    for &(mappings, filters, error) in cases {
        assert_eq!(
            validate_plan(&table, mappings, filters, || Ok(())),
            Err(error())
        );
        assert_eq!(
            select(&table, mappings, filters, || Ok(())).err(),
            Some(error())
        );
    }

    let mut ambiguous = fixture("first,second");
    ambiguous.columns[1] = "first".into();
    assert_eq!(
        validate_plan(&ambiguous, &[map("first", "projected")], &[], || Ok(())),
        Err(Error::AmbiguousSchema(1))
    );
}

#[test]
fn validation_skips_rows_and_cannot_authorize_a_later_selection() {
    let header = fixture("key,amount");
    let full = fixture("key,amount\n001,100.00\n002,300.00\n003,400.00");
    let map = [map("amount", "Số tiền")];
    let pred = [filter("key", Test::StartsWith("00"))];
    let validate = |table| {
        let mut calls = 0;
        validate_plan(table, &map, &pred, || {
            calls += 1;
            Ok(())
        })
        .unwrap();
        calls
    };
    let calls = validate(&header);
    assert_eq!(validate(&full), calls);
    assert_eq!(calls, 1 + 2 + 1 + 1 + 1);
    let mut selected_calls = 0;
    let output = select(&full, &map, &pred, || {
        selected_calls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(output.rows().len(), 3);
    assert_eq!(selected_calls, calls + output.rows().len());

    // The prior valid schema cannot authorize using the table after revocation.
    let mut deny_calls = 0;
    let selection = select(&full, &map, &pred, || {
        deny_calls += 1;
        Err(ReadError::Denied)
    });
    assert_eq!(selection.err(), Some(Error::Interrupted(ReadError::Denied)));
    assert_eq!(deny_calls, 1);
}

#[test]
fn plan_validation_vetoes_pending_diagnostics_and_preserves_first_interruption() {
    let table = fixture("key,amount\n001,100.00");
    let stop = StopSignal::default();
    let control = stop.control();
    let mut calls = 0;
    assert_eq!(
        validate_plan(&table, &[], &[], || {
            calls += 1;
            if calls == 2 {
                stop.stop();
            }
            control.check().map_err(ReadError::Wait)
        }),
        Err(Error::Interrupted(ReadError::Wait(WaitError::Stopped)))
    );
    assert_eq!(calls, 2);

    let mut calls = 0;
    assert_eq!(
        validate_plan(&table, &[map("missing", "visible")], &[], || {
            calls += 1;
            Err(ReadError::Denied)
        }),
        Err(Error::Interrupted(ReadError::Denied))
    );
    assert_eq!(calls, 1);
}

#[test]
fn plan_validation_rechecks_success_and_does_not_return_a_disclosure_token() {
    let table = fixture("key,amount");
    let control = StopSignal::default().control();
    let mut steps = 0;
    let result = validate_plan(&table, &[map("amount", "text")], &[], || {
        steps += 1;
        // Initial check, two header fields, one mapping, and final check.
        if steps == 5 {
            control.cancel();
        }
        control.check().map_err(ReadError::Wait)
    });
    assert_eq!(
        result,
        Err(Error::Interrupted(ReadError::Wait(WaitError::Cancelled)))
    );
    assert_eq!(steps, 5);
}

#[test]
fn select_refusal_stop_withholds_a_pending_mapping_diagnostic() {
    let table = fixture("a,b\n001,9.0100");
    let stop = StopSignal::default();
    let control = stop.control();
    let mut checks = 0;
    let result = select(&table, &[map("absent", "alias")], &[], || {
        checks += 1;
        let current = control.check().map_err(ReadError::Wait);
        // Inject a trusted local Stop after the last permitted mapping
        // checkpoint. No rows or user data are involved in the decision.
        if checks == 4 {
            stop.stop();
        }
        current
    });
    assert_eq!(
        result.err(),
        Some(Error::Interrupted(ReadError::Wait(WaitError::Stopped)))
    );
    assert_eq!(checks, 5);
}

#[test]
fn select_refusal_late_policy_veto_is_distinct_from_first_interruption() {
    let table = fixture("a,b");
    let mappings = [map("a", "alias")];
    let filters = [filter("alias", Test::Equal("example"))];
    for expired in [false, true] {
        let interrupt = || {
            if expired {
                ReadError::Wait(WaitError::TimedOut)
            } else {
                ReadError::Denied
            }
        };
        let mut checks = 0;
        let result = select(&table, &mappings, &filters, || {
            checks += 1;
            // Trusted synthetic host returns its next deadline/grant
            // decision after resolving the last descriptor.
            if checks >= 6 {
                Err(interrupt())
            } else {
                Ok(())
            }
        });
        assert_eq!(result.err(), Some(Error::Interrupted(interrupt())));
        assert_eq!(checks, 6);
    }

    let mut checks = 0;
    let result = select(&table, &mappings, &filters, || {
        checks += 1;
        assert_eq!(checks, 1, "must not check again after a definite veto");
        Err(ReadError::Denied)
    });
    assert_eq!(result.err(), Some(Error::Interrupted(ReadError::Denied)));
}

#[test]
fn select_refusal_live_errors_remain_precise_and_success_check_cadence_is_unchanged() {
    let table = fixture("id,amount\n001,9007199254740993.0100\n002, 0.00");
    let mut checks = 0;
    let problem = select(&table, &[map("missing", "alias")], &[], || {
        checks += 1;
        Ok(())
    });
    assert_eq!(problem.err(), Some(Error::UnknownMappingSource(0)));
    let refusal_checks = checks;
    checks = 0;
    let view = select(
        &table,
        &[map("amount", "Số tiền"), map("id", "Mã")],
        &[filter("id", Test::StartsWith("00"))],
        || {
            checks += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(view.rows()[0].cells(), ["9007199254740993.0100", "001"]);
    assert_eq!(view.rows()[1].cells(), [" 0.00", "002"]);
    assert_eq!(checks, 1 + 2 + 2 + 1 + 2 + 1);
    assert_eq!(refusal_checks, 1 + 2 + 1 + 1);
}

#[test]
fn contains_matches_literal_unicode_and_preserves_duplicate_coordinates() {
    let table = fixture(concat!(
        "id,state\n",
        "RĐỗ*[I04],keep\n",
        "RĐỗ*[I04],skip\n",
        "Rđỗ*[I04],keep\n",
        "RĐo\u{0302}\u{0303}*[I04],keep\n",
        "RĐỗ*[I04],keep",
    ));
    let view = select(
        &table,
        &[map("state", "Status"), map("id", "Invoice")],
        &[
            filter("id", Test::Contains("Đỗ*[I")),
            filter("state", Test::Equal("keep")),
        ],
        || Ok(()),
    )
    .unwrap();
    let records: Vec<_> = view
        .rows()
        .iter()
        .map(|row| {
            assert_eq!(row.cells(), ["keep", "RĐỗ*[I04]"]);
            (row.source_index, row.end_line)
        })
        .collect();
    assert_eq!(records, [(0, 2), (4, 6)]);
}

#[test]
fn contains_checks_empty_and_aggregate_utf8_limits_without_visiting_rows() {
    let table = fixture("id\n");
    let mappings = [map("id", "Invoice")];
    let empty = [filter("id", Test::Contains(""))];
    assert_eq!(
        validate_plan(&table, &mappings, &empty, || Ok(())),
        Err(Error::EmptyContainsOperand(0))
    );
    assert_eq!(
        select(&table, &mappings, &empty, || Ok(())).err(),
        Some(Error::EmptyContainsOperand(0))
    );

    let fixed = "id".len() + "Invoice".len() + "id".len();
    let mut operand = "Đ".repeat((MAX_BYTES - fixed) / 2);
    operand.extend(std::iter::repeat_n('x', (MAX_BYTES - fixed) % 2));
    let filters = [filter("id", Test::Contains(&operand))];
    assert_eq!(
        validate_plan(&table, &mappings, &filters, || Ok(())),
        Ok(())
    );
    let view = select(&table, &mappings, &filters, || Ok(())).unwrap();
    assert_eq!(view.columns()[0].output.name, "Invoice");
    assert!(view.rows().is_empty());

    operand.push('x');
    let filters = [filter("id", Test::Contains(&operand))];
    assert_eq!(
        validate_plan(&table, &mappings, &filters, || Ok(())),
        Err(Error::TooLarge)
    );
    assert_eq!(
        select(&table, &mappings, &filters, || Ok(())).err(),
        Some(Error::TooLarge)
    );
}

#[test]
fn contains_withholds_all_rows_when_final_stop_arrives() {
    let table = fixture("id\nI04\nI04\nII05");
    let mappings = [map("id", "Invoice")];
    let filters = [filter("id", Test::Contains("04"))];
    let polls = Cell::new(0);
    let view = select(&table, &mappings, &filters, || {
        polls.set(polls.get() + 1);
        Ok(())
    })
    .unwrap();
    assert_eq!(view.rows().len(), 2);
    let remaining = Cell::new(polls.get());
    let stop = StopSignal::default();
    let control = stop.control();
    let denied = select(&table, &mappings, &filters, || {
        remaining.set(remaining.get() - 1);
        if remaining.get() == 0 {
            stop.stop();
        }
        control.check().map_err(ReadError::Wait)
    });
    assert_eq!(
        denied.err(),
        Some(Error::Interrupted(ReadError::Wait(WaitError::Stopped)))
    );
}

#[test]
fn inspect_plan_distinguishes_literal_contradiction_from_no_observed_matches() {
    let mappings = [map("id", "Invoice")];
    let full = fixture("id,team\nÉ,blue\nOther,red");
    let header = fixture("id,team\n");
    for table in [&full, &header] {
        for contradiction in [
            Test::Equal("E\u{301}"),
            Test::NotEqual("É"),
            Test::StartsWith("é"),
            Test::Contains("E"),
        ] {
            let filters = [filter("id", Test::Equal("É")), filter("id", contradiction)];
            assert_eq!(
                inspect_plan(table, &mappings, &filters, || Ok(())),
                Ok(PlanOutcome::ProvenEmpty)
            );
            assert_eq!(validate_plan(table, &mappings, &filters, || Ok(())), Ok(()));
            assert!(select(table, &mappings, &filters, || Ok(()))
                .unwrap()
                .rows()
                .is_empty());
        }

        let cross_column = [
            filter("id", Test::Equal("É")),
            filter("team", Test::NotEqual("É")),
        ];
        for filters in [
            &cross_column[..],
            &[filter("id", Test::Equal("missing"))][..],
            &[
                filter("id", Test::StartsWith("a")),
                filter("id", Test::StartsWith("z")),
            ][..],
        ] {
            assert_eq!(
                inspect_plan(table, &mappings, filters, || Ok(())),
                Ok(PlanOutcome::NotProvenEmpty)
            );
        }
    }
}

#[test]
fn inspect_plan_and_select_agree_with_exact_two_column_literal_oracle() {
    let table = fixture(concat!(
        "id,team\n",
        "\"\",green\n",
        "É,blue\n",
        "É,green\n",
        "Other,blue\n",
        "É,blue\n",
        "E\u{301},blue\n",
        " É,blue"
    ));
    let mappings = [map("id", "Invoice")];
    let raw = [
        ("", "green"),
        ("É", "blue"),
        ("É", "green"),
        ("Other", "blue"),
        ("É", "blue"),
        ("E\u{301}", "blue"),
        (" É", "blue"),
    ];
    for equal in ["", "É", "E\u{301}", " É", "Other", "unknown"] {
        for expected_prefix in ["", "É", "E", " "] {
            let filters = [
                filter("team", Test::Equal("blue")),
                filter("id", Test::Equal(equal)),
                filter("id", Test::StartsWith(expected_prefix)),
            ];
            let expected_outcome = if equal.starts_with(expected_prefix) {
                PlanOutcome::NotProvenEmpty
            } else {
                PlanOutcome::ProvenEmpty
            };
            assert_eq!(
                inspect_plan(&table, &mappings, &filters, || Ok(())),
                Ok(expected_outcome)
            );
            let expected: Vec<_> = raw
                .iter()
                .enumerate()
                .filter(|(_, (id, team))| {
                    *id == equal && *team == "blue" && id.starts_with(expected_prefix)
                })
                .map(|(index, (id, _))| (index, index + 2, *id))
                .collect();
            let view = select(&table, &mappings, &filters, || Ok(())).unwrap();
            assert_eq!(view.columns()[0].output.name, "Invoice");
            let actual: Vec<_> = view
                .rows()
                .iter()
                .map(|row| (row.source_index, row.end_line, row.cells()[0]))
                .collect();
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn inspect_plan_proven_empty_still_refuses_invalid_descriptors_and_late_veto() {
    let table = fixture("id\nA\nB\nA");
    let mappings = [map("id", "Invoice")];
    let a = filter("id", Test::Equal("A"));
    let no_a = filter("id", Test::NotEqual("A"));
    let filters = [a, no_a];
    let invalid = [a, no_a, filter("not-present", Test::Contains("any"))];
    assert_eq!(
        inspect_plan(&table, &mappings, &invalid, || Ok(())),
        Err(Error::UnknownFilterSource(2))
    );
    assert_eq!(
        select(&table, &mappings, &invalid, || Ok(())).err(),
        Some(Error::UnknownFilterSource(2))
    );

    let mut plan_checks = 0;
    assert_eq!(
        inspect_plan(&table, &mappings, &filters, || {
            plan_checks += 1;
            Ok(())
        }),
        Ok(PlanOutcome::ProvenEmpty)
    );
    assert_eq!(plan_checks, 6); // entry, schema, mapping, two filters, final
    let mut checks = 0;
    assert_eq!(
        inspect_plan(&table, &mappings, &filters, || {
            checks += 1;
            if checks == plan_checks {
                Err(ReadError::Denied)
            } else {
                Ok(())
            }
        }),
        Err(Error::Interrupted(ReadError::Denied))
    );

    let stop = StopSignal::default();
    let control = stop.control();
    let mut checks = 0;
    let vetoed = select(&table, &mappings, &filters, || {
        checks += 1;
        if checks == plan_checks + table.rows().len() {
            stop.stop();
        }
        control.check().map_err(ReadError::Wait)
    });
    assert_eq!(checks, 9); // identical row and final checks to any empty selection
    assert_eq!(
        vetoed.err(),
        Some(Error::Interrupted(ReadError::Wait(WaitError::Stopped)))
    );
}

#[test]
fn exact_membership_selects_real_ledger_rows_once_and_preserves_ordered_ties() {
    use crate::csv::ordering::{ordered_window, Direction, Key};

    let (_, payments) = invoice_sample().unwrap();
    let mappings = [map("invoice_id", "Invoice"), map("amount", "Amount")];
    let members = ["I08", "I05", "I04", "I05"];
    let membership = ExactMembership::new("invoice_id", &members).unwrap();
    let view = select_with_exact_membership(
        &payments,
        &mappings,
        &[filter("amount", Test::NotEqual("80.00"))],
        membership,
        || Ok(()),
    )
    .unwrap();
    let origins: Vec<_> = view
        .rows()
        .iter()
        .map(|row| (row.source_index, row.end_line))
        .collect();
    assert_eq!(origins, [(3, 5), (4, 6), (5, 7)]);
    let keys = [Key {
        alias: "Invoice",
        direction: Direction::Descending,
    }];
    let window = ordered_window(&view, &keys, 0, 2, || Ok(())).unwrap();
    assert_eq!(
        window
            .iter()
            .map(|row| (row.source_index, row.end_line))
            .collect::<Vec<_>>(),
        [(4, 6), (5, 7)]
    );
    assert!(window.iter().all(|row| row.cells() == ["I05", "50.00"]));
}

#[test]
fn exact_membership_does_not_normalize_and_honors_late_revocation() {
    let table = fixture("id\n\"\"\nÉ\nE\u{301}\né\n É");
    let columns = [map("id", "Invoice")];
    let members = ["É", "", "É"];
    let clause = ExactMembership::new("id", &members).unwrap();
    let mut polls = 0;
    let view = select_with_exact_membership(&table, &columns, &[], clause, || {
        polls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(view.rows().len(), 2);
    assert_eq!(
        (view.rows()[0].source_index, view.rows()[0].cells()),
        (0, &[""][..])
    );
    assert_eq!(
        (view.rows()[1].source_index, view.rows()[1].cells()),
        (1, &["É"][..])
    );
    assert!(select_with_exact_membership(
        &table,
        &columns,
        &[filter("id", Test::Equal("E\u{301}"))],
        clause,
        || Ok(())
    )
    .unwrap()
    .rows()
    .is_empty());

    let mut checks = 0;
    let denial = select_with_exact_membership(&table, &columns, &[], clause, || {
        checks += 1;
        if checks == polls {
            Err(ReadError::Denied)
        } else {
            Ok(())
        }
    });
    assert_eq!(checks, polls);
    assert_eq!(denial.err(), Some(Error::Interrupted(ReadError::Denied)));
}

#[test]
fn exact_membership_shares_the_work_and_utf8_budgets_with_normal_filters() {
    let table = fixture("id\n");
    let columns = [map("id", "Invoice")];
    assert!(ExactMembership::new("id", &[]).is_none());
    assert!(ExactMembership::new("id", &[""; MAX_FILTERS + 1]).is_none());

    let members = [""; MAX_FILTERS];
    let maximal = ExactMembership::new("id", &members).unwrap();
    assert!(
        select_with_exact_membership(&table, &columns, &[], maximal, || Ok(()))
            .unwrap()
            .rows()
            .is_empty()
    );
    let ordinary = [filter("id", Test::Equal("A"))];
    assert_eq!(
        select_with_exact_membership(&table, &columns, &ordinary, maximal, || Ok(())).err(),
        Some(Error::TooLarge)
    );

    let fixed = "id".len() + "Invoice".len() + "id".len();
    let mut literal = "é".repeat((MAX_BYTES - fixed) / 2);
    literal.extend(std::iter::repeat_n('x', (MAX_BYTES - fixed) % 2));
    let members = [&*literal];
    let bounded = ExactMembership::new("id", &members).unwrap();
    assert!(select_with_exact_membership(&table, &columns, &[], bounded, || Ok(())).is_ok());
    literal.push('x');
    let members = [&*literal];
    let excess = ExactMembership::new("id", &members).unwrap();
    assert_eq!(
        select_with_exact_membership(&table, &columns, &[], excess, || Ok(())).err(),
        Some(Error::TooLarge)
    );

    let contradictory = [
        filter("id", Test::Equal("A")),
        filter("id", Test::Equal("B")),
    ];
    let members = ["A"];
    let unresolved = ExactMembership::new("missing", &members).unwrap();
    assert_eq!(
        select_with_exact_membership(&table, &columns, &contradictory, unresolved, || Ok(())).err(),
        Some(Error::UnknownFilterSource(2))
    );
}

#[test]
fn exact_pairs_select_embedded_ledger_matches_without_crossing_pair_components() {
    let (invoices, payments) = invoice_sample().unwrap();
    let mappings = [map("invoice_id", "Invoice"), map("amount", "Amount")];
    let members = [
        ("I04", "41.00"),
        ("I05", "40.00"),
        ("I05", "50.00"),
        ("I05", "50.00"),
    ];
    let pairs = ExactPairMembership::new("invoice_id", "amount", &members).unwrap();
    let invoices_view =
        select_with_exact_pairs(&invoices, &mappings, &[], pairs, || Ok(())).unwrap();
    let payments_view =
        select_with_exact_pairs(&payments, &mappings, &[], pairs, || Ok(())).unwrap();
    let origins = |view: &Selection<'_>| {
        view.rows()
            .iter()
            .map(|r| (r.source_index, r.end_line))
            .collect::<Vec<_>>()
    };

    // I04/40.00 occurs in both inputs. Both components occur in the query,
    // but not in one pair, so it must not leak into either result.
    assert_eq!(origins(&invoices_view), [(4, 6), (5, 7)]);
    assert_eq!(origins(&payments_view), [(4, 6), (5, 7)]);
    assert_eq!(invoices_view.rows()[0].cells(), ["I04", "41.00"]);
    assert!(payments_view
        .rows()
        .iter()
        .all(|r| r.cells() == ["I05", "50.00"]));

    let one = select_with_exact_pairs(
        &invoices,
        &mappings,
        &[filter("invoice_id", Test::Contains("04"))],
        pairs,
        || Ok(()),
    )
    .unwrap();
    assert_eq!(origins(&one), [(4, 6)]);
}

#[test]
fn exact_pairs_keep_amounts_as_text_and_withhold_matches_on_final_stop() {
    let table = fixture("id,amount\nÉ,40.00\nÉ,040.00\nÉ,40\nÉ,40.000\nÉ,\nE\u{301},40.00");
    let columns = [map("amount", "Amount"), map("id", "Invoice")];
    let set = [("É", "40.00"), ("É", "")];
    let pairs = ExactPairMembership::new("id", "amount", &set).unwrap();
    let mut seen = 0;
    let view = select_with_exact_pairs(&table, &columns, &[], pairs, || {
        seen += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(view.rows().len(), 2);
    assert_eq!(
        (view.rows()[0].source_index, view.rows()[0].cells()),
        (0, &["40.00", "É"][..])
    );
    assert_eq!(
        (view.rows()[1].source_index, view.rows()[1].cells()),
        (4, &["", "É"][..])
    );

    let stop = StopSignal::default();
    let control = stop.control();
    let mut polls = 0;
    let veto = select_with_exact_pairs(&table, &columns, &[], pairs, || {
        polls += 1;
        if polls == seen {
            stop.stop();
        }
        control.check().map_err(ReadError::Wait)
    });
    assert_eq!(polls, seen);
    assert_eq!(
        veto.err(),
        Some(Error::Interrupted(ReadError::Wait(WaitError::Stopped)))
    );
}

#[test]
fn exact_pairs_require_distinct_sources_and_share_combined_budgets() {
    let table = fixture("id,amount\n");
    let columns = [map("id", "Invoice")];
    assert!(ExactPairMembership::new("id", "amount", &[]).is_none());
    assert!(ExactPairMembership::new("id", "id", &[("A", "A")]).is_none());
    assert!(ExactPairMembership::new("id", "amount", &[("A", "1"); MAX_EXACT_PAIRS + 1]).is_none());

    let members = [("A", "1"); MAX_EXACT_PAIRS];
    let full = ExactPairMembership::new("id", "amount", &members).unwrap();
    assert!(select_with_exact_pairs(&table, &columns, &[], full, || Ok(())).is_ok());
    let filter = [filter("id", Test::Equal("A"))];
    assert_eq!(
        select_with_exact_pairs(&table, &columns, &filter, full, || Ok(())).err(),
        Some(Error::TooLarge)
    );

    let fixed = "id".len() + "Invoice".len() + "id".len() + "amount".len() + "1".len();
    let mut text = "é".repeat((MAX_BYTES - fixed) / 2);
    text.extend(std::iter::repeat_n('x', (MAX_BYTES - fixed) % 2));
    let members = [(&*text, "1")];
    let within = ExactPairMembership::new("id", "amount", &members).unwrap();
    assert!(select_with_exact_pairs(&table, &columns, &[], within, || Ok(())).is_ok());
    text.push('x');
    let members = [(&*text, "1")];
    let over = ExactPairMembership::new("id", "amount", &members).unwrap();
    assert_eq!(
        select_with_exact_pairs(&table, &columns, &[], over, || Ok(())).err(),
        Some(Error::TooLarge)
    );

    let contradictory = [
        super::Filter {
            source: "id",
            test: Test::Equal("A"),
        },
        super::Filter {
            source: "id",
            test: Test::Equal("B"),
        },
    ];
    let bad = ExactPairMembership::new("id", "hidden-or-missing", &[("A", "1")]).unwrap();
    assert_eq!(
        select_with_exact_pairs(&table, &columns, &contradictory, bad, || Ok(())).err(),
        Some(Error::UnknownFilterSource(3))
    );
}
