//! Sort: whole rows in the order of exact text keys.
use super::{like, position, Failure};
use crate::csv::{DataTable, Row};
use lensweft_editor::workflow::column_identity::SortDirection;
use std::cmp::Ordering;

/// Stable: rows with equal keys keep the source order in both directions.
pub(super) fn sort(
    table: &DataTable,
    keys: &[(String, SortDirection)],
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<DataTable, Failure> {
    let keys = keys
        .iter()
        .map(|(name, direction)| Ok((position(table, name)?, *direction)))
        .collect::<Result<Vec<_>, Failure>>()?;
    let rows = merge_sort(table.rows.iter().collect(), check, |a: &&Row, b: &&Row| {
        keys.iter()
            .map(|&(i, direction)| {
                let order = a.cells[i].cmp(&b.cells[i]);
                match direction {
                    SortDirection::Asc => order,
                    SortDirection::Desc => order.reverse(),
                }
            })
            .find(|order| order.is_ne())
            .unwrap_or(Ordering::Equal)
    })?;
    Ok(like(table, rows.into_iter().cloned().collect()))
}

/// Rows sorted or merged between two checks.
const SORT_RUN: usize = 1024;

/// A stable sort that Stop can end: short sorted runs, then merged in pairs.
pub(super) fn merge_sort<T: Copy>(
    mut rows: Vec<T>,
    check: &dyn Fn() -> Result<(), Failure>,
    order: impl Fn(&T, &T) -> Ordering,
) -> Result<Vec<T>, Failure> {
    for run in rows.chunks_mut(SORT_RUN) {
        check()?;
        run.sort_by(&order);
    }
    let mut merged = Vec::with_capacity(rows.len());
    let mut width = SORT_RUN;
    while width < rows.len() {
        merged.clear();
        for pair in rows.chunks(2 * width) {
            let (mut left, mut right) = pair.split_at(width.min(pair.len()));
            while let (Some(a), Some(b)) = (left.first(), right.first()) {
                if merged.len() % SORT_RUN == 0 {
                    check()?;
                }
                // The left row came first, so it wins when both are equal.
                if order(a, b).is_le() {
                    merged.push(*a);
                    left = &left[1..];
                } else {
                    merged.push(*b);
                    right = &right[1..];
                }
            }
            merged.extend_from_slice(left);
            merged.extend_from_slice(right);
        }
        std::mem::swap(&mut rows, &mut merged);
        width *= 2;
    }
    check()?;
    Ok(rows)
}
