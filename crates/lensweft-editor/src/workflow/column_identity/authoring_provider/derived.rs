//! Columns of the tables that saved table steps write.
//!
//! A table step fixes the columns of its result: Filter keeps them, Group
//! keeps its keys and adds the count. Deriving them from the live source
//! schema lets the next step be authored on the result without typing the
//! same definition again. No row is read and nothing is written to the draft.
use std::collections::{hash_map::Entry, HashMap, HashSet};

use super::{
    recalled::SavedColumn, AuthoringMetadataProvider, ColumnChange, ColumnMetadata, ColumnSpec,
    NativeSortSchemaAttachment, SchemaChangeOutcome, TableMetadata, MAX_COLUMNS,
};
use crate::workflow::{
    column_identity::{
        saved::{grouping_options, join_options},
        ColumnRef,
    },
    deduplicate_binding as dedup,
    group_join::{group, join},
    predicate, sort_binding,
};
use crate::{Action, CatalogAction, Id, Input, Node, Scalar, WorkflowDocument};

/// What an unmatched Join row says about itself.
const DIAGNOSTIC: [&str; 3] = ["side", "row_id", "reason"];

/// Whether this step's results take their columns from its source tables.
pub(in crate::workflow::column_identity) fn is_table_step(node: &CatalogAction) -> bool {
    matches!(
        (node.id, node.version),
        (
            predicate::FILTER_ID
                | sort_binding::SORT_ID
                | predicate::VALIDATE_ID
                | dedup::ID
                | group::ID
                | join::ID,
            1
        )
    )
}

pub(super) fn text(caption: &str) -> ColumnSpec {
    ColumnSpec {
        caption: caption.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    }
}

pub(super) fn reference(
    provider: &AuthoringMetadataProvider,
    table: &Id,
    schema: &TableMetadata,
    column: &ColumnMetadata,
) -> Option<ColumnRef> {
    ColumnRef::new(
        table.clone(),
        provider.provider_id().as_str().into(),
        schema.id().as_str().into(),
        schema.revision().as_str().into(),
        column.saved_id(),
    )
    .ok()
}

pub(super) fn variable<'a>(node: &'a CatalogAction, key: &str) -> Option<&'a Id> {
    match node.bindings.inputs.get(key)? {
        Input::Variable(id) => Some(id),
        _ => None,
    }
}

impl AuthoringMetadataProvider {
    fn specs(&self, table: &Id) -> Option<Vec<ColumnSpec>> {
        let schema = self.tables.get(table)?;
        Some(schema.columns().iter().map(|c| c.spec().clone()).collect())
    }

    /// The present columns behind the keys of one step, if each one is found.
    fn key_columns(&self, table: &Id, keys: &[ColumnRef]) -> Option<Vec<&ColumnMetadata>> {
        let schema = self.tables.get(table)?;
        self.find_saved(keys)
            .into_iter()
            .map(|key| {
                let SavedColumn::Found(key) = key else {
                    return None;
                };
                schema.columns().iter().find(|c| {
                    reference(self, table, schema, c).is_some_and(|live| live.same_column(&key))
                })
            })
            .collect()
    }

    /// The columns of each table that one saved table step writes.
    fn step_columns(&self, node: &CatalogAction) -> Vec<(Id, Option<Vec<ColumnSpec>>)> {
        let source = |key: &str| variable(node, key);
        let same = || self.specs(source("table")?);
        let columns: Vec<(&str, Option<Vec<ColumnSpec>>)> = match (node.id, node.version) {
            (predicate::FILTER_ID | sort_binding::SORT_ID, 1) => vec![("table", same())],
            (predicate::VALIDATE_ID, 1) => vec![("valid", same()), ("errors", same())],
            (dedup::ID, 1) => vec![("table", same()), ("duplicates", same())],
            (group::ID, 1) => vec![("table", self.group_columns(node, source("table")))],
            (join::ID, 1) => vec![
                (
                    "table",
                    self.join_columns(node, source("left"), source("right")),
                ),
                (
                    "unmatched",
                    Some(DIAGNOSTIC.iter().copied().map(text).collect()),
                ),
            ],
            _ => Vec::new(),
        };
        columns
            .into_iter()
            .filter_map(|(key, specs)| Some((node.bindings().outputs.get(key)?.clone(), specs)))
            .collect()
    }

