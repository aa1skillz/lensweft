use super::*;
use crate::{deadline, oracle, private_pack, request};
use lensweft_editor::Scope;
use lensweft_wait::StopSignal;
use std::cell::Cell;

fn output() -> Variable {
    Variable {
        id: Id::new("ledger_out").unwrap(),
        name: "Ledger".into(),
        ty: Scalar::DataTable,
        scope: Scope::Output,
    }
}

fn read<'a>(node: &'a Id, output: &'a Variable, ledger: Request<'a>) -> Read<'a> {
    Read {
        operation: ACTION,
        revision: [7; 32],
        profile: "o1",
        node,
        output,
        ledger,
    }
}

// Synthetic host facts only. Never construct ReadGrant or open a file.
fn authority<'a>(source: Source<'_>, control: &'a WaitControl) -> Authorization<'a> {
    Authorization {
        exact_range: None,
        key: GrantKey {
            revision_hash: [7; 32],
            profile_id: "o1".into(),
            capability: "file.read".into(),
            scope: source.member.into(),
            resource_digest: resource(source, None),
        },
        operation: ACTION,
        node: Id::new("read_ledger").unwrap(),
        destination: Id::new("ledger_out").unwrap(),
        published: true,
        snapshot_consent: true,
        current: &|| true,
        deadline: deadline(),
        control,
    }
}

#[test]
fn descriptor_is_not_authority() {
    let source = oracle("b02-normal-invoices").0;
    let control = StopSignal::default().control();
    let mut auth = authority(source, &control);
    let node = Id::new("read_ledger").unwrap();
    let output = output();
    let good = read(&node, &output, request(source, false, 3));
    assert_eq!(auth.check(good).unwrap().deadline, auth.deadline);
    for invalid in [
        Read {
            operation: ("csv.read", 1),
            ..good
        },
        Read {
            operation: ("excel.read_file", 2),
            ..good
        },
        Read {
            revision: [8; 32],
            ..good
        },
        Read {
            profile: "other",
            ..good
        },
        Read {
            node: &Id::new("another_read").unwrap(),
            ..good
        },
        Read {
            output: &Variable {
                ty: Scalar::Text,
                ..output.clone()
            },
            ..good
        },
        Read {
            output: &Variable {
                scope: Scope::Input,
                ..output.clone()
            },
            ..good
        },
        Read {
            output: &Variable {
                id: Id::new("shadow").unwrap(),
                ..output.clone()
            },
            ..good
        },
        Read {
            ledger: request(oracle("b02-normal-payments").0, true, 3),
            ..good
        },
        Read {
            ledger: Request {
                range: Some("A1:B3"),
                ..good.ledger
            },
            ..good
        },
    ] {
        assert!(matches!(auth.check(invalid), Err(Reject::Scope)));
    }
    auth.published = false;
    assert!(matches!(auth.check(good), Err(Reject::Scope)));
    auth.published = true;
    auth.snapshot_consent = false;
    assert!(matches!(auth.check(good), Err(Reject::Scope)));
    auth.snapshot_consent = true;
    auth.operation = ("csv.read", 1);
    assert!(matches!(auth.check(good), Err(Reject::Scope)));
    auth.operation = ACTION;
    auth.key.capability = "file.write".into();
    assert!(matches!(auth.check(good), Err(Reject::Scope)));
    auth.key.capability = "file.read".into();
    // A bare SHA-256, even the correct one, is not the XLSX-specific identity.
    auth.key.resource_digest =
        std::array::from_fn(|i| u8::from_str_radix(&source.digest[i * 2..i * 2 + 2], 16).unwrap());
    assert!(matches!(auth.check(good), Err(Reject::Scope)));
}

#[test]
fn host_budget_is_clipped_never_reset() {
    let stop = StopSignal::default();
    let control = stop.control();
    let source = oracle("b02-edge-invoices").0;
    let mut auth = authority(source, &control);
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    let good = read(&node, &target, request(source, false, 8));
    auth.deadline = Deadline::after(Duration::from_secs(60)).unwrap();
    let permit = auth.check(good).unwrap();
    assert!(permit.deadline.remaining() <= Duration::from_secs(30));
    auth.deadline = Deadline::after(Duration::from_secs(1)).unwrap();
    assert_eq!(auth.check(good).unwrap().deadline, auth.deadline);
    stop.stop();
    assert!(matches!(
        auth.check(good),
        Err(Reject::Interrupted(WaitError::Stopped))
    ));
}

