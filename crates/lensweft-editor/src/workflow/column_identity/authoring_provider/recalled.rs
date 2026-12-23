//! Columns that the steps of a reopened workflow name themselves.
//!
//! A saved step keeps the name of every column it uses. Those names describe a
//! part of its table: enough to show and change the step, never proof that a
//! file has such a column. A run still looks for each name in the file that the
//! user confirms. No row is read and nothing is written to the draft.
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use super::{
    derived::{is_table_step, reference, steps, text, variable, Follows},
    AuthoringMetadataProvider, ColumnMetadata, ColumnSpec, NativeSortDefineState,
    NativeSortSchemaAttachment, TableMetadata, MAX_COLUMNS,
};
use crate::workflow::{
    column_identity::{readable_table, saved, ColumnRef},
    deduplicate_binding as dedup, predicate, sort_binding, WorkflowDraft,
};
use crate::{Action, CatalogAction, Id, Node, Scope, WorkflowDocument};

/// What a column reference of a saved step means on the present columns.
#[derive(Clone)]
pub enum SavedColumn {
    /// The present reference to the same column.
    Found(ColumnRef),
    /// No present column has the saved name, or the step was saved without it.
    Missing,
    /// The saved name fits more than one column.
    Ambiguous,
}

/// Names learned from the steps of a workflow, for each table in the order of
/// the steps. They are only added to.
#[derive(Clone, Default)]
pub(super) struct LearnedNames(Vec<(Id, Vec<String>)>);

impl LearnedNames {
    pub(super) fn learn(&mut self, document: &WorkflowDocument) {
        let mut found = Vec::new();
        steps(document.body().iter().collect(), &mut found);
        let columns: Vec<_> = found
            .iter()
            .flat_map(|node| saved::references(node).unwrap_or_default())
            .collect();
        let same_name = same_name_counts(&columns);
        for column in &columns {
            if let Some(name) = column.saved_name() {
                let count = same_name[&(&column.table_id, name)];
                self.at_least(&column.table_id, name, count);
            }
        }
        let mut writers: HashMap<&Id, usize> = HashMap::new();
        for output in found.iter().flat_map(|node| node.bindings.outputs.values()) {
            *writers.entry(output).or_default() += 1;
        }
        // These steps pass every column on, so a name in the result is also a
        // name in the source. A table with two writers does not tell which.
        for node in found.iter().rev().filter(|node| keeps_columns(node)) {
            let Some(source) = variable(node, "table") else {
                continue;
            };
            for result in node.bindings.outputs.values() {
                if writers.get(result) == Some(&1) {
                    let names = self.get(result).to_vec();
                    for name in &names {
                        let count = names.iter().filter(|other| *other == name).count();
                        self.at_least(source, name, count);
                    }
                }
            }
        }
    }

    fn of_table(&mut self, table: &Id) -> &mut Vec<String> {
        let index = self.0.iter().position(|(id, _)| id == table);
        let index = index.unwrap_or_else(|| {
            self.0.push((table.clone(), Vec::new()));
            self.0.len() - 1
        });
        &mut self.0[index].1
    }

    fn at_least(&mut self, table: &Id, name: &str, count: usize) {
        let names = self.of_table(table);
        let known = names.iter().filter(|known| *known == name).count();
        names.extend(std::iter::repeat_n(
            name.to_owned(),
            count.saturating_sub(known),
        ));
    }

    fn put_first(&mut self, table: &Id, first: &str) {
        self.of_table(table).sort_by_key(|name| name != first);
    }

    pub(super) fn get(&self, table: &Id) -> &[String] {
        self.0
            .iter()
            .find(|(id, _)| id == table)
            .map_or(&[], |(_, names)| names)
    }

    /// Add the names of this table that its known columns do not have.
    /// Returns whether there were any.
    pub(super) fn complete(&self, table: &Id, columns: &mut Vec<ColumnSpec>) -> bool {
        let names = self.get(table);
        let mut known: Vec<_> = columns.iter().map(|c| c.caption.clone()).collect();
        let before = columns.len();
        for name in names {
            if let Some(index) = known.iter().position(|known| known == name) {
                known.swap_remove(index);
            } else {
                columns.push(text(name));
            }
        }
        let added = columns.len() > before;
        if columns.len() > MAX_COLUMNS {
            columns.sort_by_key(|column| {
                let place = names.iter().position(|name| name == &column.caption);
                place.unwrap_or(names.len())
            });
            columns.truncate(MAX_COLUMNS);
        }
        added
    }
}