    fn group_columns(&self, node: &CatalogAction, source: Option<&Id>) -> Option<Vec<ColumnSpec>> {
        let (keys, alias) = grouping_options(node)?;
        let mut specs: Vec<_> = self
            .key_columns(source?, &keys)?
            .into_iter()
            .map(|c| c.spec().clone())
            .collect();
        specs.push(ColumnSpec {
            kind: Scalar::Integer,
            ..text(&alias?)
        });
        Some(specs)
    }

    fn join_columns(
        &self,
        node: &CatalogAction,
        left: Option<&Id>,
        right: Option<&Id>,
    ) -> Option<Vec<ColumnSpec>> {
        let options = join_options(node)?;
        let right_keys: Vec<_> = options.paired_keys().map(|(_, b)| b.clone()).collect();
        let right = right?;
        // The keys must resolve on this schema before any column is left out.
        let right_keys = self.key_columns(right, &right_keys)?;
        let mut specs = self.specs(left?)?;
        specs.extend(
            self.tables
                .get(right)?
                .columns()
                .iter()
                .filter(|c| !right_keys.iter().any(|key| key.id() == c.id()))
                .map(|c| c.spec().clone()),
        );
        Some(specs)
    }
}

// Document order, so a result is derived before the step that reads it.
pub(super) fn steps<'a>(nodes: Vec<&'a Node>, found: &mut Vec<&'a CatalogAction>) {
    for node in nodes {
        if let Node::Action {
            action: Action::Catalog(action),
            ..
        } = node
        {
            found.push(action);
        }
        steps(node.children().collect(), found);
    }
}

/// Why a table has the columns that are known. A table that the user defined
/// has no such entry.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Follows {
    /// A table step writes it. Otherwise the learned names are all there is.
    pub(super) result: bool,
    /// The table can have more columns.
    pub(super) open: bool,
    /// A name comes from a saved step and not from a definition.
    pub(super) told: bool,
}

impl Follows {
    pub(super) const WORKFLOW: Self = Self {
        result: false,
        open: true,
        told: true,
    };
}

/// What the steps that write one table tell about it, up to here.
struct Written {
    /// `None` if a source is unknown, or if two steps write different columns.
    columns: Option<Vec<ColumnSpec>>,
    follows: Follows,
    writers: usize,
}

/// A loop can read a table before the step that writes it. Each round brings
/// such a chain one step further. Real workflows settle in two.
const MAX_ROUNDS: usize = 16;

impl NativeSortSchemaAttachment {
    /// Bring every table that does not stand on a definition of the user up to
    /// date. The rule is in ARCHITECTURE.md, "Column names in saved table
    /// steps". A column that stays keeps its issued identity. Returns whether
    /// a table changed.
    pub(super) fn settle(&mut self, document: &WorkflowDocument) -> bool {
        self.learned.learn(document);
        let mut nodes = Vec::new();
        steps(document.body().iter().collect(), &mut nodes);
        let mut writers: HashMap<&Id, usize> = HashMap::new();
        // Nothing is known about the columns that any other step writes.
        let mut foreign = HashSet::new();
        for node in &nodes {
            for output in node.bindings.outputs.values() {
                if is_table_step(node) {
                    *writers.entry(output).or_default() += 1;
                } else {
                    foreign.insert(output);
                }
            }
        }
        let mut changed = false;
        self.follows.retain(|table, follows| {
            let keep = !follows.result || writers.contains_key(table);
            if !keep {
                self.authority.issuer.tables.remove(table);
                changed = true;
            }
            keep
        });
        let learned: Vec<_> = self
            .follows
            .iter()
            .filter(|(_, follows)| !follows.result)
            .map(|(table, _)| table.clone())
            .collect();
        for table in learned {
            let mut columns = self.authority.issuer.specs(&table).unwrap_or_default();
            if self.learned.complete(&table, &mut columns) {
                changed |= self.set_columns(document, &table, columns);
            }
        }
        for _ in 0..MAX_ROUNDS {
            if !self.settle_results(document, &nodes, &writers, &foreign) {
                break;
            }
            changed = true;
        }
        changed
    }

