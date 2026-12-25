//! Session-only Define Columns attachment and native table Properties.
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use lensweft_editor::Id;
use lensweft_editor::workflow::column_identity::{
    ColumnRef,
    authoring_provider::{BeforeLook, NativeSortSchemaAttachment, recalled_tables},
    definable_table,
};

use super::{DraftPin, Studio};

#[path = "tabular_authoring/define_columns.rs"]
pub(super) mod define_columns;
#[path = "tabular_authoring/given.rs"]
pub(super) mod given;
#[path = "tabular_authoring/saved.rs"]
pub(super) mod saved;
#[path = "tabular_authoring/typed.rs"]
mod typed;
pub(super) use typed::if_rules_lines;

pub(super) struct AttachedTabularMetadata {
    pub(super) pin: DraftPin,
    pub(super) lease: Rc<()>,
    // The first table defined. A new step offers it when no earlier step
    // writes a table with known columns.
    pub(super) table: Id,
    // Only an accepted Define, or the names in the saved steps of this very
    // draft, install this issuer.
    pub(super) attachment: NativeSortSchemaAttachment,
    native_definitions: define_columns::NativeDefinitions,
}

/// The tables that the steps of one state of the draft name a column of.
pub(super) type NamedTables = RefCell<Option<(DraftPin, HashSet<Id>)>>;

/// What an open form has changed by looking at the names of the workflow.
/// `lease` is that of the columns it found: an edit that uses them rotates it.
pub(super) struct Look {
    lease: Rc<()>,
    known: usize,
    /// `None` if there were no live columns.
    before: Option<BeforeLook>,
}

/// The caption behind each column identity issued since this file was opened.
/// A run needs it for a name that is too long to be saved with its step.
#[derive(Default)]
pub(super) struct KnownColumns(Vec<(ColumnRef, String)>);

impl Studio {
    /// Whether the columns of this table are known in this session.
    fn table_is_defined(&self, table: &Id) -> bool {
        self.tabular_metadata
            .as_ref()
            .filter(|attached| attached.pin.matches(self))
            .zip(self.document.editable())
            .is_some_and(|(attached, draft)| {
                attached
                    .attachment
                    .describe_schema(draft.document(), &self.document_session, table)
                    .is_ok()
            })
    }

    /// Whether the steps of this workflow name a column of this table. Every
    /// frame asks, so the answer is kept while the draft is the same.
    fn table_is_named(&self, table: &Id) -> bool {
        let Some(draft) = self.document.editable() else {
            return false;
        };
        let mut named = self.named_tables.borrow_mut();
        let current = named.as_ref().is_some_and(|(pin, _)| pin.matches(self));
        if !current {
            *named = Some((
                DraftPin::for_draft(&self.document_session, draft),
                recalled_tables(draft.document()),
            ));
        }
        named
            .as_ref()
            .is_some_and(|(_, tables)| tables.contains(table))
    }

    /// Whether the columns of this table are known, or the steps of this
    /// workflow name at least one of them.
    pub(super) fn table_is_known(&self, table: &Id) -> bool {
        self.table_is_defined(table) || self.table_is_named(table) || self.columns_were_given(table)
    }

