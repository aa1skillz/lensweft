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
    derived::{is_table_step, reference, steps, text, variable},
    AuthoringMetadataProvider, ColumnMetadata, ColumnSpec, NativeSortDefineState,
    NativeSortSchemaAttachment, MAX_COLUMNS,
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

/// The names that the steps of a workflow save for each table, in the order of
/// the steps.
#[derive(Default)]
pub(super) struct RecalledNames {
    tables: Vec<(Id, Vec<String>)>,
    /// A table had more names than a definition can hold.
    cut: bool,
}

impl RecalledNames {
    /// In the order of the steps. If not all names fit, those of the step
    /// being edited go first.
    pub(super) fn of(document: &WorkflowDocument, edited: Option<&Id>) -> Self {
        let mut found = Vec::new();
        steps(document.body().iter().collect(), &mut found);
        let edited: Vec<_> = edited
            .and_then(|id| step(document, id))
            .and_then(saved::references)
            .unwrap_or_default();
        let columns: Vec<_> = found
            .iter()
            .flat_map(|node| saved::references(node).unwrap_or_default())
            .collect();
        let mut writers: HashMap<&Id, usize> = HashMap::new();
        for output in found.iter().flat_map(|node| node.bindings.outputs.values()) {
            *writers.entry(output).or_default() += 1;
        }
        // These steps pass every column on, so a name in the result is also a
        // name in the source. A table with two writers does not tell which.
        let passed: Vec<_> = found
            .iter()
            .rev()
            .filter(|node| keeps_columns(node))
            .filter_map(|node| Some((node, variable(node, "table")?)))
            .flat_map(|(node, source)| node.bindings.outputs.values().map(move |to| (to, source)))
            .filter(|(result, _)| writers.get(result) == Some(&1))
            .collect();
        let same_name = same_name_counts(&columns);
        let collect = |order: &[&[ColumnRef]]| {
            let mut names = Self::default();
            for columns in order {
                for column in *columns {
                    if let Some(name) = column.saved_name() {
                        let count = same_name.get(&(&column.table_id, name)).copied();
                        names.at_least(&column.table_id, name, count.unwrap_or(1));
                    }
                }
                for (result, source) in &passed {
                    names.pass_on(result, source);
                }
            }
            names
        };
        let names = collect(&[&columns]);
        if names.cut && !edited.is_empty() {
            return collect(&[&edited, &columns]);
        }
        names
    }

    fn at_least(&mut self, table: &Id, name: &str, count: usize) {
        let index = self
            .tables
            .iter()
            .position(|(id, _)| id == table)
            .unwrap_or_else(|| {
                self.tables.push((table.clone(), Vec::new()));
                self.tables.len() - 1
            });
        let names = &mut self.tables[index].1;
        let known = names.iter().filter(|known| *known == name).count();
        let more = count.saturating_sub(known);
        let room = MAX_COLUMNS - names.len();
        self.cut |= more > room;
        names.extend(std::iter::repeat_n(name.to_owned(), more.min(room)));
    }

    fn pass_on(&mut self, from: &Id, to: &Id) {
        let names = self.get(from).to_vec();
        for name in &names {
            let count = names.iter().filter(|other| *other == name).count();
            self.at_least(to, name, count);
        }
    }

    pub(super) fn get(&self, table: &Id) -> &[String] {
        self.tables
            .iter()
            .find(|(id, _)| id == table)
            .map_or(&[], |(_, names)| names)
    }

    /// Add the names of this table that its known columns do not have.
    /// Returns whether there were any.
    pub(super) fn complete(&self, table: &Id, columns: &mut Vec<ColumnSpec>) -> bool {
        let names = self.get(table);
        let mut known: Vec<_> = columns.iter().map(|c| c.caption.clone()).collect();
        let mut added = false;
        for name in names {
            if let Some(index) = known.iter().position(|known| known == name) {
                known.swap_remove(index);
            } else {
                columns.push(text(name));
                added = true;
            }
        }
        if columns.len() > MAX_COLUMNS {
            // The columns that a step uses stay.
            columns.sort_by_key(|column| !names.contains(&column.caption));
            columns.truncate(MAX_COLUMNS);
        }
        added
    }
}

