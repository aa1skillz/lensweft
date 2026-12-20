//! Private, session-only Define Columns attachment. No Factory or generic reopen.
use std::rc::Rc;

use lensweft_editor::Id;
use lensweft_editor::workflow::column_identity::authoring_provider::NativeSchemaMetadata;

use super::{DraftPin, Studio};

#[path = "tabular_authoring/define_columns.rs"]
pub(super) mod define_columns;

pub(super) struct AttachedTabularMetadata {
    pin: DraftPin,
    lease: Rc<()>,
    metadata: NativeSchemaMetadata,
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
            .metadata
            .schema(draft.document(), &self.document_session, table)
            .ok()
            .map(|schema| schema.columns().len())
    }
}
