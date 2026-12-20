//! Private, session-only Define Columns attachment. No Factory or generic reopen.
use std::rc::Rc;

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
