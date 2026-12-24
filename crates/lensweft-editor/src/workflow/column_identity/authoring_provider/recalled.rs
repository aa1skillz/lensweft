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
    derived::{is_table_step, reference, steps, variable, Column, Follows, Step},
    validate_schema_definition, AuthoringMetadataProvider, ColumnMetadata, ColumnSpec,
    NativeSortDefineState, NativeSortSchemaAttachment, TableMetadata, MAX_COLUMNS,
};
use crate::workflow::{
    column_identity::{definable_table, readable_table, saved, ColumnRef},
    deduplicate_binding as dedup, predicate, sort_binding, WorkflowDraft,
};
use crate::{CatalogAction, Id, Scope, WorkflowDocument};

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

pub(super) enum Place {
    At(usize),
    Missing,
    Ambiguous,
}

/// Names learned from the steps of a workflow, for each table in the order of
/// the steps. They are only added to.
#[derive(Clone, Default)]
pub(super) struct LearnedNames {
    tables: Vec<(Id, Names)>,
    places: HashMap<Id, usize>,
    /// Which name of the workflow was learned first, whatever its table.
    order: HashMap<String, usize>,
}

/// The names of one table. One that two columns have is there twice.
#[derive(Clone, Default)]
struct Names {
    all: Vec<String>,
    counts: HashMap<String, usize>,
}

impl Names {
    /// Returns whether the name was not there so often.
    fn at_least(&mut self, name: &str, count: usize) -> bool {
        let known = self.counts.get(name).copied().unwrap_or_default();
        if count <= known {
            return false;
        }
        self.counts.insert(name.into(), count);
        let added = std::iter::repeat_n(name.to_owned(), count - known);
        self.all.extend(added);
        true
    }
}

impl LearnedNames {
    pub(super) fn learn(&mut self, document: &WorkflowDocument) {
        let mut found = Vec::new();
        steps(document.body().iter().collect(), &mut found);
        let columns: Vec<_> = found
            .iter()
            .flat_map(|step| saved::references(step.node).unwrap_or_default())
            .chain(
                crate::all_nodes(document.body())
                    .flat_map(saved::loop_columns)
                    .cloned(),
            )
            .collect();
        let same_name = same_name_counts(&columns);
        for column in &columns {
            if let Some(name) = column.saved_name() {
                let next = self.order.len();
                self.order.entry(name.into()).or_insert(next);
                let count = same_name[&(&column.table_id, name)];
                self.of_table(&column.table_id).at_least(name, count);
            }
        }
        while self.pass_back(&found) {}
    }

    /// Filter, Sort, Validate and Deduplicate pass every column on, so a name
    /// in the result is also a name in the source. A table with two writers
    /// does not tell which. Once is enough, except where a loop reads a table
    /// before the step that writes it.
    fn pass_back(&mut self, found: &[Step]) -> bool {
        let mut writers: HashMap<&Id, usize> = HashMap::new();
        for output in found.iter().flat_map(|s| s.node.bindings.outputs.values()) {
            *writers.entry(output).or_default() += 1;
        }
        let mut added = false;
        for step in found.iter().rev().filter(|step| keeps_columns(step.node)) {
            let Some(source) = variable(step.node, "table") else {
                continue;
            };
            for result in step.node.bindings.outputs.values() {
                let Some(place) = self.places.get(result) else {
                    continue;
                };
                if result == source || writers.get(result) != Some(&1) {
                    continue;
                }
                let names = self.tables[*place].1.clone();
                let source = self.of_table(source);
                for name in &names.all {
                    added |= source.at_least(name, names.counts[name]);
                }
            }
        }
        added
    }

    fn of_table(&mut self, table: &Id) -> &mut Names {
        let next = self.tables.len();
        let place = *self.places.entry(table.clone()).or_insert(next);
        if place == next {
            self.tables.push((table.clone(), Names::default()));
        }
        &mut self.tables[place].1
    }

    fn put_first(&mut self, table: &Id, first: &str) {
        let names = &mut self.of_table(table).all;
        names.sort_by_key(|name| name != first);
    }

    pub(super) fn get(&self, table: &Id) -> &[String] {
        let place = self.places.get(table);
        place.map_or(&[], |place| &self.tables[*place].1.all)
    }

    /// The tables that at least one name was learned for.
    fn tables(&self) -> impl Iterator<Item = &Id> {
        let named = self
            .tables
            .iter()
            .filter(|(_, names)| !names.all.is_empty());
        named.map(|(table, _)| table)
    }

    /// Where tables feed each other, a name learned for one of them is soon in
    /// all. Its place must not depend on which one a step names it for.
    pub(super) fn arrange(&self, columns: &mut [Column]) {
        columns.sort_by_key(|column| {
            let name = &column.spec.caption;
            column.is_learned().then(|| self.order.get(name).copied())
        });
    }

