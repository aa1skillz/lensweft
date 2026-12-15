//! Run: cargo run --offline --locked -p lensweft-runtime --example sorted_ledger
//! Inspect both embedded ledgers. No path or workbook input, no payment match.
use lensweft_runtime::csv::{
    invoice_sample,
    ordering::{ordered_rows, Direction, Key},
    transform::{select, Mapping},
};

fn main() -> Result<(), &'static str> {
    let (invoices, payments) = invoice_sample().map_err(|_| "invalid sample")?;
    let columns = [
        Mapping {
            source: "invoice_id",
            target: "Invoice",
        },
        Mapping {
            source: "amount",
            target: "Amount text",
        },
    ];
    let keys = [
        Key {
            alias: "Invoice",
            direction: Direction::Ascending,
        },
        Key {
            alias: "Amount text",
            direction: Direction::Descending,
        },
    ];
    let mut output = String::from("ledger\tinvoice\tamount text\tsource row\tend line\n");
    for (label, sample) in [("invoices", invoices), ("payments", payments)] {
        let view = select(&sample, &columns, &[], || Ok(())).map_err(|_| "invalid selection")?;
        let rows = ordered_rows(&view, &keys, || Ok(())).map_err(|_| "invalid order")?;
        for row in rows {
            use std::fmt::Write;
            writeln!(
                output,
                "{label}\t{}\t{}\t{}\t{}",
                row.cells()[0],
                row.cells()[1],
                row.source_index,
                row.end_line
            )
            .map_err(|_| "cannot format sample")?;
        }
    }
    print!("{output}");
    Ok(())
}
