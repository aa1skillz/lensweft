//! Stable, bounded Text ordering of a projected view, never of hidden source
//! cells. This does not turn a selection into a complete table or authorize
//! display, reconciliation, export or action execution.

use super::transform::{SelectedRow, Selection};
use super::{ReadError, MAX_BYTES};
use std::{cmp::Reverse, collections::BTreeMap};

/// Bound the per-row sort record independently of the CSV byte limit.
pub const MAX_KEYS: usize = 32;

#[derive(Clone, Copy)]
pub enum Direction {
    Ascending,
    Descending,
}

/// A key names a mapped output, not the source header or its position.
#[derive(Clone, Copy)]
pub struct Key<'a> {
    pub alias: &'a str,
    pub direction: Direction,
}

/// Key errors contain only the zero-based position, never the alias or value.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NoKeys,
    TooLarge,
    UnknownAlias(usize),
    DuplicateAlias(usize),
    Interrupted(ReadError),
}

// All records use the same direction at a given key position.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part<'a> {
    Ascending(&'a str),
    Descending(Reverse<&'a str>),
}

/// Borrow the rows in lexicographic key order. Comparisons are literal,
/// case-sensitive Text, with no numeric inference or Unicode normalization.
/// Equal keys retain original row order, including in descending order.
///
/// Keys are validated even for an empty result. Aliases together must fit
/// MAX_BYTES UTF-8 bytes. Supply the trusted caller's existing Stop, deadline
/// and permission checks. Any veto, including at delivery, discards the view.
pub fn ordered_rows<'view, 'data>(
    view: &'view Selection<'data>,
    keys: &[Key<'_>],
    mut check: impl FnMut() -> Result<(), ReadError>,
) -> Result<Vec<&'view SelectedRow<'data>>, Error> {
    let mut poll = || check().map_err(Error::Interrupted);
    poll()?;
    if keys.is_empty() {
        return Err(Error::NoKeys);
    }
    if keys.len() > MAX_KEYS {
        return Err(Error::TooLarge);
    }

    // Selection guarantees distinct aliases. Index only the projected schema.
    let mut schema = BTreeMap::new();
    for (index, column) in view.columns().iter().enumerate() {
        poll()?;
        schema.insert(column.output.name, index);
    }
    let mut remaining = MAX_BYTES;
    let mut positions = Vec::with_capacity(keys.len());
    for (index, key) in keys.iter().enumerate() {
        poll()?;
        remaining = remaining
            .checked_sub(key.alias.len())
            .ok_or(Error::TooLarge)?;
        let &column = schema.get(key.alias).ok_or(Error::UnknownAlias(index))?;
        if positions.iter().any(|&(previous, _)| previous == column) {
            return Err(Error::DuplicateAlias(index));
        }
        positions.push((column, key.direction));
    }

    // Group equal keys in arrival order. Unlike a monolithic sort, each
    // insertion and each returned row has a cooperative cancellation point.
    let mut groups = BTreeMap::new();
    for row in view.rows() {
        poll()?;
        let key: Vec<_> = positions
            .iter()
            .map(|&(column, direction)| match direction {
                Direction::Ascending => Part::Ascending(row.cells()[column]),
                Direction::Descending => Part::Descending(Reverse(row.cells()[column])),
            })
            .collect();
        groups.entry(key).or_insert_with(Vec::new).push(row);
    }
    let mut ordered = Vec::with_capacity(view.rows().len());
    for row in groups.into_values().flatten() {
        poll()?;
        ordered.push(row);
    }
    poll()?;
    Ok(ordered)
}

#[cfg(test)]
mod tests;