    /// Add the names of this table that its known columns do not have.
    /// Returns whether there were any.
    pub(super) fn complete(&self, table: &Id, columns: &mut Vec<Column>) -> bool {
        let names = self.get(table);
        let mut known: HashMap<String, usize> = HashMap::new();
        for column in columns.iter() {
            *known.entry(column.spec.caption.clone()).or_default() += 1;
        }
        let before = columns.len();
        let mut nth: HashMap<&str, usize> = HashMap::new();
        for name in names {
            let nth = nth.entry(name).or_default();
            *nth += 1;
            if *nth > known.get(name).copied().unwrap_or_default() {
                columns.push(Column::learned(table, name, *nth));
            }
        }
        let added = columns.len() > before;
        if columns.len() > MAX_COLUMNS {
            columns.sort_by_key(|column| {
                let place = names.iter().position(|name| name == &column.spec.caption);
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

fn keeps_columns(node: &CatalogAction) -> bool {
    is_table_step(node)
        && matches!(
            node.id,
            predicate::FILTER_ID | predicate::VALIDATE_ID | sort_binding::SORT_ID | dedup::ID
        )
}

/// Whether the steps of this workflow name at least one column of this table.
pub fn recalls_columns(document: &WorkflowDocument, table: &Id) -> bool {
    recalled_tables(document).contains(table)
}

/// The tables that the steps of this workflow name a column of. This goes
/// through every step, so keep the answer while the document is the same.
pub fn recalled_tables(document: &WorkflowDocument) -> HashSet<Id> {
    let mut names = LearnedNames::default();
    names.learn(document);
    let readable = names
        .tables()
        .filter(|table| readable_table(document, table));
    readable.cloned().collect()
}

impl AuthoringMetadataProvider {
    /// Find the columns of one step. The exact identity goes first. A step
    /// from before a reopening has an older one and is found by its own name,
    /// as in a run, but only if that name fits exactly one column.
    pub(super) fn find_saved(&self, step: &[ColumnRef]) -> Vec<SavedColumn> {
        let find = |key: &ColumnRef| {
            let table = &key.table_id;
            let Some(schema) = self.tables.get(table) else {
                return SavedColumn::Missing;
            };
            match self.find_place(table, schema, key, step) {
                Place::At(place) => reference(self, table, schema, &schema.columns()[place])
                    .map_or(SavedColumn::Missing, SavedColumn::Found),
                Place::Missing => SavedColumn::Missing,
                Place::Ambiguous => SavedColumn::Ambiguous,
            }
        };
        step.iter().map(find).collect()
    }

    /// Where the column of this key is in a schema of its table.
    pub(super) fn find_place(
        &self,
        table: &Id,
        schema: &TableMetadata,
        key: &ColumnRef,
        step: &[ColumnRef],
    ) -> Place {
        let live = |column: &ColumnMetadata| reference(self, table, schema, column);
        let columns = || {
            let all = schema.columns().iter().enumerate();
            all.filter(|(_, c)| c.spec().available)
        };
        let same = |(_, c): &(usize, &ColumnMetadata)| live(c).is_some_and(|c| c.same_column(key));
        if let Some((place, _)) = columns().find(same) {
            return Place::At(place);
        }
        let Some(name) = key.saved_name() else {
            return Place::Missing;
        };
        let named: Vec<_> = columns()
            .filter(|(_, c)| c.spec().caption == name)
            .collect();
        // The columns were edited since, but this one is still there.
        let same_id = named.iter().find(|(_, c)| {
            key.provider_id == self.provider_id.as_str() && key.issued() == c.id().as_str()
        });
        if let Some((place, _)) = same_id {
            return Place::At(*place);
        }
        // Within one step an identity has one name, and a name one identity.
        let contradicted = || {
            step.iter().any(|other| {
                other.same_snapshot(key)
                    && other
                        .saved_name()
                        .is_some_and(|said| (other.issued() == key.issued()) != (said == name))
            })
        };
        match named.as_slice() {
            [] => Place::Missing,
            [(place, _)] if !contradicted() => Place::At(*place),
            _ => Place::Ambiguous,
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
        self.install_columns(session, |attachment, document| {
            attachment.add_recalled_columns(document, session, edited)
        })
    }

    /// Make columns known that the user gave earlier in this session, by hand
    /// or by choosing a file, after an edit that the live columns did not
    /// follow. Every column is issued anew. A saved step finds its own ones by
    /// name, as after a reopening. A table that needs no definition any more
    /// is left out. `None` if nothing is left, or if this draft has live
    /// columns already.
    pub fn define_columns_again<'c>(
        &mut self,
        session: &Rc<()>,
        definitions: impl IntoIterator<Item = (&'c Id, &'c [ColumnSpec])>,
    ) -> Option<NativeSortSchemaAttachment> {
        self.install_columns(session, |attachment, document| {
            for (table, columns) in definitions {
                let given = definable_table(document, table)
                    && validate_schema_definition(columns).is_ok()
                    && attachment
                        .authority
                        .issuer
                        .register_schema(document, session, table, columns.to_vec())
                        .is_ok();
                if given && attachment.original.is_none() {
                    attachment.original = Some(table.clone());
                }
            }
            if attachment.original.is_some() {
                attachment.settle(document);
            }
            attachment.original.is_some()
        })
    }

    /// `fill` gives a new attachment its columns, and says whether it did.
    fn install_columns(
        &mut self,
        session: &Rc<()>,
        fill: impl FnOnce(&mut NativeSortSchemaAttachment, &WorkflowDocument) -> bool,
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
        if !fill(&mut attachment, document) {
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
        let step = edited.and_then(|id| saved::columns_of(document, id));
        for column in step.iter().flatten().rev() {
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
            .filter(|step| is_table_step(step.node))
            .flat_map(|step| step.node.bindings.outputs.values())
            .collect();
        let mut added = false;
        for (table, _) in self.learned.tables.clone() {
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
        saved::columns_of(document, id).is_some_and(|columns| columns.iter().any(lacks))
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
            let tables = self.learned.tables();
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