/// How many different columns of a table have this name, in the one schema
/// revision that has the most of them. A column that was removed and added
/// again, or issued anew after a reopening, has another revision.
fn same_name_counts(columns: &[ColumnRef]) -> HashMap<(&Id, &str), usize> {
    let mut issued: HashMap<_, HashSet<&str>> = HashMap::new();
    for column in columns {
        if let Some(name) = column.saved_name() {
            let snapshot = (
                &column.provider_id,
                &column.schema_id,
                &column.schema_revision,
            );
            issued
                .entry((&column.table_id, name, snapshot))
                .or_default()
                .insert(column.issued());
        }
    }
    let mut counts = HashMap::new();
    for ((table, name, _), issued) in issued {
        let count: &mut usize = counts.entry((table, name)).or_default();
        *count = issued.len().max(*count);
    }
    counts
}

fn step<'a>(document: &'a WorkflowDocument, id: &Id) -> Option<&'a CatalogAction> {
    crate::all_nodes(document.body()).find_map(|node| match node {
        Node::Action {
            id: found,
            action: Action::Catalog(action),
        } if found == id => Some(&**action),
        _ => None,
    })
}

fn keeps_columns(node: &CatalogAction) -> bool {
    is_table_step(node)
        && matches!(
            node.id,
            predicate::FILTER_ID | predicate::VALIDATE_ID | sort_binding::SORT_ID | dedup::ID
        )
}

/// Whether the steps of this workflow name at least one column of this table.
pub fn recalls_columns(document: &WorkflowDocument, table: &Id) -> bool {
    let mut names = LearnedNames::default();
    names.learn(document);
    readable_table(document, table) && !names.get(table).is_empty()
}

impl AuthoringMetadataProvider {
    /// Find the columns of one step. The exact identity goes first. A step
    /// from before a reopening has an older one and is found by its own name,
    /// as in a run, but only if that name fits exactly one column.
    pub(super) fn find_saved(&self, step: &[ColumnRef]) -> Vec<SavedColumn> {
        step.iter().map(|key| self.find_one(key, step)).collect()
    }

    fn find_one(&self, key: &ColumnRef, step: &[ColumnRef]) -> SavedColumn {
        let table = &key.table_id;
        let Some(schema) = self.tables.get(table) else {
            return SavedColumn::Missing;
        };
        let live = |column: &ColumnMetadata| reference(self, table, schema, column);
        let columns = || schema.columns().iter().filter(|c| c.spec().available);
        if let Some(found) = columns().filter_map(live).find(|c| c.same_column(key)) {
            return SavedColumn::Found(found);
        }
        let Some(name) = key.saved_name() else {
            return SavedColumn::Missing;
        };
        let named: Vec<_> = columns().filter(|c| c.spec().caption == name).collect();
        // The columns were edited since, but this one is still there.
        let same_id = named.iter().copied().find(|c| {
            key.provider_id == self.provider_id.as_str() && key.issued() == c.id().as_str()
        });
        if let Some(found) = same_id.and_then(live) {
            return SavedColumn::Found(found);
        }
        // Within one step an identity has one name, and a name one identity.
        let contradicted = step.iter().any(|other| {
            other.same_snapshot(key)
                && other
                    .saved_name()
                    .is_some_and(|said| (other.issued() == key.issued()) != (said == name))
        });
        match named.as_slice() {
            _ if contradicted => SavedColumn::Ambiguous,
            [] => SavedColumn::Missing,
            [one] => live(one).map_or(SavedColumn::Missing, SavedColumn::Found),
            _ => SavedColumn::Ambiguous,
        }
    }
}

impl WorkflowDraft {
    /// Take the columns that the saved steps name as known columns for this
    /// session. The draft, its bytes and its history stay as they are. `None`
    /// if no step names a column, or if this draft has live columns already.
    pub fn recall_saved_columns(&mut self, session: &Rc<()>) -> Option<NativeSortSchemaAttachment> {
        self.recall_columns_for_step(session, None)
    }

    /// The same, and no name of the step being edited is left out.
    pub fn recall_columns_for_step(
        &mut self,
        session: &Rc<()>,
        edited: Option<&Id>,
    ) -> Option<NativeSortSchemaAttachment> {
        let document = self.editor.document();
        if self.native_sort_define.occupied_at(document) {
            return None;
        }
        let issuer = AuthoringMetadataProvider::new(document, Rc::clone(session)).ok()?;
        let installation = Arc::new(());
        let mut attachment = NativeSortSchemaAttachment::from_issuer(
            issuer,
            document.id().clone(),
            None,
            Arc::clone(&installation),
        );
        if !attachment.add_recalled_columns(document, session, edited) {
            return None;
        }
        self.native_sort_define = NativeSortDefineState {
            generation: Arc::new(()),
            installed: Some((document.revision(), Arc::downgrade(&installation))),
        };
        Some(attachment)
    }
}

/// What the live columns were before a look at the names of the workflow.
pub struct BeforeLook {
    tables: HashMap<Id, TableMetadata>,
    follows: HashMap<Id, Follows>,
    learned: LearnedNames,
}

