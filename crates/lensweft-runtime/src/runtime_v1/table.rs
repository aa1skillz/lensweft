//! The saved table steps on whole in-memory tables. Rules, keys and column
//! names are resolved once, before any step runs. Cells are compared as exact
//! text: no trimming, case folding, number parsing or locale order.
use super::{Failure, Value};
use crate::csv::{transform::Test, DataTable, Row};
use lensweft_editor::workflow::{
    column_identity::{
        saved::{grouping_options, join_options},
        ColumnRef, SortDirection,
    },
    predicate::{saved_predicate_rules, PredicateOperator},
    sort_binding::saved_sort_keys,
};
use lensweft_editor::{CatalogAction, Id, Input, Scalar};
use std::collections::{HashMap, HashSet};

/// Names of column identities that the saved step itself does not name, given
/// by the host that issued the identities. A name is never guessed from a
/// position or from another step.
pub type Columns = [(ColumnRef, String)];

struct Rule {
    column: String,
    operator: PredicateOperator,
    text: String,
}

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
}

pub(super) struct TableOperation<'a> {
    kind: Kind,
    sources: Vec<&'a Id>,
    outputs: Vec<&'a Id>,
}

/// Exactly one name per identity, saved with it or given by the host. Two
/// different names for one identity are an error. Another step is never asked:
/// each step reads the column that its own name says.
fn caption(columns: &Columns, key: &ColumnRef) -> Result<String, Failure> {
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
        id: &str,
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

    pub(super) fn outputs(&self) -> impl Iterator<Item = &'a Id> + '_ {
        self.outputs.iter().copied()
    }

    /// The first column this step uses that its table does not have. The name
    /// comes from the workflow, never from the table.
    pub(super) fn missing_column(&self, values: &HashMap<Id, Value>) -> Option<&str> {
        let absent = |source: usize, name: &&str| match values.get(self.sources[source]) {
            Some(Value::Table(table)) => position(table, name).is_err(),
            _ => false,
        };
        let (left, right): (Vec<&str>, Vec<&str>) = match &self.kind {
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
        missing.or_else(|| right.into_iter().find(|name| absent(1, name)))
    }

    pub(super) fn evaluate(
        &self,
        values: &HashMap<Id, Value>,
        check: impl Fn() -> Result<(), Failure>,
    ) -> Result<(Vec<Value>, usize), Failure> {
        check()?;
        let table = |index: usize| match values.get(self.sources[index]) {
            Some(Value::Table(table)) => Ok(table),
            _ => Err(Failure::MissingValue),
        };
        let source = table(0)?;
        let tables = match &self.kind {
            Kind::Filter(rules) => vec![split(source, &passes(source, rules)?, &check)?.0],
            Kind::Validate(rules) => pair(split(source, &passes(source, rules)?, &check)?),
            Kind::Sort(keys) => vec![sort(source, keys, &check)?],
            Kind::Group { keys, count } => vec![group(source, keys, count, &check)?],
            Kind::Deduplicate(keys) => {
                let keys = positions(source, keys)?;
                let seen = std::cell::RefCell::new(HashSet::new());
                pair(split(
                    source,
                    &|row| seen.borrow_mut().insert(key(row, &keys)),
                    &check,
                )?)
            }
            Kind::Join { left, right } => pair(join(source, table(1)?, left, right, &check)?),
        };
        check()?;
        let bytes = tables.iter().map(table_bytes).sum();
        Ok((tables.into_iter().map(Value::Table).collect(), bytes))
    }
}

/// Text plus one byte per cell, so empty cells and headers are not free.
pub(super) fn table_bytes(table: &DataTable) -> usize {
    let cells = table.rows.iter().flat_map(|row| &row.cells);
    table.columns.iter().chain(cells).map(|c| c.len() + 1).sum()
}

fn pair((first, second): (DataTable, DataTable)) -> Vec<DataTable> {
    vec![first, second]
}

/// The one Text column with this exact name.
fn position(table: &DataTable, name: &str) -> Result<usize, Failure> {
    let mut found = (0..table.columns.len()).filter(|&i| table.columns[i] == name);
    let index = found.next().ok_or(Failure::MissingColumn)?;
    if found.next().is_some() || table.kinds[index] != Scalar::Text {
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

/// Every rule must hold.
fn passes<'r>(
    table: &DataTable,
    rules: &'r [Rule],
) -> Result<impl Fn(&Row) -> bool + use<'r>, Failure> {
    let rules = rules
        .iter()
        .map(|rule| {
            let test = match rule.operator {
                PredicateOperator::Eq => Test::Equal(&rule.text),
                PredicateOperator::Ne => Test::NotEqual(&rule.text),
                PredicateOperator::StartsWith => Test::StartsWith(&rule.text),
                PredicateOperator::Contains => Test::Contains(&rule.text),
            };
            Ok((position(table, &rule.column)?, test))
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    Ok(move |row: &Row| rules.iter().all(|(i, test)| test.matches(&row.cells[*i])))
}

/// Both parts keep the source order.
fn split<'t>(
    table: &'t DataTable,
    first: &dyn Fn(&'t Row) -> bool,
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<(DataTable, DataTable), Failure> {
    let (mut kept, mut rest) = (Vec::new(), Vec::new());
    for row in &table.rows {
        check()?;
        if first(row) { &mut kept } else { &mut rest }.push(row.clone());
    }
    Ok((like(table, kept), like(table, rest)))
}

/// Stable: rows with equal keys keep the source order in both directions.
fn sort(
    table: &DataTable,
    keys: &[(String, SortDirection)],
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<DataTable, Failure> {
    let keys = keys
        .iter()
        .map(|(name, direction)| Ok((position(table, name)?, *direction)))
        .collect::<Result<Vec<_>, Failure>>()?;
    let mut rows: Vec<&Row> = table.rows.iter().collect();
    check()?;
    // Bounded by the size budget of a run, so one sort needs no inner fence.
    rows.sort_by(|a, b| {
        keys.iter()
            .map(|&(i, direction)| {
                let order = a.cells[i].cmp(&b.cells[i]);
                match direction {
                    SortDirection::Asc => order,
                    SortDirection::Desc => order.reverse(),
                }
            })
            .find(|order| order.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    check()?;
    Ok(like(table, rows.into_iter().cloned().collect()))
}

/// One row per distinct key, in the order the keys first appear.
fn group(
    table: &DataTable,
    names: &[String],
    count: &str,
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<DataTable, Failure> {
    if names.iter().any(|name| name == count) {
        return Err(Failure::ColumnCollision);
    }
    let columns = positions(table, names)?;
    let mut order: Vec<(&Row, usize)> = Vec::new();
    let mut index = HashMap::new();
    for row in &table.rows {
        check()?;
        let at = *index.entry(key(row, &columns)).or_insert_with(|| {
            order.push((row, 0));
            order.len() - 1
        });
        order[at].1 += 1;
    }
    Ok(DataTable {
        columns: names.iter().cloned().chain([count.to_owned()]).collect(),
        kinds: columns
            .iter()
            .map(|&i| table.kinds[i])
            .chain([Scalar::Integer])
            .collect(),
        rows: order
            .into_iter()
            .map(|(row, total)| Row {
                line: row.line,
                cells: key(row, &columns)
                    .into_iter()
                    .map(str::to_owned)
                    .chain([total.to_string()])
                    .collect(),
            })
            .collect(),
    })
}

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
fn join(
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
    let mut used = HashSet::new();
    let (mut matched, mut unmatched) = (Vec::new(), Vec::new());
    let lonely = |side: &str, at: usize, row: &Row| Row {
        line: row.line,
        cells: vec![side.into(), (at + 1).to_string(), "no_match".into()],
    };
    for (at, row) in left.rows.iter().enumerate() {
        check()?;
        let Some(&partner) = index.get(&key(row, &left_keys)) else {
            unmatched.push(lonely("left", at, row));
            continue;
        };
        used.insert(partner);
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
        if !used.contains(&at) {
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
