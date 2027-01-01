//! The saved table steps on whole in-memory tables. Rules, keys and column
//! names are resolved once, before any step runs. Version 1 compares cells as
//! exact text: no trimming, case folding, number parsing or locale order. Sort
//! and Filter version 2 say in the step how they compare: see `typed`.
use super::{CompareColumnPlace, CompareColumnProblem, Failure, StepNotes, Value};
use crate::csv::{DataTable, Row};
use crate::limits::{Quantity, MAX_TABLE_CELLS, MAX_TABLE_COLUMNS, MAX_TABLE_TEXT};
use lensweft_editor::workflow::{
    column_identity::{
        saved::{grouping_options, join_options},
        ColumnRef, SortDirection,
    },
    predicate::saved_predicate_rules,
    sort_binding::saved_sort_keys,
    typed_join::{is_compare, is_typed_join, saved_compare, saved_typed_join},
    typed_table::{is_typed_table, saved_typed_table},
};
use lensweft_editor::{CatalogAction, Id, Input, Scalar};
use std::collections::{HashMap, HashSet};

mod alphabet;
mod columns;
pub(crate) mod decimal;
mod filter;
mod group;
mod join;
mod sort;
pub mod suggest;
mod summary;
mod typed;
mod typed_group;
mod typed_join;

use filter::{passes, split, Rule};
pub use summary::{column_summary, ColumnSummary, SUMMARY_BARS, SUMMARY_EXAMPLES};
pub(super) use typed::rules_hold;
use typed::Typed;
pub use typed::{view_order, ViewOrder, ViewOrderError};

/// Names of column identities that the saved step itself does not name, given
/// by the host that issued the identities. A name is never guessed from a
/// position or from another step.
pub type Columns = [(ColumnRef, String)];

pub(super) type ColumnRefusal<'a> = (
    &'a str,
    Option<(&'a Id, CompareColumnProblem, CompareColumnPlace)>,
);

enum Kind {
    Filter(Vec<Rule>),
    Validate(Vec<Rule>),
    Sort(Vec<(String, SortDirection)>),
    Group {
        keys: Vec<String>,
        count: String,
    },
    Deduplicate(Vec<String>),
    Join {
        left: Vec<String>,
        right: Vec<String>,
    },
    Typed(Typed),
    TypedJoin(typed_join::Join),
    Compare(Box<typed_join::compare::Compare>),
}

pub(super) struct TableOperation<'a> {
    kind: Kind,
    sources: Vec<&'a Id>,
    outputs: Vec<&'a Id>,
}

/// Exactly one name per identity, saved with it or given by the host. Two
/// different names for one identity are an error. Another step is never asked:
/// each step reads the column that its own name says.
pub(super) fn caption(columns: &Columns, key: &ColumnRef) -> Result<String, Failure> {
    let given = columns.iter().filter(|(id, _)| id.same_identity(key));
    let mut found = key
        .saved_name()
        .into_iter()
        .chain(given.map(|(_, name)| name.as_str()));
    let name = found.next().ok_or(Failure::UnknownColumn)?;
    if found.any(|other| other != name) {
        return Err(Failure::UnknownColumn);
    }
    Ok(name.to_owned())
}