    /// Make the columns that the saved steps name known for this session, if
    /// `table` has none yet. The workflow and its history stay as they are,
    /// and columns that are known already are kept.
    /// The names of the step being edited, if any, are never left out.
    pub(super) fn recall_columns(&mut self, table: &Id, edited: Option<&Id>) {
        self.restore_columns();
        let short = edited
            .zip(self.tabular_metadata.as_ref())
            .zip(self.document.editable())
            .is_some_and(|((step, attached), draft)| {
                attached.attachment.lacks_names_of(draft.document(), step)
            });
        if (self.table_is_defined(table) && !short) || !self.table_is_known(table) {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let live = self
            .tabular_metadata
            .as_ref()
            .is_some_and(|attached| attached.pin.matches(self));
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let known = self.known_columns.0.len();
        let before = if let Some(attached) = self.tabular_metadata.as_mut().filter(|_| live) {
            let before = attached.attachment.before_look();
            attached.attachment.add_recalled_columns(
                draft.document(),
                &self.document_session,
                edited,
            );
            attached.lease = Rc::new(());
            Some(before)
        } else {
            // What is left belongs to another state of the draft. It is of no
            // use, but it would keep its place until it is dropped.
            self.tabular_metadata = None;
            let attachment = draft
                .workflow_draft_mut()
                .recall_columns_for_step(&self.document_session, edited);
            self.tabular_metadata = attachment.map(|attachment| AttachedTabularMetadata {
                pin,
                lease: Rc::new(()),
                table: attachment.table(draft.document()).unwrap_or(table).clone(),
                attachment,
                native_definitions: Default::default(),
            });
            None
        };
        self.looked = self.tabular_metadata.as_ref().map(|attached| Look {
            lease: attached.lease.clone(),
            known,
            before,
        });
        self.remember_columns();
    }

    /// A form that recalled the columns closes. If nothing was applied, the
    /// session is again as it was before the form opened.
    pub(super) fn forget_look(&mut self) {
        let Some(look) = self.looked.take() else {
            return;
        };
        let unused =
            |attached: &&mut AttachedTabularMetadata| Rc::ptr_eq(&attached.lease, &look.lease);
        if let Some(attached) = self.tabular_metadata.as_mut().filter(unused) {
            if let Some(before) = look.before {
                attached.attachment.cancel_look(before);
                attached.lease = Rc::new(());
            } else {
                self.tabular_metadata = None;
            }
            self.known_columns.0.truncate(look.known);
        }
    }

    /// Whether the steps of the workflow, and no file or user, tell a column
    /// of one of these tables.
    pub(super) fn only_recalled<'a>(&self, tables: impl IntoIterator<Item = &'a Id>) -> bool {
        tables.into_iter().any(|table| {
            self.tabular_metadata
                .as_ref()
                .filter(|attached| attached.pin.matches(self))
                .map_or_else(
                    || self.not_given(table),
                    |attached| {
                        attached.attachment.told_by_steps(table) || !self.table_is_defined(table)
                    },
                )
        })
    }

    /// Nothing live says where the columns come from. The result of a step has
    /// its columns from other tables, so it is only certain without any file.
    fn not_given(&self, table: &Id) -> bool {
        let source = self
            .document
            .editable()
            .is_some_and(|draft| definable_table(draft.document(), table));
        !self.columns_were_given(table) && (source || self.nothing_was_given())
    }

    /// Call after each change of the live columns, before an identity retires.
    fn remember_columns(&mut self) {
        let Some(attached) = &self.tabular_metadata else {
            return;
        };
        for (column, caption) in attached.attachment.column_captions() {
            if !self
                .known_columns
                .0
                .iter()
                .any(|(known, _)| known == &column)
            {
                self.known_columns.0.push((column, caption));
            }
        }
    }

    pub(super) fn run_columns(&self) -> Vec<(ColumnRef, String)> {
        self.known_columns.0.clone()
    }

    pub(super) fn known_column_count(&self) -> usize {
        self.known_columns.0.len()
    }

    /// UI status only, with no new handle, issuer, column identity or row read.
    /// Native schema access validates the current exact Input table and pin.
    pub(super) fn live_input_schema_column_count(&self, table: &Id) -> Option<usize> {
        self.define_columns_visit()?;
        let draft = self.document.editable()?;
        let attached = self
            .tabular_metadata
            .as_ref()
            .filter(|a| a.pin.matches(self))?;
        attached
            .attachment
            .describe_schema(draft.document(), &self.document_session, table)
            .ok()
            .map(|schema| schema.columns().len())
    }
}

// Number before the caption so even long identical captions remain
// distinguishable when the row truncates. Only the exact reference is stored.
pub(super) fn text_choices(
    proof: &lensweft_editor::workflow::column_identity::AuthenticatedSchema<'_>,
    locale: crate::catalog::Locale,
) -> Option<
    Vec<(
        lensweft_editor::workflow::column_identity::ColumnRef,
        String,
    )>,
> {
    let choices = proof.text_column_choices().ok()?;
    Some(
        choices
            .iter()
            .enumerate()
            .map(|(index, choice)| {
                (
                    choice.reference().clone(),
                    format!("{} · {}", locale.quantity(index + 1), choice.caption()),
                )
            })
            .collect(),
    )
}
