//! Columns of the tables that saved table steps write.
//!
//! A table step fixes the columns of its result: Filter keeps them, Group
//! keeps its keys and adds the count. Deriving them from the live source
//! schema lets the next step be authored on the result without typing the
//! same definition again. No row is read and nothing is written to the draft.
use std::collections::{hash_map::Entry, HashMap, HashSet};

use super::{
    recalled::{RecalledNames, SavedColumn},
    AuthoringMetadataProvider, ColumnMetadata, ColumnSpec, NativeSortSchemaAttachment,
    TableMetadata,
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

/// What the steps that write one table tell about it, up to here.
struct Written {
    /// `None` if a source is unknown, or if two steps write different columns.
    columns: Option<Vec<ColumnSpec>>,
    conflict: bool,
    /// The table can have more columns.
    open: bool,
    /// A name comes from a saved step and not from a definition.
    told: bool,
}

impl NativeSortSchemaAttachment {
    /// Bring every result table up to date after an accepted schema or table
    /// step edit. An unchanged result keeps its issued column identities.
    /// Two steps that write different columns to one table leave it undefined,
    /// except for the names that its own readers were saved with.
    pub(super) fn derive_step_schemas(&mut self, document: &WorkflowDocument) {
        let mut nodes = Vec::new();
        steps(document.body().iter().collect(), &mut nodes);
        let names = RecalledNames::of(document, self.edited.as_ref());
        // Nothing is known about the columns that any other step writes.
        let foreign: HashSet<&Id> = nodes
            .iter()
            .filter(|node| !is_table_step(node))
            .flat_map(|node| node.bindings.outputs.values())
            .collect();
        let mut written: HashMap<Id, Written> = HashMap::new();
        let mut before: HashMap<Id, TableMetadata> = HashMap::new();
        for node in nodes {
            let source_in = |tables: &HashSet<Id>| {
                ["table", "left", "right"]
                    .iter()
                    .filter_map(|key| variable(node, key))
                    .any(|source| tables.contains(source))
            };
            let (open, told) = (source_in(&self.partial), source_in(&self.told));
            for (table, columns) in self.authority.issuer.step_columns(node) {
                let joined =
                    node.id == join::ID && node.bindings.outputs.get("table") == Some(&table);
                let diagnostic = node.id == join::ID && !joined;
                // The step itself says all columns of a Group and of the
                // rows that a Join leaves over.
                let open = columns.is_none()
                    || foreign.contains(&table)
                    || (open && !diagnostic && node.id != group::ID);
                let told = told && !diagnostic;
                let all = match written.entry(table.clone()) {
                    Entry::Vacant(first) => first.insert(Written {
                        columns,
                        conflict: false,
                        open,
                        told,
                    }),
                    Entry::Occupied(earlier) => {
                        let all = earlier.into_mut();
                        all.open |= open;
                        all.told |= told;
                        if all.conflict || all.columns != columns {
                            all.conflict = true;
                            all.columns = None;
                        }
                        all
                    }
                };
                let mut told = all.told;
                let mut columns = all.columns.clone();
                if all.conflict && all.open && self.recalled.contains(&table) {
                    columns = Some(Vec::new());
                }
                if let Some(columns) = columns.as_mut().filter(|_| all.open) {
                    told |= names.complete(&table, columns);
                }
                let columns = columns.filter(|columns| !columns.is_empty());
                if columns.is_none() && !all.conflict && !self.derived.contains(&table) {
                    continue;
                }
                for (flags, on) in [(&mut self.partial, all.open), (&mut self.told, told)] {
                    if on && columns.is_some() {
                        flags.insert(table.clone());
                    } else {
                        flags.remove(&table);
                    }
                }
                let issuer = &mut self.authority.issuer;
                if columns.is_some() && issuer.specs(&table) == columns {
                    continue;
                }
                if let Some(old) = issuer.tables.remove(&table) {
                    before.entry(table.clone()).or_insert(old);
                }
                self.derived.remove(&table);
                let Some(columns) = columns else {
                    continue;
                };
                let unchanged = |old: &TableMetadata| {
                    old.columns().iter().map(ColumnMetadata::spec).eq(&columns)
                };
                if before.get(&table).is_some_and(unchanged) {
                    let old = before.remove(&table).expect("checked");
                    issuer.tables.insert(table.clone(), old);
                    self.derived.insert(table);
                    continue;
                }
                let session = issuer.session.clone();
                if issuer
                    .register_schema(document, &session, &table, columns)
                    .is_ok()
                {
                    self.derived.insert(table);
                }
            }
        }
        let issuer = &mut self.authority.issuer;
        self.derived.retain(|table| {
            let keep = written.contains_key(table);
            if !keep {
                issuer.tables.remove(table);
            }
            keep
        });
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
