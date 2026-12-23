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

/// The names that the steps of a workflow save for each table, in the order of
/// the steps.
#[derive(Default)]
pub(super) struct RecalledNames(Vec<(Id, Vec<String>)>);

impl RecalledNames {
    pub(super) fn of(document: &WorkflowDocument) -> Self {
        let mut found = Vec::new();
        steps(document.body().iter().collect(), &mut found);
        let mut names = Self::default();
        let mut writers: HashMap<&Id, usize> = HashMap::new();
        for node in &found {
            for output in node.bindings.outputs.values() {
                *writers.entry(output).or_default() += 1;
            }
            names.add_step(&saved::references(node).unwrap_or_default());
        }
        // These steps pass every column on, so a name in the result is also a
        // name in the source. A table with two writers does not tell which.
        for node in found.iter().rev().filter(|node| keeps_columns(node)) {
            let Some(source) = variable(node, "table") else {
                continue;
            };
            for output in node.bindings.outputs.values() {
                if writers.get(output) == Some(&1) {
                    names.pass_on(output, source);
                }
            }
        }
        names
    }

    fn add_step(&mut self, columns: &[ColumnRef]) {
        let mut seen: Vec<&ColumnRef> = Vec::new();
        for column in columns {
            let Some(name) = column.saved_name() else {
                continue;
            };
            if seen.contains(&column) {
                continue;
            }
            seen.push(column);
            // Two columns of one name in one step are two columns.
            let count = seen
                .iter()
                .filter(|other| other.same_snapshot(column) && other.saved_name() == Some(name))
                .count();
            self.at_least(&column.table_id, name, count);
        }
    }

    fn at_least(&mut self, table: &Id, name: &str, count: usize) {
        let index = self
            .0
            .iter()
            .position(|(id, _)| id == table)
            .unwrap_or_else(|| {
                self.0.push((table.clone(), Vec::new()));
                self.0.len() - 1
            });
        let names = &mut self.0[index].1;
        let known = names.iter().filter(|known| *known == name).count();
        let room = MAX_COLUMNS - names.len();
        names.extend(std::iter::repeat_n(
            name.to_owned(),
            count.saturating_sub(known).min(room),
        ));
    }

    fn pass_on(&mut self, from: &Id, to: &Id) {
        let names = self.get(from).to_vec();
        for name in &names {
            let count = names.iter().filter(|other| *other == name).count();
            self.at_least(to, name, count);
        }
    }

    pub(super) fn get(&self, table: &Id) -> &[String] {
        self.0
            .iter()
            .find(|(id, _)| id == table)
            .map_or(&[], |(_, names)| names)
    }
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
    readable_table(document, table) && !RecalledNames::of(document).get(table).is_empty()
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
        let document = self.editor.document();
        if self.native_sort_define.occupied_at(document) {
            return None;
        }
        let names = RecalledNames::of(document);
        let known = |scope: Option<Scope>| {
            names.0.iter().map(|(id, _)| id).find(|id| {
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
        if !attachment.add_recalled_columns(document, session) {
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
    pub fn add_recalled_columns(&mut self, document: &WorkflowDocument, session: &Rc<()>) -> bool {
        if self
            .authority
            .issuer
            .check_session(document, session)
            .is_err()
        {
            return false;
        }
        self.recalled_names = RecalledNames::of(document);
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
            let names: Vec<_> = self
                .recalled_names
                .0
                .iter()
                .filter(|(table, _)| results.contains(table) == derived)
                .cloned()
                .collect();
            for (table, names) in names {
                let specs: Vec<_> = names.iter().map(|name| text(name)).collect();
                if self
                    .authority
                    .issuer
                    .register_schema(document, session, &table, specs)
                    .is_ok()
                {
                    self.recalled.insert(table.clone());
                    self.partial.insert(table);
                    added = true;
                }
            }
            if !derived {
                self.derive_step_schemas(document);
            }
        }
        if added {
            self.invalidate_sort_visits();
        }
        added
    }

    /// The workflow Input, or the first table, that a new step reads.
    pub fn table(&self) -> &Id {
        &self.table
    }

    /// Whether the known columns of this table are only those that the steps
    /// of the workflow name. The table can have more.
    pub fn only_recalled(&self, table: &Id) -> bool {
        self.partial.contains(table)
    }

    /// What the columns of one saved step mean now, in the same order.
    pub fn find_saved_columns(&self, step: &[ColumnRef]) -> Vec<SavedColumn> {
        self.authority.issuer.find_saved(step)
    }
}
