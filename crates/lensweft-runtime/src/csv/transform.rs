//! Bounded, in-memory column mapping and filtering on an already admitted
//! Text snapshot. A filtered view is deliberately *not* a DataTable: passing
//! it as a complete input could hide duplicate keys from reconciliation.
use super::{Column, DataTable, ReadError, MAX_BYTES};
use std::collections::{BTreeMap, BTreeSet};

/// One source column may appear once, at any position under a new name.
#[derive(Clone, Copy)]
pub struct Mapping<'a> {
    pub source: &'a str,
    pub target: &'a str,
}

/// Exact, case-sensitive Text, including empty strings and whitespace.
/// These are not locale, wildcard, formula or regular-expression operations.
#[derive(Clone, Copy)]
pub enum Test<'a> {
    Equal(&'a str),
    NotEqual(&'a str),
    StartsWith(&'a str),
}

impl Test<'_> {
    fn matches(self, value: &str) -> bool {
        match self {
            Self::Equal(text) => value == text,
            Self::NotEqual(text) => value != text,
            Self::StartsWith(text) => value.starts_with(text),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Filter<'a> {
    pub source: &'a str,
    pub test: Test<'a>,
}

/// Indices are zero-based in the source schema, mapping or filter list.
/// No cell value, header or user-supplied filter text enters diagnostics.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NoColumns,
    TooLarge,
    AmbiguousSchema(usize),
    UnknownMappingSource(usize),
    DuplicateMappingSource(usize),
    BlankTarget(usize),
    DuplicateTarget(usize),
    UnknownFilterSource(usize),
    Interrupted(ReadError),
}

impl From<ReadError> for Error {
    fn from(error: ReadError) -> Self {
        Self::Interrupted(error)
    }
}

pub struct MappedColumn<'a> {
    pub source_index: usize,
    pub output: Column<'a>,
}

pub struct SelectedRow<'a> {
    pub source_index: usize,
    pub end_line: usize,
    cells: Vec<&'a str>,
}

impl<'a> SelectedRow<'a> {
    pub fn cells(&self) -> &[&'a str] {
        &self.cells
    }
}

/// Only the projected cells are retained. Positions refer to the original
/// immutable input, never to an intermediate sorted or filtered result.
pub struct Selection<'a> {
    columns: Vec<MappedColumn<'a>>,
    rows: Vec<SelectedRow<'a>>,
}

impl<'a> Selection<'a> {
    pub fn columns(&self) -> &[MappedColumn<'a>] {
        &self.columns
    }

    pub fn rows(&self) -> &[SelectedRow<'a>] {
        &self.rows
    }
}

/// Cap the per-row work even for many predicates against a single column.
pub const MAX_FILTERS: usize = 32;

/// Project in mapping order and retain source rows satisfying every filter.
/// Predicates resolve against the input, even for columns omitted from output.
/// The mapping and filter strings together must fit MAX_BYTES UTF-8 bytes.
///
/// Trusted callers supply a cooperative check for their existing deadline,
/// Stop and revocation. A successful selection does not authorize display,
/// export or publication. This is not an action dispatcher.
pub fn select<'a>(
    table: &'a DataTable,
    mappings: &[Mapping<'a>],
    filters: &[Filter<'_>],
    mut check: impl FnMut() -> Result<(), ReadError>,
) -> Result<Selection<'a>, Error> {
    check()?;
    if mappings.is_empty() {
        return Err(Error::NoColumns);
    }
    if mappings.len() > MAX_BYTES || filters.len() > MAX_FILTERS {
        return Err(Error::TooLarge);
    }
    let mut remaining = MAX_BYTES;
    let mut charge = |text: &str| {
        remaining = remaining.checked_sub(text.len()).ok_or(Error::TooLarge)?;
        Ok::<(), Error>(())
    };

    // Display redaction can collapse distinct headers to one placeholder.
    // Never silently resolve an ambiguous name to the first or last column.
    let mut schema = BTreeMap::new();
    for column in table.columns() {
        check()?;
        let index = column.index;
        if schema.insert(column.name, column).is_some() {
            return Err(Error::AmbiguousSchema(index));
        }
    }
    let mut sources = BTreeSet::new();
    let mut targets = BTreeSet::new();
    let mut columns = Vec::new();
    for (index, mapping) in mappings.iter().enumerate() {
        check()?;
        charge(mapping.source)?;
        charge(mapping.target)?;
        let source = schema
            .get(mapping.source)
            .ok_or(Error::UnknownMappingSource(index))?;
        if !sources.insert(source.index) {
            return Err(Error::DuplicateMappingSource(index));
        }
        if mapping.target.trim().is_empty() {
            return Err(Error::BlankTarget(index));
        }
        if !targets.insert(mapping.target) {
            return Err(Error::DuplicateTarget(index));
        }
        columns.push(MappedColumn {
            source_index: source.index,
            output: Column {
                index,
                name: mapping.target,
                ty: source.ty,
                nullable: source.nullable,
            },
        });
    }
    let mut predicates = Vec::new();
    for (index, filter) in filters.iter().enumerate() {
        check()?;
        charge(filter.source)?;
        let (Test::Equal(text) | Test::NotEqual(text) | Test::StartsWith(text)) = filter.test;
        charge(text)?;
        let source = schema
            .get(filter.source)
            .ok_or(Error::UnknownFilterSource(index))?;
        predicates.push((source.index, filter.test));
    }

    let mut rows = Vec::new();
    for (source_index, record) in table.rows().iter().enumerate() {
        check()?;
        if predicates
            .iter()
            .all(|&(index, test)| test.matches(&record.cells()[index]))
        {
            let mut cells = Vec::with_capacity(columns.len());
            for (batch, chunk) in columns.chunks(64).enumerate() {
                // The row check covers the first batch, even on narrow rows.
                if batch != 0 {
                    check()?;
                }
                cells.extend(
                    chunk
                        .iter()
                        .map(|column| record.cells()[column.source_index].as_str()),
                );
            }
            rows.push(SelectedRow {
                source_index,
                end_line: record.end_line(),
                cells,
            });
        }
    }
    check()?;
    Ok(Selection { columns, rows })
}

#[cfg(test)]
mod tests;