impl<'a> TableOperation<'a> {
    pub(super) fn admit(
        (id, version): (&str, u32),
        node: &'a CatalogAction,
        columns: &Columns,
    ) -> Result<Self, Failure> {
        let bindings = node.bindings();
        let source = |key: &str| match bindings.inputs.get(key) {
            Some(Input::Variable(id)) => Ok(id),
            _ => Err(Failure::InvalidBinding),
        };
        let output = |key: &str| bindings.outputs.get(key).ok_or(Failure::InvalidBinding);
        let names = |keys: &[ColumnRef]| {
            keys.iter()
                .map(|key| caption(columns, key))
                .collect::<Result<Vec<_>, _>>()
        };
        let rules = |field: &str| {
            let Some(Input::Json(literal)) = bindings.inputs.get(field) else {
                return Err(Failure::InvalidBinding);
            };
            saved_predicate_rules(literal, source("table")?)
                .ok_or(Failure::InvalidBinding)?
                .into_iter()
                .map(|(column, operator, text)| {
                    Ok(Rule {
                        column: caption(columns, &column)?,
                        operator,
                        text,
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let grouping = || grouping_options(node).ok_or(Failure::InvalidBinding);
        let (kind, sources, outputs) = match id {
            id if is_typed_table(id, version) => {
                let config = saved_typed_table(node).ok_or(Failure::InvalidBinding)?;
                let step = Typed::admit(config, columns)?;
                let output = match step.lookup() {
                    Some(_) => &["value"][..],
                    None => &["table"][..],
                };
                (Kind::Typed(step), &["table"][..], output)
            }
            id if is_compare(id, version) => {
                let step = saved_compare(node).ok_or(Failure::InvalidBinding)?;
                let left = source("left")?;
                let right = source("right")?;
                if left == right || [left, right].contains(&output("table")?) {
                    return Err(Failure::InvalidBinding);
                }
                (
                    Kind::Compare(Box::new(typed_join::compare::Compare::admit(
                        step, columns,
                    )?)),
                    &["left", "right"][..],
                    &["table"][..],
                )
            }
            id if is_typed_join(id, version) => {
                let step = saved_typed_join(node).ok_or(Failure::InvalidBinding)?;
                (
                    Kind::TypedJoin(typed_join::Join::admit(step, columns)?),
                    &["left", "right"][..],
                    &["table", "unmatched"][..],
                )
            }
            "data.filter" => (
                Kind::Filter(rules("condition")?),
                &["table"][..],
                &["table"][..],
            ),
            "data.validate" => (
                Kind::Validate(rules("schema")?),
                &["table"][..],
                &["valid", "errors"][..],
            ),
            "data.sort" => {
                let keys = saved_sort_keys(node)
                    .ok_or(Failure::InvalidBinding)?
                    .into_iter()
                    .map(|key| Ok((caption(columns, &key.column)?, key.direction)))
                    .collect::<Result<_, Failure>>()?;
                (Kind::Sort(keys), &["table"][..], &["table"][..])
            }
            "data.group" => {
                let (keys, count) = grouping()?;
                let keys = names(&keys)?;
                let count = count.ok_or(Failure::InvalidBinding)?;
                (Kind::Group { keys, count }, &["table"][..], &["table"][..])
            }
            "data.deduplicate" => (
                Kind::Deduplicate(names(&grouping()?.0)?),
                &["table"][..],
                &["table", "duplicates"][..],
            ),
            "data.join" => {
                let options = join_options(node).ok_or(Failure::InvalidBinding)?;
                let (left, right): (Vec<_>, Vec<_>) = options
                    .paired_keys()
                    .map(|(a, b)| (a.clone(), b.clone()))
                    .unzip();
                (
                    Kind::Join {
                        left: names(&left)?,
                        right: names(&right)?,
                    },
                    &["left", "right"][..],
                    &["table", "unmatched"][..],
                )
            }
            _ => return Err(Failure::UnsupportedAction),
        };
        Ok(Self {
            kind,
            sources: sources
                .iter()
                .map(|k| source(k))
                .collect::<Result<_, _>>()?,
            outputs: outputs
                .iter()
                .map(|k| output(k))
                .collect::<Result<_, _>>()?,
        })
    }

    pub(super) fn sources(&self) -> impl Iterator<Item = &'a Id> + '_ {
        self.sources.iter().copied()
    }

    /// Variables that give values to the rules of this step.
    pub(super) fn rule_variables(&self) -> Vec<(&Id, Scalar)> {
        match &self.kind {
            Kind::Typed(step) => step.variables(),
            _ => Vec::new(),
        }
    }

    pub(super) fn outputs(&self) -> impl Iterator<Item = (&'a Id, Scalar)> + '_ {
        let kind = if self.gives_table() {
            Scalar::DataTable
        } else {
            Scalar::Text
        };
        self.outputs.iter().map(move |id| (*id, kind))
    }

    /// Whether it gives tables, or else one text.
    pub(super) fn gives_table(&self) -> bool {
        !matches!(&self.kind, Kind::Typed(step) if step.lookup().is_some())
    }

    /// The first column this step could not use. The name comes from the
    /// workflow. Compare also identifies the table and the reason.
    pub(super) fn missing_column(&self, values: &HashMap<Id, Value>) -> Option<ColumnRefusal<'_>> {
        let table = |source: usize| match values.get(self.sources[source]) {
            Some(Value::Table(table)) => Some(table),
            _ => None,
        };
        let absent = |source: usize, name: &&str| {
            table(source).is_some_and(|table| position(table, name).is_err())
        };
        let (left, right): (Vec<&str>, Vec<&str>) = match &self.kind {
            Kind::Typed(step) => return step.missing_column(table(0)?).map(|name| (name, None)),
            Kind::Compare(step) => {
                return step
                    .missing_column([table(0), table(1)])
                    .map(|(name, place, problem)| {
                        (
                            name,
                            Some((self.sources[place.side as usize], problem, place)),
                        )
                    });
            }
            Kind::TypedJoin(step) => {
                return step
                    .missing_column(table(0), table(1))
                    .map(|name| (name, None));
            }
            Kind::Filter(rules) | Kind::Validate(rules) => (
                rules.iter().map(|rule| rule.column.as_str()).collect(),
                vec![],
            ),
            Kind::Sort(keys) => (keys.iter().map(|(name, _)| name.as_str()).collect(), vec![]),
            Kind::Group { keys, .. } | Kind::Deduplicate(keys) => {
                (keys.iter().map(String::as_str).collect(), vec![])
            }
            Kind::Join { left, right } => (
                left.iter().map(String::as_str).collect(),
                right.iter().map(String::as_str).collect(),
            ),
        };
        let missing = left.into_iter().find(|name| absent(0, name));
        missing
            .or_else(|| right.into_iter().find(|name| absent(1, name)))
            .map(|name| (name, None))
    }

    pub(super) fn evaluate(
        &self,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
        notes: &mut StepNotes,
        check: impl Fn() -> Result<(), Failure>,
    ) -> Result<(Vec<Value>, usize), Failure> {
        check()?;
        let table = |index: usize| match values.get(self.sources[index]) {
            Some(Value::Table(table)) => Ok(table),
            _ => Err(Failure::MissingValue),
        };
        let source = table(0)?;
        let tables = match &self.kind {
            Kind::Typed(step) => {
                let given = |id: &Id| values.get(id).or_else(|| host.get(id));
                if let Some(lookup) = step.lookup() {
                    let text = step.look_up(lookup, source, given, notes, &check)?;
                    let bytes = text.len();
                    return Ok((vec![Value::Text(text)], bytes));
                }
                vec![step.evaluate(source, given, notes, &check)?]
            }
            Kind::Compare(step) => vec![step.evaluate([source, table(1)?], notes, &check)?],
            Kind::TypedJoin(step) => {
                let joined = step.evaluate(source, table(1)?, &check)?;
                notes.cells = joined.cells;
                notes.right_alone = Some(joined.right_alone);
                notes.join = Some(joined.matches);
                vec![joined.table, joined.unmatched]
            }
            Kind::Filter(rules) => vec![split(source, &passes(source, rules)?, &check)?.0],
            Kind::Validate(rules) => pair(split(source, &passes(source, rules)?, &check)?),
            Kind::Sort(keys) => vec![sort::sort(source, keys, &check)?],
            Kind::Group { keys, count } => vec![group::group(source, keys, count, &check)?],
            Kind::Deduplicate(keys) => {
                let keys = positions(source, keys)?;
                let seen = std::cell::RefCell::new(HashSet::new());
                pair(split(
                    source,
                    &|row| seen.borrow_mut().insert(key(row, &keys)),
                    &check,
                )?)
            }
            Kind::Join { left, right } => pair(join::join(source, table(1)?, left, right, &check)?),
        };
        check()?;
        // Rows that a step only passes on stay the rows of its source.
        let bytes = match (&self.kind, &tables[..]) {
            (Kind::TypedJoin(_), [table, unmatched]) => held_bytes(table) + passed_bytes(unmatched),
            (Kind::Compare(_), [table]) => {
                let masks = notes
                    .compare
                    .as_ref()
                    .map_or(0, |summary| summary.changed.capacity());
                held_bytes(table) + allocated(masks * size_of::<u16>())
            }
            (Kind::Group { .. } | Kind::Join { .. }, _) => tables.iter().map(held_bytes).sum(),
            (Kind::Typed(step), _) if step.makes_rows() => tables.iter().map(held_bytes).sum(),
            _ => tables.iter().map(passed_bytes).sum(),
        };
        Ok((tables.into_iter().map(Value::Table).collect(), bytes))
    }
}

/// What an allocator takes for this many bytes: a header, in steps of 16 bytes.
fn allocated(bytes: usize) -> usize {
    match bytes {
        0 => 0,
        _ => (bytes + 8).next_multiple_of(16).max(32),
    }
}

/// Memory for the text of these cells or names, and for the list itself.
pub(super) fn list_bytes(texts: &[String]) -> usize {
    let text: usize = texts.iter().map(|text| allocated(text.capacity())).sum();
    text + allocated(SHARED_LIST_BYTES + size_of_val(texts))
}

/// The two counters in front of the cells that several tables share.
const SHARED_LIST_BYTES: usize = 16;

/// Memory for a table with rows of its own.
pub(super) fn held_bytes(table: &DataTable) -> usize {
    let rows = table.rows.iter().map(|row| list_bytes(&row.cells));
    rows.sum::<usize>() + passed_bytes(table)
}

/// Memory for a table whose rows belong to another one.
fn passed_bytes(table: &DataTable) -> usize {
    list_bytes(&table.columns) + allocated(table.rows.capacity() * size_of::<Row>())
}

/// Refuse a result with `rows` rows, before any of it is allocated.
pub(super) fn fits(columns: usize, rows: usize, text: usize) -> Result<(), Failure> {
    Quantity::TableColumns.within(columns as u64, MAX_TABLE_COLUMNS)?;
    let cells = columns as u64 * (rows as u64 + 1);
    Quantity::TableCells.within(cells, MAX_TABLE_CELLS)?;
    Quantity::TableText.within(text as u64, MAX_TABLE_TEXT)?;
    Ok(())
}

fn text<'c>(cells: impl IntoIterator<Item = &'c String>) -> usize {
    cells.into_iter().map(String::len).sum()
}

fn pair((first, second): (DataTable, DataTable)) -> Vec<DataTable> {
    vec![first, second]
}

/// The one Text column with this exact name.
fn position(table: &DataTable, name: &str) -> Result<usize, Failure> {
    position_of(table, name, |kind| kind == Scalar::Text)
}

/// The one column with this exact name, when its kind is accepted.
fn position_of(
    table: &DataTable,
    name: &str,
    accepts: impl Fn(Scalar) -> bool,
) -> Result<usize, Failure> {
    let mut found = (0..table.columns.len()).filter(|&i| table.columns[i] == name);
    let index = found.next().ok_or(Failure::MissingColumn)?;
    if found.next().is_some() || !accepts(table.kinds[index]) {
        return Err(Failure::MissingColumn);
    }
    Ok(index)
}

fn positions(table: &DataTable, names: &[String]) -> Result<Vec<usize>, Failure> {
    names.iter().map(|name| position(table, name)).collect()
}

fn key<'t>(row: &'t Row, columns: &[usize]) -> Vec<&'t str> {
    columns.iter().map(|&i| row.cells[i].as_str()).collect()
}

fn like(table: &DataTable, rows: Vec<Row>) -> DataTable {
    DataTable {
        columns: table.columns.clone(),
        kinds: table.kinds.clone(),
        rows,
    }
}