    fn settle_results(
        &mut self,
        document: &WorkflowDocument,
        nodes: &[&CatalogAction],
        writers: &HashMap<&Id, usize>,
        foreign: &HashSet<&Id>,
    ) -> bool {
        let mut changed = false;
        let mut written: HashMap<Id, Written> = HashMap::new();
        for node in nodes {
            let (mut open, mut told) = (false, false);
            for key in ["table", "left", "right"] {
                let Some(source) = variable(node, key) else {
                    continue;
                };
                match self.follows.get(source) {
                    Some(follows) => {
                        open |= follows.open;
                        told |= follows.told;
                    }
                    // The keys of a Group have their saved names then.
                    None => told |= !self.authority.issuer.tables.contains_key(source),
                }
            }
            for (table, columns) in self.authority.issuer.step_columns(node) {
                let joined =
                    node.id == join::ID && node.bindings.outputs.get("table") == Some(&table);
                let diagnostic = node.id == join::ID && !joined;
                // The step itself says all columns of a Group and of the
                // rows that a Join leaves over.
                let follows = Follows {
                    result: true,
                    open: foreign.contains(&table) || (open && !diagnostic && node.id != group::ID),
                    told: told && !diagnostic,
                };
                let all = match written.entry(table.clone()) {
                    Entry::Vacant(first) => first.insert(Written {
                        columns,
                        follows,
                        writers: 1,
                    }),
                    Entry::Occupied(earlier) => {
                        let all = earlier.into_mut();
                        all.writers += 1;
                        all.follows.open |= follows.open;
                        all.follows.told |= follows.told;
                        if all.columns != columns {
                            all.columns = None;
                        }
                        all
                    }
                };
                if writers.get(&table) == Some(&all.writers) {
                    let Written {
                        columns, follows, ..
                    } = written.remove(&table).expect("just written");
                    changed |= self.settle_result(document, table, columns, follows);
                }
            }
        }
        changed
    }

    fn settle_result(
        &mut self,
        document: &WorkflowDocument,
        table: Id,
        columns: Option<Vec<ColumnSpec>>,
        mut follows: Follows,
    ) -> bool {
        if columns.is_none() {
            follows.open = true;
        }
        let known = self.authority.issuer.tables.contains_key(&table);
        if columns.is_none() && known && !self.follows.contains_key(&table) {
            // The user has told what no step does.
            return false;
        }
        let mut columns = columns.unwrap_or_else(|| {
            follows.told = false;
            Vec::new()
        });
        if follows.open {
            follows.told |= self.learned.complete(&table, &mut columns);
        }
        let changed = self.set_columns(document, &table, columns);
        if self.authority.issuer.tables.contains_key(&table) {
            self.follows.insert(table, follows) != Some(follows) || changed
        } else {
            self.follows.remove(&table).is_some() || changed
        }
    }

    /// Give a table these columns. One that it has already stays the same
    /// column. Without any, or with too many, the table is unknown.
    pub(super) fn set_columns(
        &mut self,
        document: &WorkflowDocument,
        table: &Id,
        columns: Vec<ColumnSpec>,
    ) -> bool {
        let issuer = &mut self.authority.issuer;
        let Some(known) = issuer.tables.get(table) else {
            let session = issuer.session.clone();
            return issuer
                .register_schema(document, &session, table, columns)
                .is_ok();
        };
        if !(1..=MAX_COLUMNS).contains(&columns.len()) || !columns.iter().all(ColumnSpec::valid) {
            issuer.tables.remove(table);
            return true;
        }
        let revision = known.revision().clone();
        let mut left: Vec<_> = known.columns().iter().collect();
        let columns = columns
            .into_iter()
            .map(|spec| match left.iter().position(|c| c.spec() == &spec) {
                Some(index) => ColumnChange::Keep {
                    id: left.remove(index).id().clone(),
                    spec,
                },
                None => ColumnChange::New(spec),
            })
            .collect();
        matches!(
            issuer.replace_session_columns(table, revision, columns),
            Ok(SchemaChangeOutcome::Changed { .. })
        )
    }

    /// The caption behind every column identity this issuer can currently
    /// resolve. A run needs it because a saved step stores identities only.
    pub fn column_captions(&self) -> Vec<(ColumnRef, String)> {
        let issuer = &self.authority.issuer;
        issuer
            .tables
            .iter()
            .flat_map(|(table, schema)| {
                schema
                    .columns()
                    .iter()
                    .filter(|column| column.spec().available)
                    .filter_map(move |column| {
                        Some((
                            reference(issuer, table, schema, column)?,
                            column.spec().caption.clone(),
                        ))
                    })
            })
            .collect()
    }
}
