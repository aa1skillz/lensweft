//! Session-only Define Columns attachment and native table Properties.
use std::rc::Rc;

use lensweft_editor::Id;
use lensweft_editor::workflow::column_identity::{
    ColumnRef,
    authoring_provider::{NativeSortSchemaAttachment, recalls_columns},
};

use super::{DraftPin, Studio};

#[path = "tabular_authoring/define_columns.rs"]
pub(super) mod define_columns;
#[path = "tabular_authoring/saved.rs"]
pub(super) mod saved;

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

    /// Whether the columns of this table are known, or the steps of this
    /// workflow name at least one of them.
    fn table_is_known(&self, table: &Id) -> bool {
        self.table_is_defined(table)
            || self
                .document
                .editable()
                .is_some_and(|draft| recalls_columns(draft.document(), table))
    }

    /// Make the columns that the saved steps name known for this session, if
    /// `table` has none yet. The workflow and its history stay as they are,
    /// and columns that are known already are kept.
    /// The names of the step being edited, if any, are never left out.
    pub(super) fn recall_columns(&mut self, table: &Id, edited: Option<&Id>) {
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
        if let Some(attached) = self.tabular_metadata.as_mut().filter(|_| live) {
            attached.attachment.add_recalled_columns(
                draft.document(),
                &self.document_session,
                edited,
            );
            attached.lease = Rc::new(());
        } else {
            // What is left belongs to another state of the draft. It is of no
            // use, but it would keep its place until it is dropped.
            self.tabular_metadata = None;
            self.tabular_metadata = draft
                .workflow_draft_mut()
                .recall_columns_for_step(&self.document_session, edited)
                .map(|attachment| AttachedTabularMetadata {
                    pin,
                    lease: Rc::new(()),
                    table: attachment.table().clone(),
                    attachment,
                    native_definitions: Default::default(),
                });
            self.looked = self
                .tabular_metadata
                .as_ref()
                .map(|attached| (attached.lease.clone(), self.known_columns.0.len()));
        }
        self.remember_columns();
    }

    /// A form that recalled the columns closes. If nothing was applied, the
    /// session is again as it was before the form opened.
    pub(super) fn forget_look(&mut self) {
        let Some((lease, known)) = self.looked.take() else {
            return;
        };
        let unused = |attached: &AttachedTabularMetadata| Rc::ptr_eq(&attached.lease, &lease);
        if self.tabular_metadata.as_ref().is_some_and(unused) {
            self.tabular_metadata = None;
            self.known_columns.0.truncate(known);
        }
    }

    /// Whether the steps of the workflow, and no file or user, tell a column
    /// of one of these tables.
    pub(super) fn only_recalled<'a>(&self, tables: impl IntoIterator<Item = &'a Id>) -> bool {
        tables.into_iter().any(|table| {
            self.tabular_metadata
                .as_ref()
                .filter(|attached| attached.pin.matches(self))
                .is_none_or(|attached| {
                    attached.attachment.told_by_steps(table) || !self.table_is_defined(table)
                })
        })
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