/// How many different columns of a table have this name, in the one schema
/// that has the most of them. Each reopening issues new identities for the
/// same columns, so two schemas do not add up.
fn same_name_counts(columns: &[ColumnRef]) -> HashMap<(&Id, &str), usize> {
    let mut issued: HashMap<_, HashSet<&str>> = HashMap::new();
    for column in columns {
        if let Some(name) = column.saved_name() {
            let schema = (&column.provider_id, &column.schema_id);
            issued
                .entry((&column.table_id, name, schema))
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
    readable_table(document, table) && !RecalledNames::of(document, None).get(table).is_empty()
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
        let names = RecalledNames::of(document, None);
        let known = |scope: Option<Scope>| {
            names.tables.iter().map(|(id, _)| id).find(|id| {
                readable_table(document, id)
                    && scope.is_none_or(|scope| {
                        document
                            .variables()
                            .iter()
                            .any(|v| &v.id == *id && v.scope == scope)
                    })
            })
        };
        let table = known(Some(Scope::Input)).or_else(|| known(None))?.clone();
        let issuer = AuthoringMetadataProvider::new(document, Rc::clone(session)).ok()?;
        let installation = Arc::new(());
        let mut attachment = NativeSortSchemaAttachment::from_issuer(
            issuer,
            document.id().clone(),
            table,
            Arc::clone(&installation),
        );
        attachment.from_recall = true;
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

impl NativeSortSchemaAttachment {
    /// Give each table without known columns the ones that saved steps name.
    /// Known columns stay as they are. Returns whether a table got columns.
    pub fn add_recalled_columns(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        edited: Option<&Id>,
    ) -> bool {
        if self
            .authority
            .issuer
            .check_session(document, session)
            .is_err()
        {
            return false;
        }
        if edited.is_some_and(|step| self.lacks_names_of(document, step)) {
            // Make room. The user has changed none of these tables.
            for table in self.recalled.intersection(&self.told) {
                self.authority.issuer.tables.remove(table);
                self.derived.remove(table);
            }
        }
        self.edited = edited.cloned();
        let names = RecalledNames::of(document, edited);
        self.cut = names.cut;
        let mut results = HashSet::new();
        let mut found = Vec::new();
        steps(document.body().iter().collect(), &mut found);
        for node in found.iter().filter(|node| is_table_step(node)) {
            results.extend(node.bindings.outputs.values());
        }
        // The columns of a result follow from its source where that is known,
        // and only otherwise from what later steps say about it.
        let mut added = false;
        for derived in [false, true] {
            for (table, names) in &names.tables {
                if results.contains(table) != derived {
                    continue;
                }
                let specs: Vec<_> = names.iter().map(|name| text(name)).collect();
                if self
                    .authority
                    .issuer
                    .register_schema(document, session, table, specs)
                    .is_ok()
                {
                    self.recalled.insert(table.clone());
                    self.partial.insert(table.clone());
                    self.told.insert(table.clone());
                    added = true;
                }
            }
            self.derive_step_schemas(document);
        }
        if added {
            self.invalidate_sort_visits();
        }
        added
    }

    /// Whether a name of this step was left out, because the steps name more
    /// columns of one table than a definition can hold.
    pub fn lacks_names_of(&self, document: &WorkflowDocument, id: &Id) -> bool {
        let named = |column: &ColumnRef| {
            let Some(name) = column.saved_name() else {
                return true;
            };
            let known = self.authority.issuer.tables.get(&column.table_id);
            !self.told.contains(&column.table_id)
                || known.is_some_and(|t| t.columns().iter().any(|c| c.spec().caption == name))
        };
        self.cut
            && step(document, id)
                .and_then(saved::references)
                .is_some_and(|columns| !columns.iter().all(named))
    }

    /// Undo has brought back a definition that nobody but the steps of the
    /// workflow gave.
    pub fn restore_recalled(&mut self, document: &WorkflowDocument, table: &Id) {
        if self.authority.issuer.tables.contains_key(table) {
            self.partial.insert(table.clone());
            self.told.insert(table.clone());
            self.derive_step_schemas(document);
            self.invalidate_sort_visits();
        }
    }

    /// The workflow Input, or the first table, that a new step reads.
    pub fn table(&self) -> &Id {
        &self.table
    }

    /// Whether the steps of the workflow, and no file or user, tell at least
    /// some of the known columns of this table.
    pub fn told_by_steps(&self, table: &Id) -> bool {
        self.told.contains(table)
    }

    /// What the columns of one saved step mean now, in the same order.
    pub fn find_saved_columns(&self, step: &[ColumnRef]) -> Vec<SavedColumn> {
        self.authority.issuer.find_saved(step)
    }
}