fn digest(table: Table<'_>, source: Source<'_>, rows: usize) -> String {
    assert!(table.source == source && table.sheet == "Ledger");
    assert_eq!(table.columns().len(), 2);
    assert_eq!(table.rows().len(), rows);
    let mut digest = Sha256::new();
    let mut cell = |row: usize, col: usize, value: &str| {
        digest.update([row as u8, col as u8]);
        digest.update((value.len() as u32).to_be_bytes());
        digest.update(value.as_bytes());
    };
    for (index, column) in table.columns().enumerate() {
        assert_eq!(column.index, index);
        assert_eq!(column.ty, Scalar::Text);
        assert!(!column.nullable);
        cell(1, column.index + 1, column.name);
    }
    for (row, record) in table.rows().enumerate() {
        assert_eq!(record.len(), 2);
        for (col, value) in record.iter().enumerate() {
            cell(row + 2, col + 1, value);
        }
    }
    format!("{:x}", digest.finalize())
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn typed_handoff_no_csv() {
    let mut pack = private_pack();
    let node = Id::new("read_ledger").unwrap();
    let mut target = output();
    let control = StopSignal::default().control();
    for (case, rows) in [("normal", 3), ("edge", 8), ("identity", 4)] {
        for (side, payment) in [("invoices", false), ("payments", true)] {
            let (source, expected) = oracle(&format!("b02-{case}-{side}"));
            target.scope = if payment { Scope::Local } else { Scope::Output };
            let read = read(&node, &target, request(source, payment, rows));
            let generation = Cell::new(9);
            let current = || generation.get() == 9;
            let auth = Authorization {
                current: &current,
                ..authority(source, &control)
            };
            let mut slot = None;
            assert_eq!(bind(&mut pack, read, None, &mut slot), Err(Reject::Scope));
            assert!(slot.is_none());
            bind(&mut pack, read, Some(&auth), &mut slot).unwrap();
            assert_eq!(
                bind(&mut pack, read, Some(&auth), &mut slot),
                Err(Reject::Occupied)
            );
            let bound = slot.unwrap();
            assert_eq!(bound.node_id, node);
            assert_eq!(bound.destination, target.id);
            let actual = bound
                .value
                .inspect(|table| digest(table, source, rows as usize))
                .unwrap();
            assert_eq!(actual, expected);
            // Losing authority at consumer completion discards the result.
            assert_eq!(
                bound.value.inspect(|table| {
                    generation.set(10);
                    table.rows().len()
                }),
                Err(Reject::Stale)
            );
            assert_eq!(
                bound.value.inspect(|_| panic!("revoked view")),
                Err::<(), _>(Reject::Stale)
            );
        }
    }
    println!("O1 direct typed handoff: six Ledger members, 72 cells, no CSV conversion");
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn late_failure_cannot_assign() {
    let mut pack = private_pack();
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    let control = StopSignal::default().control();
    let invalid = Source {
        member: "reject-late",
        digest: "c44c943d547cbe900f67ed178631d7b3321b229ef6180dea7dd319c7cf932acd",
    };
    let mut slot = None;
    let bad = read(&node, &target, request(invalid, false, 3));
    assert_eq!(
        bind(
            &mut pack,
            bad,
            Some(&authority(invalid, &control)),
            &mut slot
        ),
        Err(Reject::Literal)
    );
    assert!(slot.is_none());

    let source = oracle("b02-normal-invoices").0;
    let good = read(&node, &target, request(source, false, 3));
    let calls = Cell::new(0);
    let withdraw = Cell::new(usize::MAX);
    let check = || {
        calls.set(calls.get() + 1);
        calls.get() < withdraw.get()
    };
    let auth = Authorization {
        current: &check,
        ..authority(source, &control)
    };
    bind(&mut pack, good, Some(&auth), &mut slot).unwrap();
    assert!(slot.take().is_some());
    withdraw.set(calls.get());
    calls.set(0);
    assert_eq!(
        bind(&mut pack, good, Some(&auth), &mut slot),
        Err(Reject::Stale)
    );
    assert!(slot.is_none());
    assert_eq!(calls.get(), withdraw.get());
}

#[test]
fn o1_capability_matrix() {
    use lensweft_catalog::{availability, search, Availability, Locale, ENTRIES};
    use lensweft_editor::{Action, Bindings, EditError, Input};

    let mut counts = [0; 2];
    let mut admitted = Vec::new();
    for entry in ENTRIES {
        let Some(group) = ["excel.", "word."]
            .iter()
            .position(|s| entry.id.starts_with(s))
        else {
            continue;
        };
        counts[group] += 1;
        let Kind::Action(action) = &entry.kind else {
            panic!("expected action");
        };
        assert_eq!(action.version, 1);
        if descriptor((entry.id, action.version)).is_ok() {
            admitted.push(entry.id);
        }
    }
    assert_eq!(counts, [19, 5]);
    assert_eq!(admitted, [ACTION.0]);
    for (query, locale) in [
        ("Read Excel file", Locale::En),
        ("Đọc tệp Excel", Locale::Vi),
    ] {
        assert_eq!(
            search(query, locale).first().map(|entry| entry.id),
            Some(ACTION.0)
        );
    }
    // Availability and editor are independent from the synthetic adapter.
    assert_eq!(
        availability(ACTION.0, Some(ACTION.1)),
        Availability::Unsupported
    );
    let target = output();
    assert!(target
        .validate_reference(descriptor(ACTION).unwrap())
        .is_ok());
    for range in [None, Some("A1:B4")] {
        let mut fields = Bindings::default();
        fields
            .inputs
            .insert("path".into(), Input::FilePath("synthetic.xlsx".into()));
        fields
            .inputs
            .insert("sheet".into(), Input::Text("Ledger".into()));
        if let Some(span) = range {
            fields
                .inputs
                .insert("range".into(), Input::Text(span.into()));
        }
        fields.outputs.insert("table".into(), target.id.clone());
        assert_eq!(
            Action::catalog(ACTION.0, ACTION.1, fields),
            Err(EditError::InvalidBinding)
        );
    }
    println!("E02 O1 matrix: Excel=19 Word=5 eligible=1 discoverable=EN+VI DataTable output=typed authoring=blocked availability=unsupported");
}

#[test]
fn range_is_neither_implicit_nor_transferable() {
    let grant = StopSignal::default().control();
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    let ledger = crate::selection::select("b02-edge-invoices", "Ledger", Some("A1:B9")).unwrap();
    let chosen = read(&node, &target, ledger);
    let mut auth = authority(ledger.source, &grant);
    let implicit = Read {
        ledger: Request {
            range: None,
            ..ledger
        },
        ..chosen
    };
    assert!(auth.check(implicit).is_ok());
    assert!(matches!(auth.check(chosen), Err(Reject::Scope)));
    // Editing just the visible selection cannot repurpose a prior key.
    auth.exact_range = ledger.range;
    assert!(matches!(auth.check(chosen), Err(Reject::Scope)));
    auth.key.resource_digest = resource(ledger.source, ledger.range);
    assert!(auth.check(chosen).is_ok());
    assert!(matches!(auth.check(implicit), Err(Reject::Scope)));
    let other = crate::selection::select("b02-edge-payments", "Ledger", ledger.range).unwrap();
    assert!(matches!(
        auth.check(Read {
            ledger: other,
            ..chosen
        }),
        Err(Reject::Scope)
    ));

    // Recheck the real manifest even when request and test host agree on
    // a truncated or invalid range. These cannot reach the XLSX decoder.
    for (span, denial) in [
        ("A1:B4", Reject::PartialRange),
        ("A1:B10", Reject::OutsideRange),
        ("A1:B09", Reject::InvalidRange),
    ] {
        let attempted = Request {
            range: Some(span),
            ..ledger
        };
        auth.exact_range = attempted.range;
        auth.key.resource_digest = resource(ledger.source, attempted.range);
        assert_eq!(
            auth.check(Read {
                ledger: attempted,
                ..chosen
            })
            .err(),
            Some(denial)
        );
    }
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn selected_ranges_keep_full_ledger_and_provenance() {
    let mut pack = private_pack();
    let node = Id::new("read_ledger").unwrap();
    let target = output();
    let stop = StopSignal::default();
    let control = stop.control();
    let mut cells = 0;
    let mut books = 0;
    for (case, span, rows) in [
        ("normal", "A1:B4", 3),
        ("identity", "A1:B5", 4),
        ("edge", "A1:B9", 8),
    ] {
        for side in ["invoices", "payments"] {
            let name = format!("b02-{case}-{side}");
            let (source, expected) = oracle(&name);
            let selection = crate::selection::select(&name, "Ledger", Some(span)).unwrap();
            let chosen = read(&node, &target, selection);
            let mut auth = authority(source, &control);
            auth.exact_range = Some(span);
            auth.key.resource_digest = resource(source, Some(span));
            let mut slot = None;
            bind(&mut pack, chosen, Some(&auth), &mut slot).unwrap();
            let table = slot.unwrap().value;
            let actual = table
                .inspect(|view| {
                    assert_eq!(view.exact_range, Some(span));
                    digest(view, source, rows)
                })
                .unwrap();
            assert_eq!(actual, expected);
            cells += (rows + 1) * 2;
            books += 1;
        }
    }
    assert_eq!((books, cells), (6, 72));
    println!("E02 explicit full ranges: {books} workbooks / {cells} anchored cells agree with independent oracle");
}

#[cfg(target_os = "linux")]
#[path = "worker_tests.rs"]
mod worker_tests;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "handle.rs"]
mod handle;
