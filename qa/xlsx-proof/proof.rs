//! Private synthetic proof. No executable, external workbook API or dispatch.
#![forbid(unsafe_code)]
mod handoff;
mod selection;
mod snapshot;
#[path = "../../crates/lensweft-reconciliation/tests/support/mod.rs"]
mod support;

use lensweft_reconciliation::{reconcile, Outcome};
use lensweft_runtime::csv;
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use snapshot::{Pack, Permit, Reject, Request, Source};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

// One authenticated stdin read even when both independent tests run.
fn private_pack() -> MutexGuard<'static, Pack> {
    static VERIFIED: OnceLock<Mutex<Pack>> = OnceLock::new();
    VERIFIED
        .get_or_init(|| Mutex::new(Pack::verified(std::io::stdin().lock()).unwrap()))
        .lock()
        .unwrap()
}

fn oracle(member: &str) -> (Source<'static>, &'static str) {
    for line in include_str!("oracle.tsv").lines() {
        let mut fields = line.split('\t');
        let name = fields.next().unwrap();
        if name == member {
            let source = Source {
                member: name,
                digest: fields.next().unwrap(),
            };
            return (source, fields.next().unwrap());
        }
    }
    panic!("missing synthetic case")
}

fn request(source: Source<'_>, payment: bool, rows: u32) -> Request<'_> {
    Request {
        source,
        sheet: "Ledger",
        range: None,
        payment,
        rows,
    }
}

fn permit<'a>(source: Source<'a>, control: &'a WaitControl, deadline: Deadline) -> Permit<'a> {
    Permit {
        source,
        exact_range: None,
        deadline,
        control,
        current: &|| true,
    }
}

// Retain the original I0 test-only bridge to B02. No spreadsheet path or
// grant is presented to the CSV host. Acquisition never calls this helper.
fn compare_fixture(
    pack: &mut Pack,
    member: &str,
    payment: bool,
    rows: u32,
    control: &WaitControl,
    deadline: Deadline,
) -> csv::DataTable {
    let (source, expected) = oracle(member);
    let permit = permit(source, control, deadline);
    let snapshot = pack.read(request(source, payment, rows), &permit).unwrap();
    snapshot
        .project(|pairs| {
            let mut digest = Sha256::new();
            let mut csv = String::new();
            for (row, cells) in pairs.iter().enumerate() {
                for (col, cell) in cells.iter().enumerate() {
                    digest.update([row as u8 + 1, col as u8 + 1]);
                    digest.update((cell.len() as u32).to_be_bytes());
                    digest.update(cell.as_bytes());
                    csv.push_str(cell);
                    csv.push(if col == 0 { ',' } else { '\n' });
                }
            }
            assert_eq!(format!("{:x}", digest.finalize()), expected);
            let table = support::read_fixture(csv.as_bytes());
            assert_eq!(table.rows().len(), rows as usize);
            for (row, record) in table.rows().iter().enumerate() {
                for (col, cell) in record.cells().iter().enumerate() {
                    let (identity, sheet, excel_row, excel_col) =
                        snapshot.origin(row, col).unwrap();
                    assert!(identity == source && sheet == "Ledger");
                    assert_eq!((excel_row, excel_col), (row + 2, col + 1));
                    assert!(cell == &pairs[excel_row - 1][excel_col - 1]);
                }
            }
            assert!(snapshot.origin(rows as usize, 0).is_none());
            assert!(snapshot.origin(0, 2).is_none());
            table
        })
        .unwrap()
}

fn deadline() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn dot4() {
    let mut pack = private_pack();
    let control = StopSignal::default().control();
    let end = deadline();
    for (case, rows, matched, exceptions, totals) in [
        ("normal", 3, 2, 1, ["4500000.00", "4400000.00", "100000.00"]),
        ("edge", 8, 3, 5, ["321.00", "349.97", "-28.97"]),
        (
            "identity",
            4,
            4,
            0,
            ["10000000000000001.09", "10000000000000001.08", "0.01"],
        ),
    ] {
        let invoices = compare_fixture(
            &mut pack,
            &format!("b02-{case}-invoices"),
            false,
            rows,
            &control,
            end,
        );
        let payments = compare_fixture(
            &mut pack,
            &format!("b02-{case}-payments"),
            true,
            rows,
            &control,
            end,
        );
        let report = reconcile(&invoices, &payments, "0.01").unwrap();
        assert_eq!(
            (report.matched.len(), report.exceptions.len()),
            (matched, exceptions)
        );
        let t = report.totals;
        assert!([t.invoices, t.payments, t.difference].map(|v| v.to_string()) == totals);
        for group in report.matched.iter().chain(&report.exceptions) {
            for (entries, source, key) in [
                (&group.invoices, &invoices, 0),
                (&group.payments, &payments, 1),
            ] {
                for e in entries {
                    let row = &source.rows()[e.row];
                    assert_eq!(row.end_line(), e.row + 2);
                    assert!(group.invoice_id == row.cells()[key]);
                    assert!(e.amount.to_string() == row.cells()[1 - key]);
                }
            }
        }
        println!(
            "O1: {case} matched={matched}, exceptions={exceptions}, signed_net={}",
            totals[2]
        );
        if case != "identity" {
            let (left, right): (&[u8], &[u8]) = if case == "normal" {
                (
                    include_bytes!(
                        "../../crates/lensweft-reconciliation/examples/b02/invoices.csv"
                    ),
                    include_bytes!(
                        "../../crates/lensweft-reconciliation/examples/b02/payments.csv"
                    ),
                )
            } else {
                (csv::SAMPLE_INVOICES, csv::SAMPLE_PAYMENTS)
            };
            let a = support::read_fixture(left);
            let b = support::read_fixture(right);
            assert!(report == reconcile(&a, &b, "0.01").unwrap());
        } else {
            for id in ["007", "7", "Đơn", "Đo\u{31b}n"] {
                assert!(report
                    .matched
                    .iter()
                    .any(|g| g.invoice_id == id && g.outcome == Outcome::Matched));
            }
        }
    }
    for (member, digest, error) in [
        (
            "reject-formula",
            "9fbe331a700eb464e9676a5ee6d433d667dc8943ada7aeddb0d683b92bf00644",
            Reject::Formula,
        ),
        (
            "reject-numeric",
            "cf2d4ccd117e9bd6aacce387466d6c1be0e8a208253f83269dd8bc721a56ed11",
            Reject::Numeric,
        ),
        (
            "reject-missing",
            "275d69c8ab40979e8d40aeb18aaed57bc67617c1523b21add54736f3695c9b26",
            Reject::Shape,
        ),
        (
            "reject-late",
            "c44c943d547cbe900f67ed178631d7b3321b229ef6180dea7dd319c7cf932acd",
            Reject::Literal,
        ),
    ] {
        let source = Source { member, digest };
        let grant = permit(source, &control, end);
        assert_eq!(
            pack.read(request(source, false, 3), &grant).err(),
            Some(error)
        );
    }
    for (name, rows) in [("b02-normal-payments", 3), ("b02-edge-invoices", 7)] {
        let source = oracle(name).0;
        let grant = permit(source, &control, end);
        assert!(matches!(
            pack.read(request(source, false, rows), &grant),
            Err(Reject::Shape)
        ));
    }
    interrupted_reads(&mut pack);
}

fn interrupted_reads(pack: &mut Pack) {
    use std::cell::Cell;
    let source = oracle("b02-normal-invoices").0;
    let requested = request(source, false, 3);
    let control = StopSignal::default().control();
    let mut grant = permit(source, &control, deadline());

    // Reject a mismatched binding even when both workbooks are in the pack.
    let stale = Source {
        digest: oracle("b02-normal-payments").0.digest,
        ..source
    };
    let other = request(stale, false, 3);
    assert!(matches!(pack.read(other, &grant), Err(Reject::Scope)));
    grant.source = stale;
    assert!(matches!(pack.read(other, &grant), Err(Reject::Stale)));
    grant.source = source;

    // Probe the check count, then invalidate on every single checkpoint,
    // including the last one after both Calamine passes. No partial result.
    let calls = Cell::new(0);
    let fail_at = Cell::new(usize::MAX);
    let current = || {
        calls.set(calls.get() + 1);
        calls.get() < fail_at.get()
    };
    grant.current = &current;
    let snapshot = pack.read(requested, &grant).unwrap();
    let n = calls.get();
    assert!(n > 2);
    for step in 1..=n {
        calls.set(0);
        fail_at.set(step);
        assert!(matches!(pack.read(requested, &grant), Err(Reject::Stale)));
        assert_eq!(calls.get(), step);
    }
    assert_eq!(
        snapshot.project(|_| panic!("stale snapshot was read")),
        Err::<(), _>(Reject::Stale)
    );
    // Use a newly admitted acquisition for the independent cancellation test;
    // the withdrawn snapshot above is never revived.
    grant.current = &|| true;
    let snapshot = pack.read(requested, &grant).unwrap();
    let replacement = StopSignal::default().control();
    grant.control = &replacement;
    grant.deadline = deadline();
    // Withdrawal while the consumer is running must discard its output;
    // swapping in a fresh control cannot turn it into an accepted result.
    assert_eq!(
        snapshot.project(|_| {
            control.cancel();
            1
        }),
        Err(Reject::Interrupted(WaitError::Cancelled))
    );
    assert_eq!(grant.admit(requested), Ok(()));
    assert_eq!(
        snapshot.project(|_| 2),
        Err(Reject::Interrupted(WaitError::Cancelled))
    );

    let stop = StopSignal::default();
    let active = stop.control();
    let stop_late = || {
        calls.set(calls.get() + 1);
        if calls.get() == n {
            stop.stop();
        }
        true
    };
    calls.set(0);
    let last = Permit {
        current: &stop_late,
        control: &active,
        ..grant
    };
    assert!(matches!(
        pack.read(requested, &last),
        Err(Reject::Interrupted(WaitError::Stopped))
    ));
    assert_eq!(calls.get(), n);
    println!("O1: {n}/{n} withdrawal boundaries rejected; no partial result");
}

#[test]
fn only_whole_authorized_sheet() {
    let source = oracle("b02-normal-invoices").0;
    let control = StopSignal::default().control();
    let grant = permit(source, &control, deadline());
    let req = request(source, false, 3);
    for member in ["", "../sheet", "file.xlsx", "ledger/01", "é"] {
        let bad = Source { member, ..source };
        let invalid = Permit {
            source: bad,
            ..grant
        };
        assert_eq!(
            invalid.admit(Request { source: bad, ..req }),
            Err(Reject::Scope)
        );
    }
    for invalid in [
        Request {
            sheet: "Sheet1",
            ..req
        },
        Request {
            range: Some("A1:B2"),
            ..req
        },
        Request {
            range: Some(""),
            ..req
        },
        Request { rows: 0, ..req },
        Request {
            rows: u32::MAX,
            ..req
        },
        Request {
            source: oracle("b02-normal-payments").0,
            ..req
        },
    ] {
        assert_eq!(grant.admit(invalid), Err(Reject::Scope));
    }
}

#[test]
fn original_deadline_and_stop_precedence() {
    let source = oracle("b02-normal-invoices").0;
    let stop = StopSignal::default();
    let control = stop.control();
    let end = Deadline::after(Duration::from_millis(1)).unwrap();
    let grant = permit(source, &control, end);
    let req = request(source, false, 3);
    std::thread::sleep(end.remaining());
    assert_eq!(
        grant.admit(req),
        Err(Reject::Interrupted(WaitError::TimedOut))
    );
    control.cancel();
    assert_eq!(
        grant.admit(req),
        Err(Reject::Interrupted(WaitError::Cancelled))
    );
    stop.stop();
    assert_eq!(
        grant.admit(req),
        Err(Reject::Interrupted(WaitError::Stopped))
    );
}
