#![cfg(any(target_os = "linux", windows))]

mod support;

use lensweft_reconciliation::{reconcile, Error, Outcome, Side};
use support::read_fixture;

const HEADER: &[u8] = b"invoice_id,amount\n";
const MAX_CENTS: &str = "792281625142643375935439503.35";

#[test]
fn rejects_invalid_amount_syntax_even_inside_a_duplicate_group() {
    let payments = read_fixture(b"invoice_id,amount\nI,1.00\n");
    for amount in [
        "",
        "+1.00",
        "01.00",
        ".50",
        "1.",
        "1.001",
        "1e2",
        "1_000",
        "NaN",
        " 1.00",
        "1.00 ",
        "１.00",
        "792281625142643375935439503.36",
    ] {
        let csv = format!("invoice_id,amount\nI,1.00\nI,{amount}\n");
        let invoices = read_fixture(csv.as_bytes());
        assert_eq!(
            reconcile(&invoices, &payments, "0.01").unwrap_err(),
            Error::InvalidAmount {
                side: Side::Invoice,
                row: 1
            },
            "{amount:?}"
        );
    }
}

#[test]
fn validates_tolerance_and_accepts_both_signed_boundaries() {
    let invoices = read_fixture(b"invoice_id,amount\nA,1\nB,1.0\nC,-1.00\n");
    let payments = read_fixture(b"invoice_id,amount\nA,1.01\nB,0.99\nC,-1.02\n");
    for tolerance in ["", "-0.01", "+0.01", "0.001", "1e-2", " 0.01"] {
        assert_eq!(
            reconcile(&invoices, &payments, tolerance).unwrap_err(),
            Error::InvalidTolerance,
            "{tolerance:?}"
        );
    }

    let report = reconcile(&invoices, &payments, "0.01").unwrap();
    assert_eq!(report.matched.len(), 2);
    assert_eq!(report.matched[0].totals.difference.to_string(), "-0.01");
    assert_eq!(report.matched[1].totals.difference.to_string(), "0.01");
    assert_eq!(report.exceptions.len(), 1);
    assert_eq!(report.exceptions[0].outcome, Outcome::Difference);
}

#[test]
fn rejects_overflow_in_group_partition_and_source_totals() {
    let empty = read_fixture(HEADER);
    for (second_id, payments) in [
        ("A", b"invoice_id,amount\n".as_slice()),
        ("B", b"invoice_id,amount\n".as_slice()),
        ("B", b"invoice_id,amount\nB,0.01\n".as_slice()),
    ] {
        let csv = format!("invoice_id,amount\nA,{MAX_CENTS}\n{second_id},0.01\n");
        let invoices = read_fixture(csv.as_bytes());
        let payments = read_fixture(payments);
        assert_eq!(
            reconcile(&invoices, &payments, "0").unwrap_err(),
            Error::Overflow
        );
    }
    let csv = format!("invoice_id,amount\nA,{MAX_CENTS}\n");
    let invoices = read_fixture(csv.as_bytes());
    assert_eq!(
        reconcile(&invoices, &empty, "0")
            .unwrap()
            .totals
            .invoices
            .to_string(),
        MAX_CENTS
    );
    let payments = read_fixture(b"invoice_id,amount\nA,-0.01\n");
    assert_eq!(
        reconcile(&invoices, &payments, "0").unwrap_err(),
        Error::Overflow
    );
}

#[test]
fn signed_cancellation_preserves_an_exact_representable_total() {
    let payments = read_fixture(HEADER);
    let reordered = format!("invoice_id,amount\nA,{MAX_CENTS}\nA,-0.01\nA,0.01\n");
    let reordered = read_fixture(reordered.as_bytes());
    let report = reconcile(&reordered, &payments, "0").unwrap();
    assert_eq!(report.totals.invoices.to_string(), MAX_CENTS);

    let csv = format!("invoice_id,amount\nA,{MAX_CENTS}\nA,0.01\nA,-0.01\n");
    let invoices = read_fixture(csv.as_bytes());
    let report = reconcile(&invoices, &payments, "0").unwrap();
    assert_eq!(report.totals.invoices.to_string(), MAX_CENTS);
}

#[test]
fn rejects_missing_keys_on_both_sides() {
    let empty = read_fixture(HEADER);
    let invoices = read_fixture(b"invoice_id,amount\n,1\n");
    let payments = read_fixture(b"invoice_id,amount\nA,1\n\" \t\",2\n");
    assert_eq!(
        reconcile(&invoices, &empty, "0").unwrap_err(),
        Error::MissingKey {
            side: Side::Invoice,
            row: 0
        }
    );
    assert_eq!(
        reconcile(&empty, &payments, "0").unwrap_err(),
        Error::MissingKey {
            side: Side::Payment,
            row: 1
        }
    );
}

#[test]
fn keeps_all_records_of_a_duplicate_on_both_sides_without_matching() {
    let invoices = read_fixture(b"invoice_id,amount\nI,1\nI,2\n");
    let payments = read_fixture(b"amount,invoice_id\n2,I\n1,I\n");
    let report = reconcile(&invoices, &payments, "0").unwrap();
    assert!(report.matched.is_empty());
    assert_eq!(report.exceptions.len(), 1);
    let group = &report.exceptions[0];
    assert_eq!(group.outcome, Outcome::DuplicateBoth);
    let entries = |rows: &[lensweft_reconciliation::Entry]| {
        rows.iter()
            .map(|r| (r.row, r.amount.to_string()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        entries(&group.invoices),
        [(0, "1.00".into()), (1, "2.00".into())]
    );
    assert_eq!(
        entries(&group.payments),
        [(0, "2.00".into()), (1, "1.00".into())]
    );
}

#[test]
fn rejects_missing_renamed_and_extra_columns() {
    let empty = read_fixture(HEADER);
    for csv in [
        b"invoice_id\nI\n".as_slice(),
        b"invoice_id,Amount\nI,1\n",
        b"invoice_id,amount,extra\nI,1,x\n",
    ] {
        let invalid = read_fixture(csv);
        assert_eq!(
            reconcile(&invalid, &empty, "0").unwrap_err(),
            Error::InvalidSchema(Side::Invoice)
        );
        assert_eq!(
            reconcile(&empty, &invalid, "0").unwrap_err(),
            Error::InvalidSchema(Side::Payment)
        );
    }
}

#[test]
fn large_signed_partition_totals_and_one_cent_differences_are_exact() {
    let empty = read_fixture(HEADER);
    for sign in ["", "-"] {
        let max = format!("{sign}{MAX_CENTS}");
        let data = format!(
            "invoice_id,amount\nA,{max}\nB,{sign}0.01\nC,{}0.01\n",
            if sign.is_empty() { "-" } else { "" }
        );
        let invoices = read_fixture(data.as_bytes());
        let report = reconcile(&invoices, &empty, "0").unwrap();
        assert_eq!(report.totals.invoices.to_string(), max);
        let invoices = read_fixture(format!("invoice_id,amount\nA,{max}").as_bytes());
        let payments = read_fixture(
            format!("invoice_id,amount\nA,{sign}792281625142643375935439503.34").as_bytes(),
        );
        let report = reconcile(&invoices, &payments, "0.01").unwrap();
        assert_eq!(report.matched.len(), 1);
        assert_eq!(report.totals.difference.to_string(), format!("{sign}0.01"));
    }
}
