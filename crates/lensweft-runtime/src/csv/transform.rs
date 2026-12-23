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
    /// A nonempty literal substring. Whitespace is not trimmed.
    Contains(&'a str),
}

impl Test<'_> {
    pub(crate) fn matches(self, value: &str) -> bool {
        match self {
            Self::Equal(text) => value == text,
            Self::NotEqual(text) => value != text,
            Self::StartsWith(text) => value.starts_with(text),
            Self::Contains(text) => value.contains(text),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Filter<'a> {
    pub source: &'a str,
    pub test: Test<'a>,
}

/// One in-memory, exact Text membership clause on an admitted source column.
/// An empty clause is invalid; the empty string is a valid member. Duplicate
/// members do not duplicate a row. This does not grant access to any column.
#[derive(Clone, Copy)]
pub struct ExactMembership<'a> {
    source: &'a str,
    literals: &'a [&'a str],
}

impl<'a> ExactMembership<'a> {
    /// Build a descriptor, not a validation result or authorization.
    /// Selection still checks the column and the combined literal budget.
    pub fn new(source: &'a str, literals: &'a [&'a str]) -> Option<Self> {
        (1..=MAX_FILTERS)
            .contains(&literals.len())
            .then_some(Self { source, literals })
    }
}

/// Each candidate pair spends two comparisons from the shared filter budget.
pub const MAX_EXACT_PAIRS: usize = MAX_FILTERS / 2;

/// A bounded alternative set of two-column exact Text tuples on one already
/// admitted snapshot. Both fields must match the same tuple; values from
/// different tuples cannot be combined. This descriptor is not an authority.
#[derive(Clone, Copy)]
pub struct ExactPairMembership<'a> {
    first: &'a str,
    second: &'a str,
    pairs: &'a [(&'a str, &'a str)],
}

impl<'a> ExactPairMembership<'a> {
    /// Reject empty/oversized sets and repeated column names. Empty cell text
    /// is allowed as a member; it is not interpreted as null or a wildcard.
    pub fn new(first: &'a str, second: &'a str, pairs: &'a [(&'a str, &'a str)]) -> Option<Self> {
        (first != second && (1..=MAX_EXACT_PAIRS).contains(&pairs.len())).then_some(Self {
            first,
            second,
            pairs,
        })
    }
}

#[derive(Clone, Copy)]
enum Extension<'a> {
    Membership(ExactMembership<'a>),
    Pairs(ExactPairMembership<'a>),
}

impl Extension<'_> {
    fn comparisons(self) -> usize {
        match self {
            Self::Membership(clause) => clause.literals.len(),
            Self::Pairs(clause) => 2 * clause.pairs.len(),
        }
    }
}

struct ResolvedPairs<'a> {
    first: usize,
    second: usize,
    pairs: &'a [(&'a str, &'a str)],
}

impl ResolvedPairs<'_> {
    fn matches(&self, cells: &[String]) -> bool {
        self.pairs
            .contains(&(cells[self.first].as_str(), cells[self.second].as_str()))
    }
}

#[derive(Clone, Copy)]
enum Predicate<'a> {
    Single(Test<'a>),
    Membership(&'a [&'a str]),
}

impl Predicate<'_> {
    fn matches(self, value: &str) -> bool {
        match self {
            Self::Single(test) => test.matches(value),
            Self::Membership(literals) => literals.contains(&value),
        }
    }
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
    EmptyContainsOperand(usize),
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
/// Each literal in an exact membership clause counts toward this same limit.
pub const MAX_FILTERS: usize = 32;

/// A conclusion about the validated literal filters, not the input rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanOutcome {
    /// An exact equality contradicts another predicate on the same column.
    ProvenEmpty,
    /// No such contradiction was proved. This does not imply any match.
    NotProvenEmpty,
}

