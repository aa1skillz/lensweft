//! Private, session-only Define Columns attachment. No Factory or generic reopen.
use std::rc::Rc;

use lensweft_editor::Id;
use lensweft_editor::workflow::column_identity::authoring_provider::NativeSortSchemaAttachment;

use super::{DraftPin, Studio};

#[path = "tabular_authoring/define_columns.rs"]
pub(super) mod define_columns;
#[path = "tabular_authoring/saved.rs"]
pub(super) mod saved;

pub(super) struct AttachedTabularMetadata {
    pub(super) pin: DraftPin,
    pub(super) lease: Rc<()>,
    // Only this original Input table may lend Sort proof, even when the
    // same publisher describes other declared Input tables.
    pub(super) table: Id,
    // Only the accepted Variables Define transaction installs this issuer.
    pub(super) attachment: NativeSortSchemaAttachment,
    native_definitions: define_columns::NativeDefinitions,
}

impl Studio {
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
