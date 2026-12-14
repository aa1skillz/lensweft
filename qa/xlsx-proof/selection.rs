//! Exact selection within the *verified synthetic* Ledger set. This profile
//! has one visible sheet per member, two columns and at most eight data rows.
//! Selection describes a request. It neither grants access nor opens a path.
use super::snapshot::{Reject, Request, Source};
use std::cmp::Ordering;

fn last_row(span: &str) -> Result<u32, Reject> {
    // Never trim, fold case, evaluate a reference, or accept an alternate
    // notation. A1:B10 is outside this profile; A1:B04 is ambiguous.
    let suffix = span.strip_prefix("A1:B").ok_or(Reject::InvalidRange)?;
    if suffix.is_empty()
        || suffix.starts_with('0')
        || suffix.len() > 7
        || !suffix.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(Reject::InvalidRange);
    }
    suffix.parse().map_err(|_| Reject::InvalidRange)
}

// The entire ordered rectangle, including the header, is mandatory. There
// is no "best effort" truncation and no fall back to the active sheet.
pub(super) fn select<'a>(
    member: &str,
    sheet: &'a str,
    range: Option<&'a str>,
) -> Result<Request<'a>, Reject> {
    if !(1..=32).contains(&member.len()) {
        return Err(Reject::Workbook);
    }
    let mut records = include_str!("oracle.tsv").lines().filter(|line| {
        line.split_once('\t')
            .is_some_and(|(name, _)| name == member)
    });
    let record = records.next().ok_or(Reject::Workbook)?;
    if records.next().is_some() {
        return Err(Reject::Workbook);
    }
    let mut fields = record.split('\t');
    let (Some(member), Some(digest), Some(_), Some(approved_sheet), Some(extent), Some(key), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return Err(Reject::Package);
    };
    if sheet != approved_sheet || sheet != "Ledger" {
        return Err(Reject::Sheet);
    }
    let end = last_row(extent).map_err(|_| Reject::Package)?;
    if !(2..=9).contains(&end) {
        return Err(Reject::Package);
    }
    if let Some(span) = range {
        match last_row(span)?.cmp(&end) {
            Ordering::Less => return Err(Reject::PartialRange),
            Ordering::Greater => return Err(Reject::OutsideRange),
            Ordering::Equal => {}
        }
    }
    let payment = match key {
        "A" => false,
        "B" => true,
        _ => return Err(Reject::Package),
    };
    Ok(Request {
        source: Source { member, digest },
        sheet,
        range,
        rows: end - 1,
        payment,
    })
}

// Recheck at the lower boundary as well. A stale caller-supplied row count,
// column order or digest cannot turn a subset into a "complete" ledger.
pub(super) fn revalidate(request: Request<'_>) -> Result<(), Reject> {
    let expected = select(request.source.member, request.sheet, request.range)?;
    if request.source != expected.source {
        return Err(Reject::Stale);
    }
    if (request.rows, request.payment) != (expected.rows, expected.payment) {
        return Err(Reject::Shape);
    }
    Ok(())
}

#[test]
fn rejects_ambiguous_partial_and_oversized_selections() {
    let name = "b02-normal-invoices";
    let sheet = "Ledger";
    for unknown in [
        "",
        "../b02-normal-invoices",
        "b02-normal-invoices.xlsx",
        "B02-normal-invoices",
        "reject-formula",
    ] {
        assert_eq!(select(unknown, sheet, None).err(), Some(Reject::Workbook));
    }
    for unknown in [
        "",
        "Sheet1",
        "ledger",
        "Ledger ",
        "Ledger!A1:B4",
        "Ledger\0",
    ] {
        assert_eq!(select(name, unknown, None).err(), Some(Reject::Sheet));
    }
    for invalid in [
        "",
        "A1",
        "a1:b4",
        "A1:B04",
        "A1:B0",
        "A1:B4 ",
        "A1:B４",
        "B4:A1",
        "A2:B4",
        "A1:C4",
        "Ledger!A1:B4",
        "A1:B2,A4:B4",
        "$A$1:$B$4",
        "A1:B4294967295",
    ] {
        assert_eq!(
            select(name, sheet, Some(invalid)).err(),
            Some(Reject::InvalidRange)
        );
    }
    for partial in ["A1:B1", "A1:B2", "A1:B3"] {
        assert_eq!(
            select(name, sheet, Some(partial)).err(),
            Some(Reject::PartialRange)
        );
    }
    for outside in ["A1:B5", "A1:B10", "A1:B1048576"] {
        assert_eq!(
            select(name, sheet, Some(outside)).err(),
            Some(Reject::OutsideRange)
        );
    }
    let whole = select(name, sheet, None).unwrap();
    assert_eq!((whole.rows, whole.payment, whole.range), (3, false, None));
    let selected = select(name, sheet, Some("A1:B4")).unwrap();
    assert_eq!(
        revalidate(Request {
            rows: 2,
            ..selected
        }),
        Err(Reject::Shape)
    );
    assert_eq!(
        revalidate(Request {
            payment: true,
            ..selected
        }),
        Err(Reject::Shape)
    );
    assert_eq!(
        revalidate(Request {
            source: Source {
                digest: "wrong",
                ..selected.source
            },
            ..selected
        }),
        Err(Reject::Stale)
    );
}
