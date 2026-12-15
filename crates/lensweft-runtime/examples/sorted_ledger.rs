//! Run: cargo run --offline --locked -p lensweft-runtime --example sorted_ledger
//! Add `-- --invoice-contains <nonempty text>` for a literal substring filter.
//! Add --window <offset> <count> for a zero-based window per sorted ledger (count 1–32).
//! Add --match-invoice-amount <invoice> <amount-text> up to 16 times for exact pairs.
//! Inspect only the embedded ledgers. No path or workbook input or cross-ledger join.
use lensweft_runtime::csv::{
    invoice_sample,
    ordering::{ordered_rows, ordered_window, Direction, Key},
    transform::{
        select, select_with_exact_pairs, Error, ExactPairMembership, Filter, Mapping, Test,
        MAX_EXACT_PAIRS,
    },
};

const USAGE: &str = concat!(
    "usage: sorted_ledger [--invoice-contains <nonempty text>] ",
    "[--match-invoice-amount <invoice> <amount-text>]... [--window <offset> <count>]"
);

fn pair_operand(arg: Option<std::ffi::OsString>) -> Result<String, &'static str> {
    arg.ok_or(USAGE)?
        .into_string()
        .map_err(|_| "invalid invoice/amount pair text")
}

fn window_number(arg: Option<std::ffi::OsString>) -> Result<usize, &'static str> {
    let arg = arg.as_ref().and_then(|arg| arg.to_str()).ok_or(USAGE)?;
    if arg.is_empty() || !arg.bytes().all(|c| c.is_ascii_digit()) {
        return Err(USAGE);
    }
    arg.parse().map_err(|_| "invalid ledger window")
}

fn main() -> Result<(), &'static str> {
    let mut args = std::env::args_os().skip(1);
    let mut operand = None;
    let mut window = None;
    let mut pair_text = Vec::new();
    while let Some(flag) = args.next() {
        if flag == "--invoice-contains" && operand.is_none() {
            operand = Some(
                args.next()
                    .ok_or(USAGE)?
                    .into_string()
                    .map_err(|_| "invalid invoice filter text")?,
            );
        } else if flag == "--match-invoice-amount" {
            if pair_text.len() == MAX_EXACT_PAIRS {
                return Err("too many invoice/amount pairs");
            }
            pair_text.push((pair_operand(args.next())?, pair_operand(args.next())?));
        } else if flag == "--window" && window.is_none() {
            window = Some((window_number(args.next())?, window_number(args.next())?));
        } else {
            return Err(USAGE);
        }
    }
    let invoice_filter = operand.as_deref().map(|text| Filter {
        source: "invoice_id",
        test: Test::Contains(text),
    });
    let pair_literals: Vec<_> = pair_text
        .iter()
        .map(|(first, second)| (first.as_str(), second.as_str()))
        .collect();
    let pair_filter = if pair_literals.is_empty() {
        None
    } else {
        Some(
            ExactPairMembership::new("invoice_id", "amount", &pair_literals)
                .ok_or("invalid invoice/amount selection")?,
        )
    };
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
        let view = match pair_filter {
            Some(pairs) => {
                select_with_exact_pairs(&sample, &columns, invoice_filter.as_slice(), pairs, || {
                    Ok(())
                })
            }
            None => select(&sample, &columns, invoice_filter.as_slice(), || Ok(())),
        }
        .map_err(|error| match error {
            Error::EmptyContainsOperand(_) => "invoice filter must not be empty",
            Error::TooLarge if pair_filter.is_some() => {
                "invoice selection exceeds the byte or comparison budget"
            }
            Error::TooLarge => "invoice filter exceeds the UTF-8 byte budget",
            _ => "invalid selection",
        })?;
        let rows = match window {
            Some((offset, limit)) => ordered_window(&view, &keys, offset, limit, || Ok(())),
            None => ordered_rows(&view, &keys, || Ok(())),
        }
        .map_err(|error| match error {
            lensweft_runtime::csv::ordering::Error::InvalidWindow => "invalid ledger window",
            _ => "invalid order",
        })?;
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
