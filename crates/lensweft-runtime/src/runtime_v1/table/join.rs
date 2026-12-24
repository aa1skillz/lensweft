//! Join: rows of two tables with the same key.
use super::{fits, key, positions, text, Failure};
use crate::csv::{DataTable, Row};
use lensweft_editor::Scalar;
use std::collections::{HashMap, HashSet};

fn keyed<'t>(
    table: &'t DataTable,
    columns: &[usize],
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<HashMap<Vec<&'t str>, usize>, Failure> {
    let mut index = HashMap::new();
    for (at, row) in table.rows.iter().enumerate() {
        check()?;
        if index.insert(key(row, columns), at).is_some() {
            return Err(Failure::DuplicateKey);
        }
    }
    Ok(index)
}

/// Inner, one to one. A key that repeats on either side refuses the step.
/// The second table names each row without a partner by its side and its
/// one-based position in that source.
pub(super) fn join(
    left: &DataTable,
    right: &DataTable,
    left_keys: &[String],
    right_keys: &[String],
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<(DataTable, DataTable), Failure> {
    let left_keys = positions(left, left_keys)?;
    let right_keys = positions(right, right_keys)?;
    let retained: Vec<_> = (0..right.columns.len())
        .filter(|i| !right_keys.contains(i))
        .collect();
    let columns: Vec<_> = left
        .columns
        .iter()
        .chain(retained.iter().map(|&i| &right.columns[i]))
        .cloned()
        .collect();
    if columns.iter().collect::<HashSet<_>>().len() != columns.len() {
        return Err(Failure::ColumnCollision);
    }
    keyed(left, &left_keys, check)?;
    let index = keyed(right, &right_keys, check)?;
    // Find every pair first, so that the size is known before a row is copied.
    let mut used = vec![false; right.rows.len()];
    let mut partners = Vec::with_capacity(left.rows.len());
    let mut size = text(&columns);
    for row in &left.rows {
        check()?;
        let partner = index.get(&key(row, &left_keys)).copied();
        if let Some(partner) = partner {
            used[partner] = true;
            let partner = &right.rows[partner].cells;
            size += text(&*row.cells) + text(retained.iter().map(|&i| &partner[i]));
        }
        partners.push(partner);
    }
    drop(index);
    let pairs = used.iter().filter(|used| **used).count();
    let alone = left.rows.len() + right.rows.len() - 2 * pairs;
    fits(columns.len(), pairs, size)?;
    fits(3, alone, 0)?;
    let mut matched = Vec::with_capacity(pairs);
    let mut unmatched = Vec::with_capacity(alone);
    let lonely = |side: &str, at: usize, row: &Row| Row {
        line: row.line,
        cells: [side.into(), (at + 1).to_string(), "no_match".into()].into(),
    };
    for (at, (row, partner)) in left.rows.iter().zip(partners).enumerate() {
        check()?;
        let Some(partner) = partner else {
            unmatched.push(lonely("left", at, row));
            continue;
        };
        let partner = &right.rows[partner];
        matched.push(Row {
            line: row.line,
            cells: row
                .cells
                .iter()
                .chain(retained.iter().map(|&i| &partner.cells[i]))
                .cloned()
                .collect(),
        });
    }
    for (at, row) in right.rows.iter().enumerate() {
        check()?;
        if !used[at] {
            unmatched.push(lonely("right", at, row));
        }
    }
    let kinds = left
        .kinds
        .iter()
        .copied()
        .chain(retained.iter().map(|&i| right.kinds[i]))
        .collect();
    Ok((
        DataTable {
            columns,
            kinds,
            rows: matched,
        },
        DataTable {
            columns: ["side", "row_id", "reason"].map(str::to_owned).into(),
            kinds: vec![Scalar::Text; 3],
            rows: unmatched,
        },
    ))
}