struct Plan<'a, 'filter> {
    columns: Vec<MappedColumn<'a>>,
    predicates: Vec<(usize, Predicate<'filter>)>,
    pairs: Option<ResolvedPairs<'filter>>,
    outcome: PlanOutcome,
}

// An admitted Equal fixes that column's only possible Text value. Comparing
// every operator to that one literal also detects two conflicting Equal terms.
// Absence of this proof makes no assertion about other predicate combinations.
fn literal_outcome(predicates: &[(usize, Predicate<'_>)]) -> PlanOutcome {
    let exact: BTreeMap<_, _> = predicates
        .iter()
        .filter_map(|&(column, test)| match test {
            Predicate::Single(Test::Equal(value)) => Some((column, value)),
            _ => None,
        })
        .collect();
    if predicates
        .iter()
        .any(|(column, test)| exact.get(column).is_some_and(|value| !test.matches(value)))
    {
        PlanOutcome::ProvenEmpty
    } else {
        PlanOutcome::NotProvenEmpty
    }
}

/// Check that an already admitted table's schema can resolve every mapping
/// and filter. This does not visit rows or return any
/// schema, cells, plan handle or authorization.
///
/// Like selection, this requires the caller's current source authority and
/// original Stop/cancellation/deadline checks. A final check can veto a
/// pending schema or descriptor diagnostic as well as success. Selection
/// must still recheck its own request; validation cannot authorize it.
pub fn validate_plan(
    table: &DataTable,
    mappings: &[Mapping<'_>],
    filters: &[Filter<'_>],
    check: impl FnMut() -> Result<(), ReadError>,
) -> Result<(), Error> {
    inspect_plan(table, mappings, filters, check).map(|_| ())
}

/// Validate every descriptor and report whether its literal conjunction
/// proves that no row could match. Never inspect cells, count matches or
/// return a plan or source data. A known contradiction does not excuse
/// an invalid descriptor, and a live caller check can veto this conclusion.
pub fn inspect_plan(
    table: &DataTable,
    mappings: &[Mapping<'_>],
    filters: &[Filter<'_>],
    mut check: impl FnMut() -> Result<(), ReadError>,
) -> Result<PlanOutcome, Error> {
    let pending = prepare(table, mappings, filters, None, &mut check).map(|plan| plan.outcome);
    if matches!(&pending, Err(Error::Interrupted(_))) {
        return pending;
    }
    check()?;
    pending
}

fn prepare<'a, 'filter>(
    table: &DataTable,
    mappings: &[Mapping<'a>],
    filters: &[Filter<'filter>],
    extension: Option<Extension<'filter>>,
    check: &mut impl FnMut() -> Result<(), ReadError>,
) -> Result<Plan<'a, 'filter>, Error> {
    check()?;
    if mappings.is_empty() {
        return Err(Error::NoColumns);
    }
    let comparisons = filters
        .len()
        .saturating_add(extension.map_or(0, Extension::comparisons));
    if mappings.len() > MAX_BYTES || comparisons > MAX_FILTERS {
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
    let ordinary = filters
        .iter()
        .map(|filter| (filter.source, Predicate::Single(filter.test)));
    let membership = match extension {
        Some(Extension::Membership(clause)) => {
            Some((clause.source, Predicate::Membership(clause.literals)))
        }
        _ => None,
    };
    let mut predicates = Vec::new();
    for (index, (source_name, predicate)) in ordinary.chain(membership).enumerate() {
        check()?;
        charge(source_name)?;
        match predicate {
            Predicate::Single(
                Test::Equal(text)
                | Test::NotEqual(text)
                | Test::StartsWith(text)
                | Test::Contains(text),
            ) => charge(text)?,
            Predicate::Membership(literals) => {
                for literal in literals {
                    charge(literal)?;
                }
            }
        }
        let source = schema
            .get(source_name)
            .ok_or(Error::UnknownFilterSource(index))?;
        if matches!(predicate, Predicate::Single(Test::Contains(""))) {
            return Err(Error::EmptyContainsOperand(index));
        }
        predicates.push((source.index, predicate));
    }

    let pairs = if let Some(Extension::Pairs(clause)) = extension {
        check()?;
        charge(clause.first)?;
        charge(clause.second)?;
        for &(first, second) in clause.pairs {
            charge(first)?;
            charge(second)?;
        }
        let first = schema
            .get(clause.first)
            .ok_or(Error::UnknownFilterSource(filters.len()))?
            .index;
        let second = schema
            .get(clause.second)
            .ok_or(Error::UnknownFilterSource(filters.len() + 1))?
            .index;
        Some(ResolvedPairs {
            first,
            second,
            pairs: clause.pairs,
        })
    } else {
        None
    };
    let outcome = literal_outcome(&predicates);
    Ok(Plan {
        columns,
        predicates,
        pairs,
        outcome,
    })
}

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
    check: impl FnMut() -> Result<(), ReadError>,
) -> Result<Selection<'a>, Error> {
    select_inner(table, mappings, filters, None, check)
}

/// Apply one exact membership clause AND all ordinary filters to an already
/// admitted Text snapshot. Each member uses existing Equal semantics; only
/// original rows and projected cells are returned. An unknown membership
/// source is reported at the filter position after the ordinary filters.
///
/// The caller supplies the same live check as for select. A descriptor or
/// successful result is not permission to display, copy or publish any data.
pub fn select_with_exact_membership<'a>(
    table: &'a DataTable,
    mappings: &[Mapping<'a>],
    filters: &[Filter<'_>],
    membership: ExactMembership<'_>,
    check: impl FnMut() -> Result<(), ReadError>,
) -> Result<Selection<'a>, Error> {
    select_inner(
        table,
        mappings,
        filters,
        Some(Extension::Membership(membership)),
        check,
    )
}

/// Select rows matching an exact pair AND all ordinary filters. Pair components
/// are literal Text, never dates, numbers, joins or cross-column combinations.
/// Unknown pair sources use the filter positions after the ordinary filters,
/// first and second respectively. All descriptors share the original budgets.
///
/// Use the same live Stop, deadline and source authority checks as select.
/// No display, copy or publication right follows from this selection.
pub fn select_with_exact_pairs<'a>(
    table: &'a DataTable,
    mappings: &[Mapping<'a>],
    filters: &[Filter<'_>],
    pairs: ExactPairMembership<'_>,
    check: impl FnMut() -> Result<(), ReadError>,
) -> Result<Selection<'a>, Error> {
    select_inner(
        table,
        mappings,
        filters,
        Some(Extension::Pairs(pairs)),
        check,
    )
}

fn select_inner<'a>(
    table: &'a DataTable,
    mappings: &[Mapping<'a>],
    filters: &[Filter<'_>],
    extension: Option<Extension<'_>>,
    mut check: impl FnMut() -> Result<(), ReadError>,
) -> Result<Selection<'a>, Error> {
    let Plan {
        columns,
        predicates,
        pairs,
        outcome,
    } = match prepare(table, mappings, filters, extension, &mut check) {
        Ok(plan) => plan,
        Err(error @ Error::Interrupted(_)) => return Err(error),
        Err(error) => {
            // Withhold an as-yet undelivered structural diagnostic if the
            // current host check now refuses. No extra check on valid plans.
            check()?;
            return Err(error);
        }
    };
    let mut rows = Vec::new();
    if outcome == PlanOutcome::ProvenEmpty {
        // No cell access. Preserve the per-source-row checks of an ordinary
        // selection with no matches, including the final check before return.
        for _ in 0..table.rows().len() {
            check()?;
        }
        check()?;
        return Ok(Selection { columns, rows });
    }
    for (source_index, record) in table.rows().iter().enumerate() {
        check()?;
        if predicates
            .iter()
            .all(|&(index, test)| test.matches(&record.cells()[index]))
            && pairs.as_ref().is_none_or(|set| set.matches(record.cells()))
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
