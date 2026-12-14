use super::*;
use crate::{deadline, oracle, private_pack, request};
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
        key: GrantKey {
            revision_hash: [7; 32],
            profile_id: "o1".into(),
            capability: "file.read".into(),
            scope: source.member.into(),
            resource_digest: resource(source),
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
