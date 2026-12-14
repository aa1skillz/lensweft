use lensweft_reconciliation::{reconcile, Outcome};

#[test]
fn selects_only_exceptions_once_and_counts_original_rows_not_pairs() {
    let (invoices, payments) = lensweft_runtime::csv::invoice_sample().unwrap();
    let report = reconcile(&invoices, &payments, "0.01").unwrap();
    let mut seen = Vec::new();
    let duplicates = report
        .exception_summary(|outcome| {
            seen.push(outcome);
            matches!(
                outcome,
                Outcome::DuplicateInvoice | Outcome::DuplicatePayment | Outcome::DuplicateBoth
            )
        })
        .unwrap();
    assert_eq!(
        seen,
        [
            Outcome::Difference,
            Outcome::DuplicateInvoice,
            Outcome::DuplicatePayment,
            Outcome::MissingPayment,
            Outcome::OrphanPayment,
        ]
    );
    assert_eq!(duplicates.groups, 2);
    assert_eq!(duplicates.invoice_rows, 3);
    assert_eq!(duplicates.payment_rows, 3);
    assert_eq!(duplicates.totals.invoices.to_string(), "131.00");
    assert_eq!(duplicates.totals.payments.to_string(), "140.00");
    assert_eq!(duplicates.totals.difference.to_string(), "-9.00");

    let all = report.exception_summary(|_| true).unwrap();
    assert_eq!((all.groups, all.invoice_rows, all.payment_rows), (5, 5, 5));
    assert_eq!(all.totals, report.exception_totals);
    assert_eq!(report.totals.difference.to_string(), "-28.97");
    let empty = report
        .exception_summary(|outcome| outcome == Outcome::Matched)
        .unwrap();
    assert_eq!(
        (empty.groups, empty.invoice_rows, empty.payment_rows),
        (0, 0, 0)
    );
    for value in [
        empty.totals.invoices,
        empty.totals.payments,
        empty.totals.difference,
    ] {
        assert_eq!(value.to_string(), "0.00");
    }
}

#[cfg(any(target_os = "linux", windows))]
mod support;

#[cfg(any(target_os = "linux", windows))]
#[test]
fn filtered_overflow_rejects_only_the_summary_not_the_complete_report() {
    use lensweft_reconciliation::Error;
    use support::read_fixture;
    const MAX: &str = "792281625142643375935439503.35";

    // C offsets the excess cent only when its group remains included.
    let invoices =
        read_fixture(format!("invoice_id,amount\nA,{MAX}\nB,0.01\nC,-0.01\n").as_bytes());
    let payments = read_fixture(b"invoice_id,amount\nC,0.00\n");
    let report = reconcile(&invoices, &payments, "0").unwrap();
    assert_eq!(
        report.exception_summary(|o| o == Outcome::MissingPayment),
        Err(Error::Overflow)
    );
    let all = report.exception_summary(|_| true).unwrap();
    assert_eq!(all.totals.difference.to_string(), MAX);

    // Both selected side totals still fit, but subtracting -0.01 would round.
    let invoices =
        read_fixture(format!("invoice_id,amount\nA,{MAX}\nB,0.00\nC,-0.01\n").as_bytes());
    let payments = read_fixture(b"invoice_id,amount\nA,0\nB,-0.01\n");
    let report = reconcile(&invoices, &payments, "0").unwrap();
    assert_eq!(
        report.exception_summary(|o| o == Outcome::Difference),
        Err(Error::Overflow)
    );
    assert_eq!(report.totals.difference.to_string(), MAX);
}
