#![cfg(any(target_os = "linux", windows))]

mod support;

use lensweft_reconciliation::{reconcile, Group, Outcome, Totals};
use support::read_fixture;

fn amounts(t: Totals) -> [String; 3] {
    [t.invoices, t.payments, t.difference].map(|value| value.to_string())
}

fn outcomes<'a>(groups: &[Group<'a>]) -> Vec<(&'a str, Outcome)> {
    groups.iter().map(|g| (g.invoice_id, g.outcome)).collect()
}

#[test]
fn canonical_r3_partitions_reconcile() {
    let invoices = read_fixture(include_bytes!("../examples/b02/invoices.csv"));
    let payments = read_fixture(include_bytes!("../examples/b02/payments.csv"));
    let r = reconcile(&invoices, &payments, "0.01").unwrap();
    assert_eq!(
        outcomes(&r.matched),
        [
            ("INV-1042", Outcome::Matched),
            ("INV-1044", Outcome::Matched)
        ]
    );
    assert_eq!(outcomes(&r.exceptions), [("INV-1043", Outcome::Difference)]);
    assert_eq!(
        amounts(r.matched_totals),
        ["3300000.00", "3300000.00", "0.00"]
    );
    assert_eq!(
        amounts(r.exception_totals),
        ["1200000.00", "1100000.00", "100000.00"]
    );
    assert_eq!(amounts(r.totals), ["4500000.00", "4400000.00", "100000.00"]);
}

#[test]
fn embedded_edge_moves_one_cent_between_partitions_without_changing_source_totals() {
    // Exercise the in-memory Studio / --edge inputs independently of path pinning.
    let (invoices, payments) = lensweft_runtime::csv::invoice_sample().unwrap();
    let exact = reconcile(&invoices, &payments, "0").unwrap();
    let inclusive = reconcile(&invoices, &payments, "0.01").unwrap();
    assert_eq!(amounts(exact.totals), ["321.00", "349.97", "-28.97"]);
    assert_eq!(exact.totals, inclusive.totals);
    assert_eq!(amounts(exact.matched_totals), ["80.00", "80.00", "0.00"]);
    assert_eq!(
        amounts(inclusive.matched_totals),
        ["100.00", "99.99", "0.01"]
    );
    assert_eq!(
        amounts(exact.exception_totals),
        ["241.00", "269.97", "-28.97"]
    );
    assert_eq!(
        amounts(inclusive.exception_totals),
        ["221.00", "249.98", "-28.98"]
    );
    assert_eq!(exact.exceptions[0].invoice_id, "I02");
    assert_eq!(exact.exceptions[0].outcome, Outcome::Difference);
    assert_eq!(inclusive.matched[1].invoice_id, "I02");
    assert_eq!(exact.exceptions[1..], inclusive.exceptions);
}

#[test]
fn steward_edge_counts_every_row_once_without_fanout() {
    let invoices = read_fixture(lensweft_runtime::csv::SAMPLE_INVOICES);
    let payments = read_fixture(lensweft_runtime::csv::SAMPLE_PAYMENTS);
    let r = reconcile(&invoices, &payments, "0.01").unwrap();
    assert_eq!(
        outcomes(&r.matched),
        [
            ("I01", Outcome::Matched),
            ("I02", Outcome::Matched),
            ("I07", Outcome::Matched)
        ]
    );
    assert_eq!(
        outcomes(&r.exceptions),
        [
            ("I03", Outcome::Difference),
            ("I04", Outcome::DuplicateInvoice),
            ("I05", Outcome::DuplicatePayment),
            ("I06", Outcome::MissingPayment),
            ("I08", Outcome::OrphanPayment)
        ]
    );
    assert_eq!(amounts(r.exceptions[0].totals), ["30.00", "29.98", "0.02"]);
    assert_eq!(amounts(r.exceptions[1].totals), ["81.00", "40.00", "41.00"]);
    assert_eq!(
        amounts(r.exceptions[2].totals),
        ["50.00", "100.00", "-50.00"]
    );
    assert_eq!(amounts(r.matched_totals), ["100.00", "99.99", "0.01"]);
    assert_eq!(amounts(r.exception_totals), ["221.00", "249.98", "-28.98"]);
    assert_eq!(amounts(r.totals), ["321.00", "349.97", "-28.97"]);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for group in r.matched.iter().chain(&r.exceptions) {
        for (entries, source, seen) in [
            (&group.invoices, &invoices, &mut left),
            (&group.payments, &payments, &mut right),
        ] {
            for e in entries {
                let cells = source.rows()[e.row].cells();
                assert_eq!(group.invoice_id, cells[0]);
                assert_eq!(e.amount.to_string(), cells[1]);
                seen.push(e.row);
            }
        }
    }
    left.sort_unstable();
    right.sort_unstable();
    assert_eq!(left, (0..invoices.rows().len()).collect::<Vec<_>>());
    assert_eq!(right, (0..payments.rows().len()).collect::<Vec<_>>());
}

#[test]
fn exact_text_keys_and_snapshot_positions_survive_projection() {
    let invoices = read_fixture(
        "\u{feff}amount,invoice_id\r\n-1,1\r\n0.1,001\r\n-0.00,\"Đơn,\n=2\"\r\n2, 1\r\n".as_bytes(),
    );
    let payments =
        read_fixture("invoice_id,amount\n001,0.11\n1,-0.98\n\"Đơn,\n=2\",0\n 1,2.00".as_bytes());
    let r = reconcile(&invoices, &payments, "0.01").unwrap();
    assert_eq!(r, reconcile(&invoices, &payments, "0.01").unwrap());
    assert_eq!(
        outcomes(&r.matched),
        [
            (" 1", Outcome::Matched),
            ("001", Outcome::Matched),
            ("Đơn,\n=2", Outcome::Matched)
        ]
    );
    assert_eq!(r.matched[1].invoices[0].row, 1);
    assert_eq!(r.matched[1].payments[0].row, 0);
    assert_eq!(r.matched[1].totals.difference.to_string(), "-0.01");
    assert_eq!(r.matched[2].invoices[0].row, 2);
    assert_eq!(invoices.rows()[2].end_line(), 5);
    assert_eq!(invoices.rows()[2].cells()[0], "-0.00");
    assert_eq!(outcomes(&r.exceptions), [("1", Outcome::Difference)]);
    assert_eq!(amounts(r.totals), ["1.10", "1.13", "-0.03"]);
    assert_eq!(
        reconcile(&invoices, &payments, "0").unwrap().matched.len(),
        2
    );
}

#[test]
fn header_only_inputs_are_empty_not_synthetic_zero_rows() {
    let empty = read_fixture(b"invoice_id,amount\n");
    let r = reconcile(&empty, &empty, "0").unwrap();
    assert!(r.matched.is_empty() && r.exceptions.is_empty());
    assert_eq!(amounts(r.totals), ["0.00"; 3]);
    let data = read_fixture(b"invoice_id,amount\nA,0");
    let r = reconcile(&empty, &data, "1").unwrap();
    assert_eq!(outcomes(&r.exceptions), [("A", Outcome::OrphanPayment)]);
    assert!(r.exceptions[0].invoices.is_empty());
}
