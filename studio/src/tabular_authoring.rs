//! Session-only Define Columns attachment and native table Properties.
use std::rc::Rc;

use lensweft_editor::Id;
use lensweft_editor::workflow::column_identity::{
    ColumnRef, authoring_provider::NativeSortSchemaAttachment,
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
    // Only the accepted Variables Define transaction installs this issuer.
    pub(super) attachment: NativeSortSchemaAttachment,
    native_definitions: define_columns::NativeDefinitions,
}

/// The caption behind each column identity issued since this file was opened.
/// A saved table step stores identities only, so a run needs these names.
#[derive(Default)]
pub(super) struct KnownColumns(Vec<(ColumnRef, String)>);

impl Studio {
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