impl NativeSortSchemaAttachment {
    /// Keep this before `add_recalled_columns`, for a look that is cancelled.
    pub fn before_look(&self) -> BeforeLook {
        BeforeLook {
            tables: self.authority.issuer.tables.clone(),
            follows: self.follows.clone(),
            learned: self.learned.clone(),
        }
    }

    /// Nothing was accepted since `before_look`.
    pub fn cancel_look(&mut self, before: BeforeLook) {
        self.authority.issuer.tables = before.tables;
        self.authority.issuer.schema_lifecycle = Rc::new(());
        self.follows = before.follows;
        self.learned = before.learned;
        self.invalidate_sort_visits();
    }

    /// Give each table without known columns the ones that saved steps name.
    /// The definitions of the user stay as they are. The names of the step
    /// being edited always fit. Returns whether a table got columns.
    pub fn add_recalled_columns(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        edited: Option<&Id>,
    ) -> bool {
        let issuer = &self.authority.issuer;
        if issuer.check_session(document, session).is_err() {
            return false;
        }
        self.learned.learn(document);
        let step = edited.and_then(|id| step(document, id));
        for column in step.and_then(saved::references).iter().flatten().rev() {
            let table = &column.table_id;
            if self.learned.get(table).len() > MAX_COLUMNS {
                if let Some(name) = column.saved_name() {
                    self.learned.put_first(table, name);
                }
            }
        }
        let mut found = Vec::new();
        steps(document.body().iter().collect(), &mut found);
        let results: HashSet<_> = found
            .iter()
            .filter(|node| is_table_step(node))
            .flat_map(|node| node.bindings.outputs.values())
            .collect();
        let mut added = false;
        for (table, _) in self.learned.0.clone() {
            if !results.contains(&table)
                && !self.authority.issuer.tables.contains_key(&table)
                && readable_table(document, &table)
            {
                let mut columns = Vec::new();
                self.learned.complete(&table, &mut columns);
                if self.set_columns(document, &table, columns) {
                    self.follows.insert(table, Follows::WORKFLOW);
                    added = true;
                }
            }
        }
        added |= self.settle(document);
        if added {
            self.invalidate_sort_visits();
        }
        added
    }

    /// Whether a name of this step is not among the known columns, although
    /// these came from the workflow. Then not all names had room.
    pub fn lacks_names_of(&self, document: &WorkflowDocument, id: &Id) -> bool {
        let lacks = |column: &ColumnRef| {
            let table = &column.table_id;
            let known = self.authority.issuer.tables.get(table);
            self.follows.get(table).is_some_and(|follows| follows.open)
                && column.saved_name().is_some_and(|name| {
                    !known.is_some_and(|t| t.columns().iter().any(|c| c.spec().caption == name))
                })
        };
        step(document, id)
            .and_then(saved::references)
            .is_some_and(|columns| columns.iter().any(lacks))
    }

    /// The user takes the learned names as the definition of this table. If
    /// not all of them had room, the table stays open for the others.
    pub fn accept_recalled(&mut self, document: &WorkflowDocument, table: &Id) {
        let known = self.authority.issuer.tables.get(table);
        if self.follows.get(table).is_some_and(|f| !f.result)
            && known.is_some_and(|t| t.columns().len() >= self.learned.get(table).len())
        {
            self.follows.remove(table);
            self.settle(document);
            self.invalidate_sort_visits();
        }
    }

    /// Undo has brought back a definition that nobody but the steps of the
    /// workflow gave.
    pub fn restore_recalled(&mut self, document: &WorkflowDocument, table: &Id) {
        if self.authority.issuer.tables.contains_key(table) {
            self.follows.insert(table.clone(), Follows::WORKFLOW);
            self.settle(document);
            self.invalidate_sort_visits();
        }
    }

    /// The table that a new step reads if no earlier step writes one: the
    /// original definition, or else the first workflow Input of the steps.
    pub fn table(&self, document: &WorkflowDocument) -> Option<&Id> {
        let input = |id: &&Id| {
            let mut variables = document.variables().iter();
            variables.any(|v| &&v.id == id && v.scope == Scope::Input)
        };
        let known = || {
            let tables = self.learned.0.iter().map(|(id, _)| id);
            tables.filter(|id| self.authority.issuer.tables.contains_key(id))
        };
        self.original
            .as_ref()
            .or_else(|| known().find(input))
            .or_else(|| known().next())
    }

    /// Whether the steps of the workflow, and no file or user, tell at least
    /// some of the known columns of this table.
    pub fn told_by_steps(&self, table: &Id) -> bool {
        self.follows.get(table).is_some_and(|follows| follows.told)
    }

    /// What the columns of one saved step mean now, in the same order.
    pub fn find_saved_columns(&self, step: &[ColumnRef]) -> Vec<SavedColumn> {
        self.authority.issuer.find_saved(step)
    }
}
