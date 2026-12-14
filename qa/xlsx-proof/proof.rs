//! I0 only. No executable, external workbook API or action dispatch.
#![forbid(unsafe_code)]
#[path = "../../crates/lensweft-reconciliation/tests/support/mod.rs"]
mod support;

use calamine::{DataRef, Reader, SheetType, SheetVisible, Xlsx};
use lensweft_reconciliation::{reconcile, Outcome};
use lensweft_runtime::{csv, MAX_BYTES};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use zip::ZipArchive;

const PACK_SHA: &str = "0aa638205b404585e36801883da264d4a36242faa23ababf47fababda29346bf";
const PACK_BYTES: usize = 194813;
const SHEET: &str = "Ledger";

#[derive(Debug, PartialEq)]
enum Reject {
    Limit,
    Package,
    Shape,
    Formula,
    Literal,
}

fn bounded(input: impl Read, limit: usize) -> Result<Vec<u8>, Reject> {
    let mut bytes = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Reject::Package)?;
    if bytes.len() > limit {
        return Err(Reject::Limit);
    }
    Ok(bytes)
}

// The outer digest authenticates the exact compressed streams and relationships
// before *any* ZIP parsing. These budgets alone cannot admit untrusted OOXML.
struct Pack(ZipArchive<Cursor<Vec<u8>>>);

impl Pack {
    fn verified(input: impl Read) -> Result<Self, Reject> {
        let bytes = bounded(input, PACK_BYTES)?;
        if bytes.len() != PACK_BYTES || format!("{:x}", Sha256::digest(&bytes)) != PACK_SHA {
            return Err(Reject::Package);
        }
        Ok(Self(
            ZipArchive::new(Cursor::new(bytes)).map_err(|_| Reject::Package)?,
        ))
    }

    fn ledger(&mut self, name: &str, payment: bool, rows: u32) -> Result<csv::DataTable, Reject> {
        let path = format!("Lensweft-Office/evidence/fx/fixtures/{name}.xlsx");
        let file = self.0.by_name(&path).map_err(|_| Reject::Package)?;
        let bytes = bounded(file, 5500)?;
        let mut archive = ZipArchive::new(Cursor::new(&bytes)).map_err(|_| Reject::Package)?;
        if archive.len() != 10 {
            return Err(Reject::Package);
        }
        let mut remaining = 16384;
        for i in 0..archive.len() {
            let part = archive.by_index(i).map_err(|_| Reject::Package)?;
            remaining -= bounded(part, remaining.min(8192))?.len();
        }

        let mut book = Xlsx::new(Cursor::new(&bytes)).map_err(|_| Reject::Package)?;
        let [sheet] = book.sheets_metadata() else {
            return Err(Reject::Shape);
        };
        if sheet.name != SHEET
            || sheet.visible != SheetVisible::Visible
            || sheet.typ != SheetType::WorkSheet
        {
            return Err(Reject::Shape);
        }
        let mut cells = book
            .worksheet_cells_reader(SHEET)
            .map_err(|_| Reject::Package)?;
        let dim = cells.dimensions();
        if rows > 8 || dim.start != (0, 0) || dim.end != (rows, 1) {
            return Err(Reject::Shape);
        }

        // Preserve physical order and coordinates. No dense allocation from dimensions.
        let mut projection = String::new();
        let header = if payment {
            ["amount", "invoice_id"]
        } else {
            ["invoice_id", "amount"]
        };
        for row in 0..=rows {
            for (col, label) in header.iter().enumerate() {
                let cell = cells
                    .next_cell_with_formula_metadata()
                    .map_err(|_| Reject::Package)?
                    .ok_or(Reject::Shape)?;
                if cell.pos != (row, col as u32) {
                    return Err(Reject::Shape);
                }
                if cell.formula.is_some() {
                    return Err(Reject::Formula);
                }
                let DataRef::SharedString(value) = cell.value else {
                    return Err(Reject::Literal);
                };
                if row == 0 && value != *label {
                    return Err(Reject::Shape);
                }
                // One physical record per row. The pinned vectors need no CSV escaping.
                if value.trim().is_empty() || value.contains([',', '"', '\r', '\n']) {
                    return Err(Reject::Literal);
                }
                if projection.len() + value.len() + 1 > MAX_BYTES {
                    return Err(Reject::Limit);
                }
                projection.push_str(value);
                projection.push(if col == 0 { ',' } else { '\n' });
            }
        }
        if cells
            .next_cell_with_formula_metadata()
            .map_err(|_| Reject::Package)?
            .is_some()
        {
            return Err(Reject::Shape);
        }
        drop(cells);
        // Formula metadata and style IDs use separate streams on the same snapshot.
        // A single default style makes the format invariant explicit for every row.
        let mut styles = book
            .worksheet_cells_reader(SHEET)
            .map_err(|_| Reject::Package)?;
        for i in 0..2 * (rows + 1) {
            let (cell, style) = styles
                .next_cell_with_style_id()
                .map_err(|_| Reject::Package)?
                .ok_or(Reject::Shape)?;
            if cell.get_position() != (i / 2, i % 2) || style != 0 {
                return Err(Reject::Shape);
            }
        }
        if styles
            .next_cell_with_style_id()
            .map_err(|_| Reject::Package)?
            .is_some()
        {
            return Err(Reject::Shape);
        }
        // The existing host grants only this complete synthetic CSV projection.
        Ok(support::read_fixture(projection.as_bytes()))
    }
}

#[test]
fn admission_fails_before_zip() {
    assert_eq!(bounded(&b"abc"[..], 3).unwrap().len(), 3);
    assert!(matches!(Pack::verified(&b""[..]), Err(Reject::Package)));
    assert!(matches!(
        Pack::verified(vec![0; PACK_BYTES].as_slice()),
        Err(Reject::Package)
    ));
    assert!(matches!(
        Pack::verified(vec![0; PACK_BYTES + 1].as_slice()),
        Err(Reject::Limit)
    ));
}

#[test]
#[ignore = "requires verified private synthetic pack on stdin"]
fn dot4() {
    let mut pack = Pack::verified(std::io::stdin().lock()).unwrap();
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
        let invoices = pack
            .ledger(&format!("b02-{case}-invoices"), false, rows)
            .unwrap();
        let payments = pack
            .ledger(&format!("b02-{case}-payments"), true, rows)
            .unwrap();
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
    for (name, error) in [
        ("reject-formula", Reject::Formula),
        ("reject-numeric", Reject::Literal),
        ("reject-missing", Reject::Shape),
        ("reject-late", Reject::Literal),
    ] {
        assert_eq!(pack.ledger(name, false, 3).err(), Some(error));
    }
    assert!(matches!(
        pack.ledger("b02-normal-payments", false, 3),
        Err(Reject::Shape)
    ));
    assert!(matches!(
        pack.ledger("b02-edge-invoices", false, 7),
        Err(Reject::Shape)
    ));
}
