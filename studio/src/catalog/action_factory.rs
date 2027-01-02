//! A read-only projection of the existing Studio catalog's authoring surface.
//! Catalog membership is not visibility, binding-form support, or run authority.

use lensweft_catalog::{
    Availability, Entry as Descriptor, Field, FieldType, Kind, Role,
    SYSTEM_CONFIRM_AUTHORING_VERSION, SYSTEM_CONFIRM_ID, resolve,
};

use lensweft_catalog::{FILE_RENAME_AUTHORING_VERSION, FILE_RENAME_ID};
use lensweft_editor::{Action, Bindings, Id, Input, Variable};
use lensweft_runtime::portable_text::MAX_TEXT_BYTES;

use super::{BUSINESS_ID, ENVIRONMENT_ID, Msg, NOTIFY_ID, binding_label, registered_entry};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ActionIdentity<'a> {
    pub id: &'a str,
    pub version: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FieldIdentity<'a> {
    pub action: ActionIdentity<'a>,
    pub role: &'a Role,
    pub key: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CatalogAuthoring {
    /// The existing Studio catalog does not offer insertion for this action.
    NotOffered,
    /// The existing Studio catalog offers insertion outside the binding form.
    Dedicated,
    BindingForm,
    /// Explicit initial insertion only; existing nodes have their own Properties.
    BindingFormInsertOnly,
}

pub(crate) struct FieldPresentation {
    pub identity: FieldIdentity<'static>,
    pub descriptor: &'static Field,
    pub label: Msg,
}

/// Existing exact Workflow Input and whether a different declaration is
/// eligible on the same row. Does not stage, choose or change a binding.
pub(crate) struct SavedWorkflowInput<'vars> {
    pub incumbent: &'vars Variable,
    pub has_alternative: bool,
}

pub(crate) struct ActionPresentation {
    pub identity: ActionIdentity<'static>,
    pub descriptor: &'static Descriptor,
    /// An entry exists in Studio's list, not necessarily in a particular query's results.
    pub listed_in_studio: bool,
    pub authoring: CatalogAuthoring,
    fields: Vec<FieldPresentation>,
}

impl ActionPresentation {
    /// Existing form rows only, in original descriptor order. Never adds a binding mode.
    pub fn fields(&self) -> &[FieldPresentation] {
        &self.fields
    }

    /// Find a unique row only under its exact action, version, role, and key.
    /// This is not a check of document state or permission to apply a change.
    pub fn field(&self, identity: FieldIdentity<'_>) -> Option<&FieldPresentation> {
        let mut matches = self
            .fields
            .iter()
            .filter(|field| field.identity == identity);
        let unique = matches.next()?;
        matches.next().is_none().then_some(unique)
    }
    /// Project the selected declaration for this existing canonical output.
    /// Display only: this does not authorize or apply a document change.
    pub(crate) fn selected_writable_destination<'vars>(
        &self,
        field: &Field,
        variables: &'vars [Variable],
        selected: &Id,
    ) -> Option<&'vars Variable> {
        if field.role != Role::Output {
            return None;
        }
        self.selected_declared_reference(field, variables, selected)
    }

    pub(crate) fn selected_declared_reference<'vars>(
        &self,
        field: &Field,
        variables: &'vars [Variable],
        selected: &Id,
    ) -> Option<&'vars Variable> {
        let row = self.field(FieldIdentity {
            action: self.identity,
            role: &field.role,
            key: field.key,
        })?;
        if !std::ptr::eq(row.descriptor, field) {
            return None;
        }
        let mut exact = variables.iter().filter(|variable| &variable.id == selected);
        let only = exact.next()?;
        if exact.next().is_some() {
            return None;
        }
        if (self.identity.id, self.identity.version) == (super::SET_VARIABLE_ID, 1) {
            only.validate_set_variable_text_destination(row.descriptor)
                .ok()?;
        } else {
            only.validate_reference(row.descriptor).ok()?;
        }
        Some(only)
    }

    /// Revalidate a BrowserSession reference against the canonical input row.
    pub(crate) fn selected_browser_session_input<'vars>(
        &self,
        field: &Field,
        variables: &'vars [Variable],
        selected: &Id,
    ) -> Option<&'vars Variable> {
        if field.role != Role::VariableInput || field.ty != FieldType::BrowserSession {
            return None;
        }
        self.selected_declared_reference(field, variables, selected)
    }

    /// Revalidate a staged choice for this exact directed Workflow Input.
    pub(crate) fn selected_workflow_input<'vars>(
        &self,
        field: &Field,
        variables: &'vars [Variable],
        selected: &Id,
    ) -> Option<&'vars Variable> {
        if field.role != Role::Input {
            return None;
        }
        self.selected_declared_reference(field, variables, selected)
    }

    /// Resolve a required existing authored Workflow Input reference. A
    /// literal or the same key in outputs must never stand in for this row.
    pub(crate) fn bound_workflow_input<'vars>(
        &self,
        field: &Field,
        bindings: &Bindings,
        variables: &'vars [Variable],
    ) -> Option<&'vars Variable> {
        let Input::Variable(id) = bindings.inputs.get(field.key)? else {
            return None;
        };
        self.selected_workflow_input(field, variables, id)
    }

    pub(crate) fn saved_workflow_input<'vars>(
        &self,
        field: &Field,
        bindings: &Bindings,
        variables: &'vars [Variable],
    ) -> Option<SavedWorkflowInput<'vars>> {
        let incumbent = self.bound_workflow_input(field, bindings, variables)?;
        let has_alternative = variables.iter().any(|candidate| {
            candidate.id != incumbent.id
                && candidate.validate_reference(field).is_ok()
                && self
                    .selected_workflow_input(field, variables, &candidate.id)
                    .is_some()
        });
        Some(SavedWorkflowInput {
            incumbent,
            has_alternative,
        })
    }

    /// Keep projection and staged submissions on the same exact ordered
    /// descriptor pointers. Each profile still supplies its own signed rows
    /// after checking the exact action identity and Insert authoring mode.
    pub(crate) fn ordered_insert_projection<const N: usize>(
        &self,
        expected: [&'static Field; N],
    ) -> Option<[&'static Field; N]> {
        let projected: &[FieldPresentation; N] = self.fields().try_into().ok()?;
        Self::ordered_insert_submission(expected, projected.each_ref().map(|row| row.descriptor))
    }

    pub(crate) fn ordered_insert_submission<const N: usize>(
        expected: [&'static Field; N],
        submitted: [&Field; N],
    ) -> Option<[&'static Field; N]> {
        submitted
            .into_iter()
            .zip(expected)
            .all(|(row, canonical)| std::ptr::eq(row, canonical))
            .then_some(expected)
    }

    pub(crate) fn clipboard_read_insert_field(&self) -> Option<&'static Field> {
        if (self.identity.id, self.identity.version) != (super::CLIPBOARD_READ_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let [text] = self.ordered_insert_projection([super::clipboard_read_v1_field()?])?;
        Some(text)
    }

    pub(crate) fn clipboard_write_insert_field(&self) -> Option<&'static Field> {
        if (self.identity.id, self.identity.version) != (super::CLIPBOARD_WRITE_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let [text] = self.ordered_insert_projection([super::clipboard_write_v1_field()?])?;
        Some(text)
    }

    /// Prepare the exact inert write description without granting clipboard access.
    pub(crate) fn prepare_clipboard_write_insertion(
        &self,
        row: &Field,
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [text] =
            Self::ordered_insert_submission([self.clipboard_write_insert_field()?], [row])?;
        if bindings.inputs.len() != 1 || !bindings.outputs.is_empty() {
            return None;
        }
        self.validate_opaque_text_input(text, &bindings, variables)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(crate) fn set_variable_text_insert_fields(&self) -> Option<[&'static Field; 2]> {
        if (self.identity.id, self.identity.version) != (super::SET_VARIABLE_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(lensweft_editor::set_variable_text_fields()?)
    }

    pub(crate) fn extract_json_insert_fields(&self) -> Option<[&'static Field; 3]> {
        if (self.identity.id, self.identity.version) != (super::EXTRACT_JSON_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = super::extract_json_v1_fields()?;
        self.ordered_insert_projection(expected)
    }

    /// Exact existing inert Extract v1. Never evaluate the selector or read data.
    pub(crate) fn prepare_extract_json_insertion(
        &self,
        rows: [&Field; 3],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [value, path, output] =
            Self::ordered_insert_submission(self.extract_json_insert_fields()?, rows)?;
        if !matches!(bindings.inputs.get(value.key), Some(Input::Json(_)))
            || !matches!(bindings.inputs.get(path.key), Some(Input::Text(_)))
        {
            return None;
        }
        let selected = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, selected)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(crate) fn excel_create_file_insert_fields(&self) -> Option<[&'static Field; 5]> {
        if (self.identity.id, self.identity.version) != (super::EXCEL_CREATE_FILE_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(super::excel_create_file_v1_fields()?)
    }

    /// Canonical directed Insert only. All wire and scope checks remain in the Editor.
    pub(crate) fn prepare_excel_create_file_insertion(
        &self,
        rows: [&Field; 5],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        Self::ordered_insert_submission(self.excel_create_file_insert_fields()?, rows)?;
        Action::excel_create_file_v1(bindings, variables).ok()
    }

    pub(crate) fn excel_read_file_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if (self.identity.id, self.identity.version) != (super::EXCEL_READ_FILE_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(super::excel_read_file_v1_fields()?)
    }

    /// Earlier path sources must come from the Editor at the insertion slot.
    pub(crate) fn prepare_excel_read_file_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
        earlier_paths: &[&Id],
    ) -> Option<Action> {
        let [path, sheet, range, output] =
            Self::ordered_insert_submission(self.excel_read_file_insert_fields()?, rows)?;
        for field in [path, sheet, range] {
            match bindings.inputs.get(field.key) {
                Some(Input::Variable(id))
                    if !std::ptr::eq(field, path) || !earlier_paths.contains(&id) =>
                {
                    self.selected_declared_reference(field, variables, id)?;
                }
                Some(_) => (),
                None if !field.required => (),
                None => return None,
            }
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(crate) fn csv_write_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if (self.identity.id, self.identity.version) != (super::CSV_WRITE_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = super::csv_write_v1_fields()?;
        self.ordered_insert_projection(expected)
    }

    /// Bind exact existing declarations; the Editor alone admits the inert wire.
    pub(crate) fn prepare_csv_write_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
        earlier_tables: &[&Id],
    ) -> Option<Action> {
        let [table, path, _, output] =
            Self::ordered_insert_submission(self.csv_write_insert_fields()?, rows)?;
        let Input::Variable(table_id) = bindings.inputs.get(table.key)? else {
            return None;
        };
        if earlier_tables.contains(&table_id) {
            variables.iter().find(|variable| {
                &variable.id == table_id
                    && variable.ty == lensweft_editor::Scalar::DataTable
                    && variable.scope != lensweft_editor::Scope::Input
            })?;
        } else {
            self.selected_declared_reference(table, variables, table_id)?;
        }
        if let Some(Input::Variable(path_id)) = bindings.inputs.get(path.key) {
            self.selected_declared_reference(path, variables, path_id)?;
        }
        let selected = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, selected)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Exact approved Wait v2 row, never legacy unitless v1.
    pub(crate) fn wait_v2_insert_fields(&self) -> Option<[&'static Field; 1]> {
        if (self.identity.id, self.identity.version)
            != (
                lensweft_catalog::SYSTEM_WAIT_ID,
                lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
            )
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection([super::wait_v2_authoring_field()?])
    }

    pub(crate) fn prepare_wait_milliseconds_insertion(
        &self,
        rows: [&Field; 1],
        bindings: Bindings,
    ) -> Option<Action> {
        let [duration] = Self::ordered_insert_submission(self.wait_v2_insert_fields()?, rows)?;
        if bindings.inputs.len() != 1
            || !bindings.outputs.is_empty()
            || !matches!(bindings.inputs.get(duration.key), Some(Input::Duration(value))
                if value.milliseconds().is_some())
        {
            return None;
        }
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(crate) fn browser_insert_fields(&self) -> Option<Vec<&'static Field>> {
        let fields =
            lensweft_editor::workflow::browser::fields(self.identity.id, self.identity.version)?;
        (self.authoring == CatalogAuthoring::BindingForm
            && self.fields().len() == fields.len()
            && self
                .fields()
                .iter()
                .zip(fields)
                .all(|(row, field)| std::ptr::eq(row.descriptor, field)))
        .then(|| fields.iter().collect())
    }

    pub(crate) fn prepare_browser_insertion(
        &self,
        rows: &[&Field],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let expected = self.browser_insert_fields()?;
        if rows.len() != expected.len()
            || rows
                .iter()
                .zip(expected.iter())
                .any(|(actual, canonical)| !std::ptr::eq(*actual, *canonical))
        {
            return None;
        }
        match self.identity.id {
            super::BROWSER_LAUNCH_ID => {
                let session = bindings.outputs.get("session")?;
                self.selected_writable_destination(expected[2], variables, session)?;
                matches!(bindings.inputs.get("profile"), Some(Input::Text(value)) if !value.trim().is_empty())
                    .then_some(())?;
                matches!(bindings.inputs.get("headless"), Some(Input::Boolean(_))).then_some(())?;
            }
            super::BROWSER_NAVIGATE_ID | super::BROWSER_WAIT_ID | super::BROWSER_CLOSE_ID => {
                let session = bindings.inputs.get("session")?;
                let Input::Variable(session) = session else {
                    return None;
                };
                self.selected_browser_session_input(expected[0], variables, session)?;
            }
            super::BROWSER_GET_TEXT_ID | super::BROWSER_EXTRACT_TABLE_ID => {
                let session = bindings.inputs.get("session")?;
                let Input::Variable(session) = session else {
                    return None;
                };
                self.selected_browser_session_input(expected[0], variables, session)?;
                let output = bindings.outputs.get(expected[2].key)?;
                self.selected_writable_destination(expected[2], variables, output)?;
            }
            _ => return None,
        }
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Exact ZIP or PDF Merge Insert rows, bound to the registered identity.
    pub(crate) fn file_collection_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if self.identity.version != 1 || self.authoring != CatalogAuthoring::BindingFormInsertOnly {
            return None;
        }
        let expected = super::file_collection_v1_fields(self.identity.id)?;
        self.ordered_insert_projection(expected)
    }

    pub(crate) fn prepare_file_collection_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [_, _, _, output] =
            Self::ordered_insert_submission(self.file_collection_insert_fields()?, rows)?;
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        // Keep literal type, uniqueness, bytes, alias and policy checks in Editor.
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// The exact signed five fields for one approved inert PDF Insert profile.
    pub(crate) fn pdf_pages_insert_fields(&self) -> Option<[&'static Field; 5]> {
        if self.identity.version != 1 || self.authoring != CatalogAuthoring::BindingFormInsertOnly {
            return None;
        }
        let expected = super::pdf_pages_v1_fields(self.identity.id)?;
        self.ordered_insert_projection(expected)
    }

    pub(crate) fn prepare_pdf_pages_insertion(
        &self,
        rows: [&Field; 5],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [_, _, _, _, output] =
            Self::ordered_insert_submission(self.pdf_pages_insert_fields()?, rows)?;
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        // Editor revalidates the directed literal types, bounds and policy,
        // including Extract's byte-only comparison of the two FilePaths.
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Exact Rename v2 Insert rows, not a saved or filesystem action.
    pub(crate) fn rename_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if (self.identity.id, self.identity.version)
            != (FILE_RENAME_ID, FILE_RENAME_AUTHORING_VERSION)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = super::rename_v2_fields()?;
        self.ordered_insert_projection(expected)
    }

    pub(crate) fn prepare_rename_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [source, _, _, output] =
            Self::ordered_insert_submission(self.rename_insert_fields()?, rows)?;
        // This native offer only binds an existing Workflow Input FilePath.
        // The Editor's separate opaque FilePath wire contract is unchanged.
        let Input::Variable(source_id) = bindings.inputs.get(source.key)? else {
            return None;
        };
        self.selected_declared_reference(source, variables, source_id)?;
        let output_id = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, output_id)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Exact Confirm v2 metadata only; never author v1 or offer a saved edit.
    pub(crate) fn confirm_insert_fields(&self) -> Option<[&'static Field; 3]> {
        if (self.identity.id, self.identity.version)
            != (SYSTEM_CONFIRM_ID, SYSTEM_CONFIRM_AUTHORING_VERSION)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = super::confirm_v2_fields()?;
        self.ordered_insert_projection(expected)
    }

    /// Keep all validation and commit authority on the incumbent Editor path.
    pub(crate) fn prepare_confirm_insertion(
        &self,
        rows: [&Field; 3],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [message, _, output] =
            Self::ordered_insert_submission(self.confirm_insert_fields()?, rows)?;
        self.validate_opaque_text_input(message, &bindings, variables)?;
        let selected = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, selected)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Exact historical initial Date Add rows; never a saved or generic Edit All route.
    pub(crate) fn date_add_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if (self.identity.id, self.identity.version) != (super::DATE_ADD_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(super::date_add_v1_fields()?)
    }

    pub(crate) fn prepare_date_add_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [value, _, _, output] =
            Self::ordered_insert_submission(self.date_add_insert_fields()?, rows)?;
        match bindings.inputs.get(value.key)? {
            Input::Date(_) => (),
            Input::Variable(id) => {
                self.selected_declared_reference(value, variables, id)?;
            }
            _ => return None,
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Exact ordered Date Format v1 rows; no saved or generic Any mode.
    pub(crate) fn date_format_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if (self.identity.id, self.identity.version) != (super::DATE_FORMAT_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(super::date_format_v1_fields()?)
    }

    pub(crate) fn prepare_date_format_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [date, format, locale, output] =
            Self::ordered_insert_submission(self.date_format_insert_fields()?, rows)?;
        if !matches!(bindings.inputs.get(date.key), Some(Input::Date(_))) {
            return None;
        }
        self.validate_opaque_text_input(format, &bindings, variables)?;
        if bindings.inputs.contains_key(locale.key) {
            self.validate_opaque_text_input(locale, &bindings, variables)?;
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Exact ordered existing Date Parse v1 rows; never a saved binding route.
    pub(crate) fn date_parse_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if (self.identity.id, self.identity.version) != ("date.parse", 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = super::date_parse_v1_fields()?;
        self.ordered_insert_projection(expected)
    }

    /// Exact ordered Map Columns v1 Insert rows: input Table and output Table are distinct.
    pub(crate) fn map_columns_insert_fields(&self) -> Option<[&'static Field; 3]> {
        if (self.identity.id, self.identity.version) != ("data.map_columns", 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = super::map_columns_v1_fields()?;
        self.ordered_insert_projection(expected)
    }

    /// Initial Map Columns only: three ordered, directed references. No execution.
    pub(crate) fn prepare_map_columns_insert(
        &self,
        rows: [&Field; 3],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        self.map_columns_bound_destination(rows, &bindings, variables)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Reuse the incumbent directed declarations for saved Map authoring.
    pub(crate) fn map_columns_bound_destination<'binding>(
        &self,
        rows: [&Field; 3],
        bindings: &'binding Bindings,
        variables: &[Variable],
    ) -> Option<(&'static Field, &'binding Id)> {
        let [table, mapping, output] =
            Self::ordered_insert_submission(self.map_columns_insert_fields()?, rows)?;
        for field in [table, mapping] {
            let Input::Variable(selected) = bindings.inputs.get(field.key)? else {
                return None;
            };
            self.selected_declared_reference(field, variables, selected)?;
        }
        let selected = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, selected)?;
        Some((output, selected))
    }

    /// Existing opaque Text or exact declared Workflow Input; never writes a binding.
    pub(crate) fn validate_opaque_text_input(
        &self,
        field: &Field,
        bindings: &Bindings,
        variables: &[Variable],
    ) -> Option<()> {
        if field.role != Role::Input || field.ty != lensweft_catalog::FieldType::Text {
            return None;
        }
        let offered = self.field(FieldIdentity {
            action: self.identity,
            role: &field.role,
            key: field.key,
        })?;
        if !std::ptr::eq(offered.descriptor, field) {
            return None;
        }
        match bindings.inputs.get(field.key)? {
            Input::Text(_) => Some(()),
            Input::Variable(id) => self
                .selected_declared_reference(field, variables, id)
                .map(|_| ()),
            _ => None,
        }
    }

    /// Prepare only the exact initial Date Parse v1 contract, without evaluating Text.
    pub(crate) fn prepare_date_parse_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [source, format, timezone, output] =
            Self::ordered_insert_submission(self.date_parse_insert_fields()?, rows)?;
        self.validate_opaque_text_input(source, &bindings, variables)?;
        self.validate_opaque_text_input(format, &bindings, variables)?;
        if bindings.inputs.contains_key(timezone.key) {
            self.validate_opaque_text_input(timezone, &bindings, variables)?;
        }
        let selected = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, selected)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Initial authoring only. Never resolve the authored name or grant system.inspect.
    pub(crate) fn prepare_environment_insertion(
        &self,
        rows: [&Field; 2],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        if self.identity
            != (ActionIdentity {
                id: ENVIRONMENT_ID,
                version: 1,
            })
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let [name, output] = self.fields() else {
            return None;
        };
        if rows
            .iter()
            .zip([name, output])
            .any(|(&row, canonical)| !std::ptr::eq(row, canonical.descriptor))
        {
            return None;
        }
        match bindings.inputs.get(name.identity.key)? {
            Input::Text(_) => (),
            Input::Variable(id) => {
                self.selected_declared_reference(name.descriptor, variables, id)?;
            }
            _ => return None,
        }
        let selected = bindings.outputs.get(output.identity.key)?;
        self.selected_writable_destination(output.descriptor, variables, selected)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Prepare an inert notification draft step; never request notification access.
    pub(crate) fn prepare_notify_insertion(
        &self,
        rows: [&Field; 2],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        if (self.identity.id, self.identity.version) != (NOTIFY_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
            || !bindings.outputs.is_empty()
        {
            return None;
        }
        let expected = super::notify_v1_fields()?;
        for (row, field) in rows.into_iter().zip(expected) {
            if !std::ptr::eq(row, field)
                || matches!(bindings.inputs.get(field.key), Some(Input::Text(text))
                    if text.len() > MAX_TEXT_BYTES || text.trim().is_empty())
            {
                return None;
            }
            self.validate_opaque_text_input(field, &bindings, variables)?;
        }
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Construct an inert v1 draft action from the exact canonical input rows.
    pub(crate) fn prepare_business_insert(
        &self,
        rows: [&Field; 2],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        if (self.identity.id, self.identity.version) != (BUSINESS_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
            || !bindings.outputs.is_empty()
        {
            return None;
        }
        let [code, message] = self.fields() else {
            return None;
        };
        for (row, projected) in rows.into_iter().zip([code, message]) {
            let field = projected.descriptor;
            if !std::ptr::eq(row, field) {
                return None;
            }
            match bindings.inputs.get(field.key) {
                None if !field.required => (),
                Some(Input::Text(text))
                    if text.len() <= MAX_TEXT_BYTES
                        && (!field.required || !text.trim().is_empty()) => {}
                Some(Input::Variable(id)) => {
                    self.selected_declared_reference(field, variables, id)?;
                }
                _ => return None,
            }
        }
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }
}

// Preserve the existing projected rows and their order, but do not give
// Insert/Edit All an ambiguous list when Single would refuse the same identity.
fn project_form_fields(
    action: ActionIdentity<'static>,
    descriptors: impl Iterator<Item = &'static Field>,
) -> Option<Vec<FieldPresentation>> {
    let mut fields = Vec::<FieldPresentation>::new();
    for descriptor in descriptors {
        let identity = FieldIdentity {
            action,
            role: &descriptor.role,
            key: descriptor.key,
        };
        if fields.iter().any(|field| field.identity == identity) {
            return None;
        }
        fields.push(FieldPresentation {
            identity,
            descriptor,
            label: binding_label(action.id, descriptor)?,
        });
    }
    Some(fields)
}

pub(crate) fn present(identity: ActionIdentity<'_>) -> Result<ActionPresentation, Availability> {
    let descriptor = resolve(identity.id, Some(identity.version))?;
    let Kind::Action(action) = &descriptor.kind else {
        return Err(Availability::Structural);
    };
    let identity = ActionIdentity {
        id: descriptor.id,
        version: action.version,
    };
    let listed = registered_entry(identity.id, identity.version);

    let fields = listed
        .filter(|entry| entry.uses_binding_form())
        .and_then(|entry| project_form_fields(identity, entry.fields()));

    let authoring = if fields.is_some() {
        if listed.is_some_and(|entry| entry.factory_insert_only()) {
            CatalogAuthoring::BindingFormInsertOnly
        } else {
            CatalogAuthoring::BindingForm
        }
    } else if listed.is_some_and(|entry| !entry.uses_binding_form() && entry.can_insert()) {
        CatalogAuthoring::Dedicated
    } else {
        CatalogAuthoring::NotOffered
    };
    Ok(ActionPresentation {
        identity,
        descriptor,
        listed_in_studio: listed.is_some(),
        authoring,
        fields: fields.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::Locale;
    use super::*;
    use lensweft_catalog::{Choices, FieldType};

    #[test]
    fn wait_v2_factory_enforces_one_exact_milliseconds_literal() {
        use lensweft_editor::workflow::{DurationLiteral, WaitDurationMillis};
        let id = lensweft_catalog::SYSTEM_WAIT_ID;
        let version = lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION;
        let wait = present(ActionIdentity { id, version }).unwrap();
        let [duration] = wait.wait_v2_insert_fields().unwrap();
        let legacy = present(v1(id)).unwrap();
        assert_eq!(legacy.authoring, CatalogAuthoring::NotOffered);
        assert!(legacy.wait_v2_insert_fields().is_none());
        let Kind::Action(old_shape) = &legacy.descriptor.kind else {
            panic!("legacy Wait descriptor");
        };
        let [old] = old_shape.fields else {
            panic!("legacy Wait remains one field");
        };
        // Both versions have the same metadata, which Rust may intern at
        // one address. Action identity and the literal distinguish the wire.
        assert_eq!((legacy.identity.id, legacy.identity.version), (id, 1));
        assert_eq!((wait.identity.id, wait.identity.version), (id, version));
        assert!(!std::ptr::eq(legacy.descriptor, wait.descriptor));
        assert_eq!(
            (&old.role, old.key, &old.ty, old.required),
            (
                &duration.role,
                duration.key,
                &duration.ty,
                duration.required
            )
        );
        let detached = Field {
            role: Role::Input,
            key: duration.key,
            ty: FieldType::Duration,
            required: duration.required,
            choices: lensweft_catalog::Choices::Unspecified,
        };
        assert!(!std::ptr::eq(&detached, duration));
        let bind = |value| Bindings {
            inputs: [("duration".into(), value)].into(),
            ..Default::default()
        };
        for millis in [0, 86_400_000] {
            let value = Input::Duration(DurationLiteral::from_millis(
                WaitDurationMillis::new(millis).unwrap(),
            ));
            let bindings = bind(value);
            assert!(
                wait.prepare_wait_milliseconds_insertion([&detached], bindings.clone())
                    .is_none()
            );
            assert!(
                legacy
                    .prepare_wait_milliseconds_insertion([old], bindings.clone())
                    .is_none()
            );
            let candidate = wait
                .prepare_wait_milliseconds_insertion([duration], bindings.clone())
                .unwrap();
            assert_eq!(candidate, Action::catalog(id, version, bindings).unwrap());
        }
        for invalid in [
            Input::Text("0".into()),
            Input::Variable(Id::new("synthetic").unwrap()),
        ] {
            assert!(
                wait.prepare_wait_milliseconds_insertion([duration], bind(invalid))
                    .is_none()
            );
        }
        assert!(
            wait.prepare_wait_milliseconds_insertion([duration], Bindings::default())
                .is_none()
        );
    }

    #[test]
    fn browser_close_factory_requires_the_exact_session_input() {
        use crate::catalog::BROWSER_CLOSE_ID;
        use lensweft_editor::{Scalar, Scope};

        let factory = present(v1(BROWSER_CLOSE_ID)).unwrap();
        let rows = factory.browser_insert_fields().unwrap();
        let [session] = rows.as_slice() else {
            panic!("Close browser requires one canonical session field");
        };
        let local = Variable {
            id: Id::new("session").unwrap(),
            name: "Browser session".into(),
            ty: Scalar::BrowserSession,
            scope: Scope::Local,
        };
        let bind = |value| Bindings {
            inputs: [(session.key.into(), value)].into(),
            ..Default::default()
        };
        let bindings = bind(Input::Variable(local.id.clone()));
        let prepare = |variables: &[Variable]| {
            factory.prepare_browser_insertion(&rows, bindings.clone(), variables)
        };
        let variables = std::slice::from_ref(&local);
        assert_eq!(
            prepare(variables).unwrap(),
            Action::catalog(BROWSER_CLOSE_ID, 1, bindings.clone()).unwrap()
        );
        assert!(prepare(&[]).is_none());
        assert!(prepare(&[local.clone(), local.clone()]).is_none());
        for wrong in [
            Variable {
                scope: Scope::Input,
                ..local.clone()
            },
            Variable {
                ty: Scalar::Text,
                ..local.clone()
            },
        ] {
            assert!(prepare(&[wrong]).is_none());
        }
        let detached = Field {
            key: session.key,
            role: Role::VariableInput,
            ty: FieldType::BrowserSession,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(
            factory
                .prepare_browser_insertion(&[&detached], bindings, variables)
                .is_none()
        );
        assert!(
            factory
                .prepare_browser_insertion(&rows, bind(Input::Text("session".into())), variables)
                .is_none()
        );
    }

    fn v1(id: &str) -> ActionIdentity<'_> {
        ActionIdentity { id, version: 1 }
    }

    fn directed<'a>(id: &'a str, role: &'a Role, key: &'a str) -> FieldIdentity<'a> {
        FieldIdentity {
            action: v1(id),
            role,
            key,
        }
    }

    #[test]
    fn exact_resolution_never_falls_back() {
        assert!(matches!(
            present(ActionIdentity {
                id: "text.trim",
                version: 2,
            }),
            Err(Availability::UnknownVersion)
        ));
        assert!(matches!(
            present(v1("control.if")),
            Err(Availability::UnknownVersion)
        ));
        assert!(matches!(
            present(v1("Trim text")),
            Err(Availability::UnknownId)
        ));
    }

    #[test]
    fn ordered_insert_projection_reuses_exact_arity_order_and_pointer_guards() {
        // Two actual products with different arities and the same canonical
        // pointer guarantees. The synthetic changes only exercise SDK drift.
        let mut map = present(v1("data.map_columns")).unwrap();
        let [table_in, _, table_out] = map.map_columns_insert_fields().unwrap();
        assert_eq!(table_in.key, table_out.key);
        map.fields.swap(0, 2);
        assert!(map.map_columns_insert_fields().is_none());
        map.fields.swap(0, 2);
        assert!(std::ptr::eq(
            table_out,
            map.map_columns_insert_fields().unwrap()[2]
        ));

        let mut extract = present(v1(crate::catalog::PDF_EXTRACT_ID)).unwrap();
        let [path, ..] = extract.pdf_pages_insert_fields().unwrap();
        let restored = extract.fields.pop().unwrap();
        assert!(extract.pdf_pages_insert_fields().is_none());
        extract.fields.push(restored);
        assert!(std::ptr::eq(
            path,
            extract.pdf_pages_insert_fields().unwrap()[0]
        ));
        let split = present(v1(crate::catalog::PDF_SPLIT_ID)).unwrap();
        let [split_path, ..] = split.pdf_pages_insert_fields().unwrap();
        assert_eq!(
            (&path.role, path.key, &path.ty),
            (&split_path.role, split_path.key, &split_path.ty)
        );
        extract.fields[0].descriptor = split_path;
        assert!(extract.pdf_pages_insert_fields().is_none());
    }

    #[test]
    fn clipboard_write_factory_preserves_opaque_text_and_checks_live_input_ids() {
        use lensweft_editor::{Scalar, Scope};
        let factory = present(v1(super::super::CLIPBOARD_WRITE_ID)).unwrap();
        let [text] = factory.fields() else {
            panic!("one exact input")
        };
        let vars = [
            Variable {
                id: Id::new("input").unwrap(),
                name: "Same".into(),
                ty: Scalar::Text,
                scope: Scope::Input,
            },
            Variable {
                id: Id::new("local").unwrap(),
                name: "Same".into(),
                ty: Scalar::Text,
                scope: Scope::Local,
            },
            Variable {
                id: Id::new("output").unwrap(),
                name: "Same".into(),
                ty: Scalar::Text,
                scope: Scope::Output,
            },
            Variable {
                id: Id::new("wrong_type").unwrap(),
                name: "Same".into(),
                ty: Scalar::Date,
                scope: Scope::Input,
            },
        ];
        let binding = |value| Bindings {
            inputs: [("text".into(), value)].into(),
            outputs: Default::default(),
        };
        let prepare = |value| {
            factory.prepare_clipboard_write_insertion(text.descriptor, binding(value), &vars)
        };
        for value in [
            "",
            "  ",
            "  One
Hai  ",
        ] {
            let action =
                prepare(Input::Text(value.into())).expect("required is a field, not a trim rule");
            let Action::Catalog(step) = action else {
                panic!("inert catalog action")
            };
            assert_eq!(
                step.bindings().inputs.get("text"),
                Some(&Input::Text(value.into()))
            );
            assert!(step.bindings().outputs.is_empty());
        }
        assert!(prepare(Input::Variable(Id::new("input").unwrap())).is_some());
        for id in ["local", "output", "wrong_type", "missing"] {
            assert!(
                prepare(Input::Variable(Id::new(id).unwrap())).is_none(),
                "{id}"
            );
        }
        assert!(prepare(Input::Boolean(true)).is_none());
        let mut forged = binding(Input::Text("opaque".into()));
        forged
            .outputs
            .insert("text".into(), Id::new("output").unwrap());
        assert!(
            factory
                .prepare_clipboard_write_insertion(text.descriptor, forged, &vars)
                .is_none()
        );
        let read = present(v1(super::super::CLIPBOARD_READ_ID)).unwrap();
        assert!(read.listed_in_studio);
        assert_eq!(read.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let read_destination = read.clipboard_read_insert_field().unwrap();
        assert_eq!(
            (&read_destination.role, read_destination.key),
            (&Role::Output, "text")
        );
        assert!(read.clipboard_write_insert_field().is_none());
        assert!(factory.clipboard_read_insert_field().is_none());
        assert!(
            factory
                .prepare_clipboard_write_insertion(
                    read_destination,
                    binding(Input::Text("opaque".into())),
                    &vars
                )
                .is_none()
        );
        let parse = present(v1("data.parse_json")).unwrap();
        let [_, output] = parse.fields() else {
            panic!("foreign directed output")
        };
        assert!(
            factory
                .prepare_clipboard_write_insertion(
                    output.descriptor,
                    binding(Input::Text("opaque".into())),
                    &vars
                )
                .is_none()
        );
        assert!(
            present(ActionIdentity {
                id: super::super::CLIPBOARD_WRITE_ID,
                version: 2
            })
            .is_err()
        );
        assert_eq!(
            lensweft_catalog::availability(super::super::CLIPBOARD_WRITE_ID, Some(1)),
            Availability::Unsupported
        );
    }

    #[test]
    fn membership_listing_and_existing_authoring_are_distinct() {
        let set = present(v1(super::super::SET_VARIABLE_ID)).unwrap();
        assert!(set.listed_in_studio);
        assert_eq!(set.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let [input, output] = set.set_variable_text_insert_fields().unwrap();
        assert_eq!(
            (&input.role, input.key, &input.ty),
            (&Role::Input, "value", &FieldType::Any)
        );
        assert_eq!(
            (&output.role, output.key, &output.ty),
            (&Role::Output, "value", &FieldType::Any)
        );
        let read = present(v1(super::super::CLIPBOARD_READ_ID)).unwrap();
        assert!(read.listed_in_studio);
        assert_eq!(read.authoring, CatalogAuthoring::BindingFormInsertOnly);
        assert_eq!(read.fields().len(), 1);

        let read_output = read.clipboard_read_insert_field().unwrap();
        assert_eq!(
            (read.identity.id, read.identity.version),
            (super::super::CLIPBOARD_READ_ID, 1)
        );
        assert_eq!(
            (&read_output.role, read_output.key, &read_output.ty),
            (&Role::Output, "text", &FieldType::Text)
        );

        let session = present(v1(super::super::SYSTEM_SESSION_ID)).unwrap();
        assert_eq!(session.authoring, CatalogAuthoring::BindingFormInsertOnly);
        assert!(session.listed_in_studio);
        let state = session
            .field(FieldIdentity {
                action: session.identity,
                role: &Role::Output,
                key: "state",
            })
            .unwrap()
            .descriptor;
        assert!(std::ptr::eq(
            state,
            super::super::system_session_v1_field().unwrap()
        ));
        assert_eq!(
            (session.identity.id, session.identity.version),
            (super::super::SYSTEM_SESSION_ID, 1)
        );
        assert_eq!(
            (&state.role, state.key, &state.ty),
            (&Role::Output, "state", &FieldType::Record)
        );
        assert!(
            read.field(FieldIdentity {
                action: read.identity,
                role: &Role::Output,
                key: "state",
            })
            .is_none()
        );
        assert!(session.clipboard_read_insert_field().is_none());
        for id in [
            super::super::CLIPBOARD_READ_ID,
            super::super::SYSTEM_SESSION_ID,
        ] {
            assert!(present(ActionIdentity { id, version: 2 }).is_err());
        }

        let choose_file = present(v1(super::super::SYSTEM_CHOOSE_FILE_ID)).unwrap();
        assert!(choose_file.listed_in_studio);
        assert_eq!(
            choose_file.authoring,
            CatalogAuthoring::BindingFormInsertOnly
        );
        let canonical = super::super::system_choose_file_authoring_fields().unwrap();
        let [filter, destination] = choose_file.fields() else {
            panic!("exact Choose File input/output");
        };
        assert!(std::ptr::eq(filter.descriptor, canonical[0]));
        assert!(std::ptr::eq(destination.descriptor, canonical[1]));
        assert_eq!(
            (&canonical[0].role, canonical[0].key, &canonical[0].ty),
            (&Role::Input, "filter", &FieldType::Text)
        );
        assert_eq!(
            (&canonical[1].role, canonical[1].key, &canonical[1].ty),
            (&Role::Output, "file", &FieldType::FilePath)
        );
        assert!(
            present(ActionIdentity {
                id: super::super::SYSTEM_CHOOSE_FILE_ID,
                version: 2,
            })
            .is_err()
        );
        assert_eq!(
            lensweft_catalog::availability(super::super::SYSTEM_CHOOSE_FILE_ID, Some(1)),
            Availability::Unsupported
        );

        let choose_folder = present(v1(super::super::SYSTEM_CHOOSE_FOLDER_ID)).unwrap();
        assert!(choose_folder.listed_in_studio);
        assert_eq!(
            choose_folder.authoring,
            CatalogAuthoring::BindingFormInsertOnly
        );
        let [folder] = choose_folder.fields() else {
            panic!("exact Choose Folder output");
        };
        let canonical = super::super::system_choose_folder_authoring_field().unwrap();
        assert!(std::ptr::eq(folder.descriptor, canonical));
        assert_eq!(
            (&canonical.role, canonical.key, &canonical.ty),
            (&Role::Output, "folder", &FieldType::FolderPath)
        );
        assert!(
            choose_folder
                .field(FieldIdentity {
                    action: choose_file.identity,
                    role: &Role::Output,
                    key: "file",
                })
                .is_none()
        );
        assert!(
            choose_file
                .field(FieldIdentity {
                    action: choose_folder.identity,
                    role: &Role::Output,
                    key: "folder",
                })
                .is_none()
        );
        assert!(
            present(ActionIdentity {
                id: super::super::SYSTEM_CHOOSE_FOLDER_ID,
                version: 2,
            })
            .is_err()
        );
        assert_eq!(
            lensweft_catalog::availability(super::super::SYSTEM_CHOOSE_FOLDER_ID, Some(1)),
            Availability::Unsupported
        );

        // The signed v1 Wait descriptor remains hidden; only v2 has a Studio offer.
        let hidden = present(v1(super::super::SYSTEM_WAIT_ID)).unwrap();
        assert!(!hidden.listed_in_studio);
        assert_eq!(hidden.authoring, CatalogAuthoring::NotOffered);
        assert!(hidden.fields().is_empty());

        let browser_wait = present(v1(super::super::BROWSER_WAIT_ID)).unwrap();
        assert!(browser_wait.listed_in_studio);
        assert_eq!(browser_wait.authoring, CatalogAuthoring::BindingForm);
        assert_eq!(browser_wait.browser_insert_fields().unwrap().len(), 6);

        let log = present(v1("system.log")).unwrap();
        assert!(log.listed_in_studio);
        assert_eq!(log.authoring, CatalogAuthoring::Dedicated);
        assert!(log.fields().is_empty());
    }

    #[test]
    fn pdf_extract_factory_preserves_literal_scope_and_refuses_foreign_pdf_rows() {
        use crate::catalog::{PDF_EXTRACT_ID, PDF_SPLIT_ID};
        use lensweft_editor::{Scalar, Scope, workflow::PdfPageList};

        let merge = present(v1("pdf.merge")).unwrap();
        assert_eq!(merge.authoring, CatalogAuthoring::BindingFormInsertOnly);
        assert!(merge.pdf_pages_insert_fields().is_none());
        let split = present(v1(PDF_SPLIT_ID)).unwrap();
        let split_rows = split.pdf_pages_insert_fields().unwrap();
        assert_eq!(split.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let extract = present(v1(PDF_EXTRACT_ID)).unwrap();
        let rows = extract.pdf_pages_insert_fields().unwrap();
        assert_eq!(extract.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let variable = |id, ty, scope| Variable {
            id: Id::new(id).unwrap(),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = [
            variable("typed_input", Scalar::FilePath, Scope::Input),
            variable("wrong_output", Scalar::List, Scope::Output),
            variable("file_result", Scalar::FilePath, Scope::Local),
        ];
        let bind = |path: Input, output: &Variable| Bindings {
            inputs: [
                ("path".into(), path),
                (
                    "pages".into(),
                    Input::PdfPageList(PdfPageList::new(vec![7, 2]).unwrap()),
                ),
                (
                    "destination".into(),
                    Input::FilePath("synthetic destination".into()),
                ),
                ("collision".into(), Input::Text("fail".into())),
            ]
            .into(),
            outputs: [("file".into(), output.id.clone())].into(),
        };
        let literal = || Input::FilePath("synthetic source".into());
        let allowed = bind(literal(), &vars[2]);
        for invalid in [
            bind(Input::Variable(vars[0].id.clone()), &vars[2]),
            bind(literal(), &vars[0]),
            bind(literal(), &vars[1]),
            bind(Input::FilePath("synthetic destination".into()), &vars[2]),
        ] {
            assert!(
                extract
                    .prepare_pdf_pages_insertion(rows, invalid, &vars)
                    .is_none()
            );
        }
        assert!(
            extract
                .prepare_pdf_pages_insertion(
                    [rows[2], rows[1], rows[0], rows[3], rows[4]],
                    allowed.clone(),
                    &vars
                )
                .is_none()
        );
        assert!(
            extract
                .prepare_pdf_pages_insertion(split_rows, allowed.clone(), &vars)
                .is_none()
        );
        let action = extract
            .prepare_pdf_pages_insertion(rows, allowed, &vars)
            .unwrap();
        assert_eq!((action.id(), action.version()), (PDF_EXTRACT_ID, 1));
        let mut split_binding = bind(literal(), &vars[1]);
        split_binding.inputs.remove("destination");
        split_binding
            .inputs
            .insert("folder".into(), Input::FolderPath("  folder  ".into()));
        split_binding.outputs.clear();
        split_binding
            .outputs
            .insert("files".into(), vars[1].id.clone());
        assert!(
            split
                .prepare_pdf_pages_insertion(rows, split_binding.clone(), &vars)
                .is_none()
        );
        let mut invalid = split_binding.clone();
        invalid.outputs.insert("files".into(), vars[2].id.clone());
        assert!(
            split
                .prepare_pdf_pages_insertion(split_rows, invalid, &vars)
                .is_none()
        );
        let action = split
            .prepare_pdf_pages_insertion(split_rows, split_binding, &vars)
            .unwrap();
        assert_eq!((action.id(), action.version()), (PDF_SPLIT_ID, 1));
    }

    #[test]
    fn excel_create_factory_checks_exact_insert_rows_and_typed_declarations() {
        use lensweft_editor::{
            Command, EditError, EditorSession, InsertionSlot, Node, Scalar, Scope,
            WorkflowDocument, workflow::WorkflowDraft,
        };

        let excel = present(v1(crate::catalog::EXCEL_CREATE_FILE_ID)).unwrap();
        assert_eq!(excel.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let rows = excel.excel_create_file_insert_fields().unwrap();
        let canonical = lensweft_editor::excel_create_file_v1_fields().unwrap();
        assert!(
            rows.into_iter()
                .zip(canonical)
                .all(|(offered, signed)| std::ptr::eq(offered, signed))
        );

        let variable = |id, ty, scope| Variable {
            id: Id::new(id).unwrap(),
            name: "Same caption".into(),
            ty,
            scope,
        };
        let vars = [
            variable("table_input", Scalar::DataTable, Scope::Input),
            variable("path_input", Scalar::FilePath, Scope::Input),
            variable("file_output", Scalar::FilePath, Scope::Output),
            variable("wrong_output_type", Scalar::Text, Scope::Output),
            variable("wrong_output_scope", Scalar::FilePath, Scope::Input),
            variable("produced_table", Scalar::DataTable, Scope::Local),
            variable("wrong_table_type", Scalar::Text, Scope::Local),
        ];
        let binding = |table: usize, output: usize| Bindings {
            inputs: [
                ("table".into(), Input::Variable(vars[table].id.clone())),
                ("path".into(), Input::Variable(vars[1].id.clone())),
                ("sheet".into(), Input::Text("  Ledger  ".into())),
                ("collision".into(), Input::Text("fail".into())),
            ]
            .into(),
            outputs: [("file".into(), vars[output].id.clone())].into(),
        };
        let valid = binding(0, 2);
        let action = excel
            .prepare_excel_create_file_insertion(rows, valid.clone(), &vars)
            .unwrap();
        assert_eq!(
            (action.id(), action.version()),
            (crate::catalog::EXCEL_CREATE_FILE_ID, 1)
        );
        assert_eq!(
            action,
            Action::excel_create_file_v1(valid.clone(), &vars).unwrap()
        );

        // Both are FilePath descriptors, but have different directed identities.
        let mut swapped = rows;
        swapped.swap(1, 4);
        assert!(
            excel
                .prepare_excel_create_file_insertion(swapped, valid, &vars)
                .is_none()
        );
        for invalid in [binding(0, 3), binding(0, 4), binding(6, 2)] {
            assert!(
                excel
                    .prepare_excel_create_file_insertion(rows, invalid, &vars)
                    .is_none()
            );
        }
        let from_step = binding(5, 2);
        assert!(
            excel
                .prepare_excel_create_file_insertion(rows, from_step.clone(), &vars[..5])
                .is_none()
        );
        let action = excel
            .prepare_excel_create_file_insertion(rows, from_step, &vars)
            .unwrap();
        let flow = Id::new("excel_factory").unwrap();
        let read = Id::new("read_table").unwrap();
        let producer = Node::Action {
            id: read.clone(),
            action: Action::catalog(
                "csv.read",
                1,
                Bindings {
                    inputs: [("path".into(), Input::Variable(vars[1].id.clone()))].into(),
                    outputs: [("table".into(), vars[5].id.clone())].into(),
                },
            )
            .unwrap(),
        };
        let draft = |body| {
            let document =
                WorkflowDocument::with_variables(flow.clone(), 1, body, vars.to_vec()).unwrap();
            WorkflowDraft::new("Excel Create File", EditorSession::new(document))
        };
        let insert = |left, right| Command::InsertAction {
            slot: InsertionSlot {
                workflow: flow.clone(),
                revision: 1,
                scope: vec![],
                left,
                right,
            },
            node_id: Id::new("create_file").unwrap(),
            action: action.clone(),
        };
        assert_eq!(
            draft(vec![]).dispatch(insert(None, None)),
            Err(EditError::InvalidScope)
        );
        let mut with_source = draft(vec![producer]);
        assert_eq!(
            with_source.dispatch(insert(None, Some(read.clone()))),
            Err(EditError::InvalidScope)
        );
        with_source.dispatch(insert(Some(read), None)).unwrap();
    }

    #[test]
    fn csv_write_factory_rejects_reordered_rows_wrong_scope_and_aliases() {
        use lensweft_editor::{Scalar, Scope};

        let csv = present(v1(crate::catalog::CSV_WRITE_ID)).unwrap();
        let rows = csv.csv_write_insert_fields().unwrap();
        let var = |name, ty, scope| Variable {
            id: Id::new(name).unwrap(),
            name: "Same caption".into(),
            ty,
            scope,
        };
        let vars = [
            var("table", Scalar::DataTable, Scope::Input),
            var("path", Scalar::FilePath, Scope::Input),
            var("target", Scalar::FilePath, Scope::Output),
            var("wrong_table", Scalar::DataTable, Scope::Local),
            var("wrong_path", Scalar::FilePath, Scope::Local),
            var("wrong_target", Scalar::Text, Scope::Output),
        ];
        let args = |table: usize, path: usize, target: usize| Bindings {
            inputs: [
                ("table".into(), Input::Variable(vars[table].id.clone())),
                ("path".into(), Input::Variable(vars[path].id.clone())),
                ("collision".into(), Input::Text("fail".into())),
            ]
            .into(),
            outputs: [("file".into(), vars[target].id.clone())].into(),
        };
        let action = csv
            .prepare_csv_write_insertion(rows, args(0, 1, 2), &vars, &[])
            .unwrap();
        assert_eq!(
            (action.id(), action.version()),
            (crate::catalog::CSV_WRITE_ID, 1)
        );
        assert!(
            csv.prepare_csv_write_insertion(
                [rows[1], rows[0], rows[2], rows[3]],
                args(0, 1, 2),
                &vars,
                &[]
            )
            .is_none()
        );
        for bindings in [args(3, 1, 2), args(0, 4, 2), args(0, 2, 2), args(0, 1, 5)] {
            assert!(
                csv.prepare_csv_write_insertion(rows, bindings, &vars, &[])
                    .is_none()
            );
        }
    }

    #[test]
    fn zip_factory_accepts_exact_literal_rows_and_writable_filepath_only() {
        use lensweft_editor::{Scalar, Scope, workflow::FilePathList};

        let split = present(v1(crate::catalog::PDF_SPLIT_ID)).unwrap();
        assert!(split.file_collection_insert_fields().is_none());
        let zip = present(v1(crate::catalog::ZIP_ID)).unwrap();
        let rows = zip.file_collection_insert_fields().unwrap();
        let variable = |raw, ty, scope| Variable {
            id: Id::new(raw).unwrap(),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = [
            variable("path_input", Scalar::FilePath, Scope::Input),
            variable("wrong", Scalar::List, Scope::Output),
            variable("result", Scalar::FilePath, Scope::Local),
        ];
        let bind = |files: Input, output: &Variable| Bindings {
            inputs: [
                ("files".into(), files),
                (
                    "destination".into(),
                    Input::FilePath("synthetic destination".into()),
                ),
                ("collision".into(), Input::Text("fail".into())),
            ]
            .into(),
            outputs: [("file".into(), output.id.clone())].into(),
        };
        let literal =
            || Input::FilePathList(FilePathList::new(vec!["synthetic source".into()]).unwrap());
        let allowed = bind(literal(), &vars[2]);
        for no in [
            bind(Input::Variable(vars[0].id.clone()), &vars[2]),
            bind(literal(), &vars[0]),
            bind(literal(), &vars[1]),
            bind(
                Input::FilePathList(
                    FilePathList::new(vec!["synthetic destination".into()]).unwrap(),
                ),
                &vars[2],
            ),
        ] {
            assert!(
                zip.prepare_file_collection_insertion(rows, no, &vars)
                    .is_none()
            );
        }
        assert!(
            zip.prepare_file_collection_insertion(
                [rows[1], rows[0], rows[2], rows[3]],
                allowed.clone(),
                &vars
            )
            .is_none()
        );
        let action = zip
            .prepare_file_collection_insertion(rows, allowed, &vars)
            .unwrap();
        assert_eq!((action.id(), action.version()), (crate::catalog::ZIP_ID, 1));
    }

    #[test]
    fn pdf_merge_factory_refuses_zip_rows_keys_and_single_file() {
        use crate::catalog::{PDF_MERGE_ID, ZIP_ID};
        use lensweft_editor::{Scalar, Scope, workflow::FilePathList};

        let merge = present(v1(PDF_MERGE_ID)).unwrap();
        let rows = merge.file_collection_insert_fields().unwrap();
        let zip_rows = present(v1(ZIP_ID))
            .unwrap()
            .file_collection_insert_fields()
            .unwrap();
        assert_eq!(
            rows.map(|field| field.key),
            ["files", "path", "collision", "file"]
        );
        for (merge_row, zip_row) in rows.iter().zip(zip_rows) {
            assert!(!std::ptr::eq(*merge_row, zip_row));
        }
        let destination = Variable {
            id: Id::new("result").unwrap(),
            name: "Same".into(),
            ty: Scalar::FilePath,
            scope: Scope::Output,
        };
        let vars = [destination.clone()];
        let bindings = |key: &str, files: &[&str]| Bindings {
            inputs: [
                (
                    "files".into(),
                    Input::FilePathList(
                        FilePathList::new(files.iter().map(|&file| file.into()).collect()).unwrap(),
                    ),
                ),
                (key.into(), Input::FilePath("inert target".into())),
                ("collision".into(), Input::Text("fail".into())),
            ]
            .into(),
            outputs: [("file".into(), destination.id.clone())].into(),
        };
        let source = ["inert B", "inert A"];
        assert!(
            merge
                .prepare_file_collection_insertion(zip_rows, bindings("path", &source), &vars)
                .is_none()
        );
        assert!(
            merge
                .prepare_file_collection_insertion(rows, bindings("destination", &source), &vars)
                .is_none()
        );
        assert!(
            merge
                .prepare_file_collection_insertion(rows, bindings("path", &source[..1]), &vars)
                .is_none()
        );
        let action = merge
            .prepare_file_collection_insertion(rows, bindings("path", &source), &vars)
            .unwrap();
        assert_eq!((action.id(), action.version()), (PDF_MERGE_ID, 1));
        assert!(crate::catalog::binding_entry(&action).is_none());
    }

    #[test]
    fn rename_factory_only_accepts_existing_typed_path_refs_and_explicit_fail() {
        use lensweft_editor::{Scalar, Scope};

        let legacy = present(v1(FILE_RENAME_ID)).unwrap();
        assert_eq!(legacy.authoring, CatalogAuthoring::NotOffered);
        assert!(legacy.rename_insert_fields().is_none());
        let rename = present(ActionIdentity {
            id: FILE_RENAME_ID,
            version: FILE_RENAME_AUTHORING_VERSION,
        })
        .unwrap();
        let rows = rename.rename_insert_fields().unwrap();
        assert_eq!(rename.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let variable = |id, ty, scope| Variable {
            id: Id::new(id).unwrap(),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = [
            variable("incoming", Scalar::FilePath, Scope::Input),
            variable("result", Scalar::FilePath, Scope::Local),
            variable("unreadable", Scalar::FilePath, Scope::Local),
            variable("not_path", Scalar::Text, Scope::Input),
        ];
        let bind = |source: Input, output: &Variable| Bindings {
            inputs: [
                ("source".into(), source),
                ("name".into(), Input::Text("  e\u{301}  ".into())),
                ("collision".into(), Input::Text("fail".into())),
            ]
            .into(),
            outputs: [("file".into(), output.id.clone())].into(),
        };
        let allowed = bind(Input::Variable(vars[0].id.clone()), &vars[1]);
        let mut missing = allowed.clone();
        missing.inputs.remove("collision");
        for no in [
            missing,
            bind(Input::FilePath("opaque".into()), &vars[1]),
            bind(Input::Variable(vars[2].id.clone()), &vars[1]),
            bind(Input::Variable(vars[3].id.clone()), &vars[1]),
            bind(Input::Variable(vars[0].id.clone()), &vars[0]),
        ] {
            assert!(rename.prepare_rename_insertion(rows, no, &vars).is_none());
        }
        assert!(
            rename
                .prepare_rename_insertion(
                    [rows[3], rows[1], rows[2], rows[0]],
                    allowed.clone(),
                    &vars
                )
                .is_none()
        );
        let action = rename
            .prepare_rename_insertion(rows, allowed, &vars)
            .unwrap();
        assert_eq!(
            (action.id(), action.version()),
            (FILE_RENAME_ID, FILE_RENAME_AUTHORING_VERSION)
        );
    }

    #[test]
    fn confirm_factory_refuses_detached_rows_and_nonwritable_destinations() {
        use lensweft_editor::{
            Scalar, Scope,
            workflow::{ConfirmTimeoutMillis, DurationLiteral},
        };

        let legacy = present(v1(SYSTEM_CONFIRM_ID)).unwrap();
        assert_eq!(legacy.authoring, CatalogAuthoring::NotOffered);
        assert!(legacy.confirm_insert_fields().is_none());
        let confirm = present(ActionIdentity {
            id: SYSTEM_CONFIRM_ID,
            version: SYSTEM_CONFIRM_AUTHORING_VERSION,
        })
        .unwrap();
        let rows = confirm.confirm_insert_fields().unwrap();
        assert_eq!(confirm.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let variable = |id, scope, ty| Variable {
            id: Id::new(id).unwrap(),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = [
            variable("msg", Scope::Input, Scalar::Text),
            variable("local_msg", Scope::Local, Scalar::Text),
            variable("bool_input", Scope::Input, Scalar::Boolean),
            variable("approved", Scope::Local, Scalar::Boolean),
        ];
        let bind = |message: &Variable, output: &Variable| Bindings {
            inputs: [
                ("message".into(), Input::Variable(message.id.clone())),
                (
                    "timeout".into(),
                    Input::Duration(DurationLiteral::from_confirm_timeout(
                        ConfirmTimeoutMillis::new(86_400_000).unwrap(),
                    )),
                ),
            ]
            .into(),
            outputs: [("approved".into(), output.id.clone())].into(),
        };
        let allowed = bind(&vars[0], &vars[3]);
        let invalid = [bind(&vars[1], &vars[3]), bind(&vars[0], &vars[2])];
        for bindings in invalid {
            assert!(
                confirm
                    .prepare_confirm_insertion(rows, bindings, &vars)
                    .is_none()
            );
        }
        let detached = Field {
            key: "timeout",
            role: Role::Input,
            ty: FieldType::Duration,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(
            confirm
                .prepare_confirm_insertion([rows[0], &detached, rows[2]], allowed.clone(), &vars)
                .is_none()
        );
        let action = confirm
            .prepare_confirm_insertion(rows, allowed, &vars)
            .unwrap();
        assert_eq!(
            (action.id(), action.version()),
            (SYSTEM_CONFIRM_ID, SYSTEM_CONFIRM_AUTHORING_VERSION)
        );
    }

    #[test]
    fn map_columns_factory_inserts_existing_directed_ids_once() {
        use lensweft_editor::{
            Command, EditError, EditorSession, InsertionSlot, Scalar, Scope, WorkflowDocument,
            workflow::{OpenedWorkflow, WorkflowDraft, decode},
        };

        let map = present(v1("data.map_columns")).unwrap();
        assert_eq!(map.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let [table, mapping, output] = map.fields() else {
            panic!("three exact Map Columns rows");
        };
        let fields = [table.descriptor, mapping.descriptor, output.descriptor];
        assert_eq!(
            [table.identity, mapping.identity, output.identity],
            [
                directed("data.map_columns", &Role::Input, "table"),
                directed("data.map_columns", &Role::Input, "mapping"),
                directed("data.map_columns", &Role::Output, "table"),
            ]
        );
        for locale in [Locale::En, Locale::Vi] {
            assert_ne!(locale.label(table.label), locale.label(output.label));
            assert_ne!(locale.label(table.label), locale.label(mapping.label));
        }

        let id = |value| Id::new(value).unwrap();
        let var = |value, ty, scope| Variable {
            id: id(value),
            name: "Same".into(),
            ty,
            scope,
        };
        let variables = vec![
            var("table_a", Scalar::DataTable, Scope::Input),
            var("table_b", Scalar::DataTable, Scope::Input),
            var("record_a", Scalar::Record, Scope::Input),
            var("record_b", Scalar::Record, Scope::Input),
            var("record_local", Scalar::Record, Scope::Local),
            var("dest_local", Scalar::DataTable, Scope::Local),
            var("dest_output", Scalar::DataTable, Scope::Output),
        ];
        let bindings = |table_id, mapping_id, destination| Bindings {
            inputs: [
                ("table".into(), Input::Variable(id(table_id))),
                ("mapping".into(), Input::Variable(id(mapping_id))),
            ]
            .into(),
            outputs: [("table".into(), id(destination))].into(),
        };
        let selected = bindings("table_b", "record_b", "dest_output");
        for incorrect in [
            bindings("dest_local", "record_b", "dest_output"),
            bindings("table_b", "record_local", "dest_output"),
            bindings("table_b", "table_a", "dest_output"),
            bindings("table_b", "record_b", "table_a"),
            bindings("table_b", "record_b", "absent"),
        ] {
            assert!(
                map.prepare_map_columns_insert(fields, incorrect, &variables)
                    .is_none()
            );
        }
        let mut literal = selected.clone();
        literal
            .inputs
            .insert("mapping".into(), Input::Text("opaque".into()));
        assert!(
            map.prepare_map_columns_insert(fields, literal, &variables)
                .is_none()
        );
        let detached = Field {
            role: Role::Input,
            key: "table",
            ty: FieldType::DataTable,
            required: true,
            choices: Choices::Unspecified,
        };
        for forged in [
            [fields[2], fields[1], fields[0]],
            [&detached, fields[1], fields[2]],
        ] {
            assert!(
                map.prepare_map_columns_insert(forged, selected.clone(), &variables)
                    .is_none()
            );
        }
        let mut ambiguous = variables.clone();
        ambiguous.push(variables[1].clone());
        assert!(
            map.prepare_map_columns_insert(fields, selected.clone(), &ambiguous)
                .is_none()
        );
        assert!(
            map.prepare_map_columns_insert(
                fields,
                bindings("table_a", "record_a", "dest_local"),
                &variables
            )
            .is_some()
        );

        let action = map
            .prepare_map_columns_insert(fields, selected.clone(), &variables)
            .unwrap();
        assert!(super::super::binding_entry(&action).is_none());
        assert_eq!(
            lensweft_catalog::availability("data.map_columns", Some(1)),
            Availability::Unsupported
        );
        let workflow = id("map_factory");
        let doc = WorkflowDocument::with_variables(workflow.clone(), 7, vec![], variables.clone())
            .unwrap();
        let mut draft = WorkflowDraft::new("Map Columns", EditorSession::new(doc));
        let insert = |revision| Command::InsertAction {
            slot: InsertionSlot {
                workflow: workflow.clone(),
                revision,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("map_step"),
            action: action.clone(),
        };
        let initial = draft.to_bytes().unwrap();
        assert_eq!(
            draft.dispatch(insert(6)),
            Err(EditError::StaleRevision {
                expected: 6,
                actual: 7
            })
        );
        assert_eq!(draft.to_bytes().unwrap(), initial);
        draft.dispatch(insert(7)).unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let inserted = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&inserted).unwrap() else {
            panic!("inserted Map Columns must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), inserted);
        let wire: serde_json::Value = serde_json::from_slice(&inserted).unwrap();
        assert_eq!(
            wire["body"][0]["inputs"],
            serde_json::json!({
                "table": {"kind": "variable", "id": "table_b"},
                "mapping": {"kind": "variable", "id": "record_b"}
            })
        );
        assert_eq!(
            wire["body"][0]["outputs"],
            serde_json::json!({"table": "dest_output"})
        );
        assert_eq!(draft.editor().document().variables(), variables);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft.editor().document().body().is_empty());
        assert_eq!(draft.editor().document().variables(), variables);
    }

    #[test]
    fn notify_factory_keeps_exact_directed_opaque_title_and_message() {
        use lensweft_editor::{Scalar, Scope};
        let notify = present(v1(NOTIFY_ID)).unwrap();
        assert_eq!(notify.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let [title, message] = super::super::notify_v1_fields().unwrap();
        let id = |raw| Id::new(raw).unwrap();
        let variable = |raw, scope| Variable {
            id: id(raw),
            name: "Same".into(),
            ty: Scalar::Text,
            scope,
        };
        let vars = [
            variable("message_ref", Scope::Input),
            variable("local_ref", Scope::Local),
            variable("output_ref", Scope::Output),
        ];
        let title_text = "  Tiêu đề   ";
        let bindings = |title: &str, message| Bindings {
            inputs: [
                ("title".into(), Input::Text(title.into())),
                ("message".into(), message),
            ]
            .into(),
            outputs: Default::default(),
        };
        let good = bindings(title_text, Input::Variable(id("message_ref")));
        let action = notify
            .prepare_notify_insertion([title, message], good.clone(), &vars)
            .unwrap();
        let Action::Catalog(ref step) = action else {
            panic!("expected an authored descriptor");
        };
        assert_eq!(step.bindings(), &good);
        assert!(super::super::binding_entry(&action).is_none());
        assert!(
            notify
                .prepare_notify_insertion([message, title], good, &vars)
                .is_none()
        );
        for (title_value, value) in [
            (" \t ", Input::Variable(id("message_ref"))),
            (title_text, Input::Text(" ".into())),
            (title_text, Input::Variable(id("local_ref"))),
            (title_text, Input::Variable(id("output_ref"))),
            (title_text, Input::Variable(id("stale_ref"))),
        ] {
            assert!(
                notify
                    .prepare_notify_insertion([title, message], bindings(title_value, value), &vars)
                    .is_none()
            );
        }
    }

    #[test]
    fn saved_map_input_projection_reports_only_real_in_scope_typed_alternatives() {
        use lensweft_editor::{Scalar, Scope};

        let map = present(v1("data.map_columns")).unwrap();
        let [source, mapping, output] = map.map_columns_insert_fields().unwrap();
        let variable = |name, ty, scope| Variable {
            id: Id::new(name).unwrap(),
            name: "Same caption".into(),
            ty,
            scope,
        };
        let mut vars = vec![
            variable("table_source", Scalar::DataTable, Scope::Input),
            variable("mapping", Scalar::Record, Scope::Input),
            variable("table_output", Scalar::DataTable, Scope::Output),
            variable("record_local", Scalar::Record, Scope::Local),
        ];
        let bindings = Bindings {
            inputs: [
                (source.key.into(), Input::Variable(vars[0].id.clone())),
                (mapping.key.into(), Input::Variable(vars[1].id.clone())),
            ]
            .into(),
            outputs: [(output.key.into(), vars[2].id.clone())].into(),
        };
        assert_eq!(source.key, output.key);
        assert!(map.saved_workflow_input(output, &bindings, &vars).is_none());
        for (field, incumbent) in [(source, 0), (mapping, 1)] {
            let saved = map.saved_workflow_input(field, &bindings, &vars).unwrap();
            assert!(std::ptr::eq(saved.incumbent, &vars[incumbent]));
            assert!(!saved.has_alternative);
        }

        vars.push(variable("mapping_alt", Scalar::Record, Scope::Input));
        assert!(
            map.saved_workflow_input(mapping, &bindings, &vars)
                .unwrap()
                .has_alternative
        );
        assert!(
            !map.saved_workflow_input(source, &bindings, &vars)
                .unwrap()
                .has_alternative
        );
        vars.push(variable("table_alt", Scalar::DataTable, Scope::Input));
        assert!(
            map.saved_workflow_input(source, &bindings, &vars)
                .unwrap()
                .has_alternative
        );
        // Even an impossible roster with a repeated stable ID may not paint
        // a false affordance. Real WorkflowDocument declarations are unique.
        vars.push(variable("table_alt", Scalar::DataTable, Scope::Local));
        assert!(
            !map.saved_workflow_input(source, &bindings, &vars)
                .unwrap()
                .has_alternative
        );
    }

    #[test]
    fn same_key_is_directed_and_localized_from_existing_labels() {
        let replace = present(v1("text.replace")).unwrap();
        assert_eq!(replace.identity, v1("text.replace"));
        assert_eq!(replace.authoring, CatalogAuthoring::BindingForm);
        let input = replace
            .field(directed("text.replace", &Role::Input, "text"))
            .unwrap();
        let output = replace
            .field(directed("text.replace", &Role::Output, "text"))
            .unwrap();
        assert_ne!(input.identity, output.identity);
        for locale in [Locale::En, Locale::Vi] {
            assert_ne!(locale.label(input.label), locale.label(output.label));
            assert!(!locale.label(input.label).trim().is_empty());
            assert!(!locale.label(output.label).trim().is_empty());
        }
        let Kind::Action(action) = &replace.descriptor.kind else {
            panic!("expected exact action")
        };
        assert!(
            action
                .fields
                .iter()
                .any(|f| std::ptr::eq(f, input.descriptor))
        );
        assert!(
            action
                .fields
                .iter()
                .any(|f| std::ptr::eq(f, output.descriptor))
        );
    }

    #[test]
    fn rejects_duplicate_exact_identity_but_keeps_the_opposite_role() {
        let mut replace = present(v1("text.replace")).unwrap();
        let input = directed("text.replace", &Role::Input, "text");
        let output = directed("text.replace", &Role::Output, "text");
        let original_order: Vec<_> = replace.fields().iter().map(|row| row.identity).collect();

        for (duplicate, other) in [(input, output), (output, input)] {
            let row = replace.field(duplicate).unwrap();
            let repeated = FieldPresentation {
                identity: row.identity,
                descriptor: row.descriptor,
                label: row.label,
            };
            let original = repeated.descriptor;
            let opposite = replace.field(other).unwrap().descriptor;
            replace.fields.push(repeated);
            assert!(replace.field(duplicate).is_none());
            assert!(std::ptr::eq(
                replace.field(other).unwrap().descriptor,
                opposite
            ));
            replace.fields.pop().unwrap();
            assert!(std::ptr::eq(
                replace.field(duplicate).unwrap().descriptor,
                original
            ));
        }
        assert!(
            replace
                .fields()
                .iter()
                .map(|row| row.identity)
                .eq(original_order)
        );
    }

    #[test]
    fn rejects_duplicate_bulk_rows_without_collapsing_opposite_roles_or_order() {
        let replace = present(v1("text.replace")).unwrap();
        let input = directed("text.replace", &Role::Input, "text");
        let output = directed("text.replace", &Role::Output, "text");
        assert_ne!(input, output);
        let canonical = replace.fields().iter().map(|row| row.descriptor);
        let projected = project_form_fields(replace.identity, canonical.clone()).unwrap();
        assert_eq!(projected.len(), replace.fields().len());
        for (actual, expected) in projected.iter().zip(replace.fields()) {
            assert_eq!(actual.identity, expected.identity);
            assert!(std::ptr::eq(actual.descriptor, expected.descriptor));
        }
        assert_eq!(projected.first().unwrap().identity, input);
        assert_eq!(projected.last().unwrap().identity, output);

        for duplicate in [
            replace.field(input).unwrap(),
            replace.field(output).unwrap(),
        ] {
            assert!(
                project_form_fields(
                    replace.identity,
                    canonical
                        .clone()
                        .chain(std::iter::once(duplicate.descriptor)),
                )
                .is_none(),
                "a repeated directed identity cannot reach bulk authoring"
            );
        }

        let split = present(v1("text.split")).unwrap();
        assert_eq!(split.authoring, CatalogAuthoring::BindingForm);
        let parts = split.fields().last().unwrap();
        assert_eq!(
            parts.identity,
            directed("text.split", &Role::Output, "parts")
        );
        assert_eq!(parts.descriptor.ty, FieldType::List);
        assert!(std::ptr::eq(
            parts.descriptor,
            split.field(parts.identity).unwrap().descriptor
        ));
    }

    #[test]
    fn rejects_stale_action_version_role_or_key() {
        let replace = present(v1("text.replace")).unwrap();
        assert!(
            replace
                .field(directed("text.trim", &Role::Input, "text"))
                .is_none()
        );
        let mut stale = directed("text.replace", &Role::Input, "text");
        stale.action.version = 2;
        assert!(replace.field(stale).is_none());
        assert!(
            replace
                .field(directed("text.replace", &Role::Output, "from"))
                .is_none()
        );
        assert!(
            replace
                .field(directed("text.replace", &Role::Input, "renamed"))
                .is_none()
        );
    }

    #[test]
    fn projects_only_the_exact_writable_split_destination() {
        use lensweft_editor::{Scalar, Scope};
        let split = present(v1("text.split")).unwrap();
        let parts = split
            .field(directed("text.split", &Role::Output, "parts"))
            .unwrap()
            .descriptor;
        let input = split
            .field(directed("text.split", &Role::Input, "text"))
            .unwrap()
            .descriptor;
        let declaration = |id, ty, scope| Variable {
            id: Id::new(id).unwrap(),
            name: "Same name".into(),
            ty,
            scope,
        };
        let variables = [
            declaration("local_parts", Scalar::List, Scope::Local),
            declaration("output_parts", Scalar::List, Scope::Output),
            // Pure contract decoy: List/Input cannot be installed in a Studio document.
            declaration("input_parts", Scalar::List, Scope::Input),
            declaration("wrong_type", Scalar::Text, Scope::Output),
        ];
        let select = |field, id| split.selected_writable_destination(field, &variables, id);
        for (index, scope) in [(0, Scope::Local), (1, Scope::Output)] {
            let declaration = &variables[index];
            let result = select(parts, &declaration.id).unwrap();
            assert!(std::ptr::eq(result, declaration));
            assert_eq!(result.scope, scope);
        }
        for invalid in &variables[2..] {
            assert!(select(parts, &invalid.id).is_none());
        }
        let removed = Id::new("removed").unwrap();
        assert!(select(parts, &removed).is_none());
        assert!(select(input, &variables[0].id).is_none());
        let detached = Field {
            role: Role::Output,
            key: "parts",
            ty: FieldType::List,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(select(&detached, &variables[0].id).is_none());
        let duplicate = [
            variables[0].clone(),
            declaration("local_parts", Scalar::Text, Scope::Input),
        ];
        assert!(
            split
                .selected_writable_destination(parts, &duplicate, &variables[0].id)
                .is_none()
        );
    }

    #[test]
    fn date_choices_and_lookup_types_remain_canonical() {
        let date = present(v1("date.boundary")).unwrap();
        let which = date
            .field(directed("date.boundary", &Role::Input, "which"))
            .unwrap();
        assert_eq!(
            which.descriptor.choices,
            Choices::Known(&["start_of_month", "end_of_month"])
        );
        let lookup = present(v1("data.lookup")).unwrap();
        assert_eq!(lookup.authoring, CatalogAuthoring::BindingForm);
        let shapes: Vec<_> = lookup
            .fields()
            .iter()
            .map(|field| {
                (
                    field.identity.role,
                    field.identity.key,
                    &field.descriptor.ty,
                )
            })
            .collect();
        assert_eq!(
            shapes,
            [
                (&Role::Input, "table", &FieldType::DataTable),
                (&Role::Input, "key", &FieldType::Record),
                (&Role::Output, "record", &FieldType::Record),
            ]
        );
        assert_eq!(
            lensweft_catalog::availability("data.lookup", Some(1)),
            Availability::Unsupported
        );
    }

    #[test]
    fn parse_json_initial_offer_is_separate_from_ordinary_factory_forms() {
        let parse = present(v1("data.parse_json")).unwrap();
        assert!(parse.listed_in_studio);
        assert_eq!(parse.authoring, CatalogAuthoring::BindingFormInsertOnly);
        assert!(matches!(
            parse.fields(),
            [input, output]
                if input.identity == directed("data.parse_json", &Role::Input, "text")
                    && input.descriptor.ty == FieldType::Text
                    && output.identity == directed("data.parse_json", &Role::Output, "value")
                    && output.descriptor.ty == FieldType::JSON
        ));
        assert!(
            parse
                .field(directed("data.extract_json", &Role::Output, "value"))
                .is_none()
        );
        let extract = present(v1(super::super::EXTRACT_JSON_ID)).unwrap();
        assert!(extract.listed_in_studio);
        assert_eq!(extract.authoring, CatalogAuthoring::BindingFormInsertOnly);
        let [value, path, output] = extract.extract_json_insert_fields().unwrap();
        assert_eq!(
            (&value.role, value.key, &value.ty),
            (&Role::Input, "value", &FieldType::JSON)
        );
        assert_eq!(
            (&path.role, path.key, &path.ty),
            (&Role::Input, "path", &FieldType::Text)
        );
        assert_eq!(
            (&output.role, output.key, &output.ty),
            (&Role::Output, "value", &FieldType::JSON)
        );
        assert!(
            extract
                .field(directed("data.parse_json", &Role::Output, "value"))
                .is_none()
        );
        assert!(!std::ptr::eq(value, output));
    }

    #[test]
    fn extract_json_insert_requires_signed_directed_literals_and_one_writable_json_identity() {
        use lensweft_editor::{Scalar, Scope, workflow::JsonLiteral};

        let factory = present(v1(super::super::EXTRACT_JSON_ID)).unwrap();
        let rows = factory.extract_json_insert_fields().unwrap();
        let variable = |id, ty, scope| Variable {
            id: Id::new(id).unwrap(),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = [
            variable("json_local", Scalar::Json, Scope::Local),
            variable("json_output", Scalar::Json, Scope::Output),
            variable("record_output", Scalar::Record, Scope::Output),
            variable("text_input", Scalar::Text, Scope::Input),
        ];
        let path = "  opaque $.x  ";
        let args = |id: &Id| Bindings {
            inputs: [
                (
                    "value".into(),
                    Input::Json(JsonLiteral::parse(r#"{"n":9007199254740993.0100}"#).unwrap()),
                ),
                ("path".into(), Input::Text(path.into())),
            ]
            .into(),
            outputs: [("value".into(), id.clone())].into(),
        };
        for v in &vars[..2] {
            let action = factory
                .prepare_extract_json_insertion(rows, args(&v.id), &vars)
                .unwrap();
            assert!(super::super::binding_entry(&action).is_none());
            let Action::Catalog(node) = action else {
                unreachable!()
            };
            assert_eq!(node.bindings().inputs["path"], Input::Text(path.into()));
            assert_eq!(node.bindings().outputs["value"], v.id);
        }
        for id in [&vars[2].id, &vars[3].id, &Id::new("not_declared").unwrap()] {
            assert!(
                factory
                    .prepare_extract_json_insertion(rows, args(id), &vars)
                    .is_none()
            );
        }
        let mut duplicated = vars.to_vec();
        duplicated.push(vars[0].clone());
        assert!(
            factory
                .prepare_extract_json_insertion(rows, args(&vars[0].id), &duplicated)
                .is_none()
        );
        let mut swapped = rows;
        swapped.swap(0, 2);
        assert!(
            factory
                .prepare_extract_json_insertion(swapped, args(&vars[0].id), &vars)
                .is_none()
        );
        let mut reference = args(&vars[0].id);
        reference
            .inputs
            .insert("path".into(), Input::Variable(vars[3].id.clone()));
        assert!(
            factory
                .prepare_extract_json_insertion(rows, reference, &vars)
                .is_none()
        );
    }

    #[test]
    fn existing_hidden_optional_fields_are_not_revealed() {
        let csv = present(v1("csv.read")).unwrap();
        assert_eq!(csv.authoring, CatalogAuthoring::BindingForm);
        let Kind::Action(action) = &csv.descriptor.kind else {
            panic!("expected exact action")
        };
        assert!(action.fields.iter().any(|field| field.key == "schema"));
        assert!(
            csv.field(directed("csv.read", &Role::Input, "schema"))
                .is_none()
        );
    }

    #[test]
    fn business_authoring_is_exact_input_only_and_round_trips_without_runtime() {
        use lensweft_editor::{
            Command, EditError, EditorSession, InsertionSlot, Scalar, Scope, WorkflowDocument,
            workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, WorkflowDraft, decode},
        };

        let business = v1("queue.raise_business");
        let projection = present(business).unwrap();
        assert_eq!(
            projection.authoring,
            CatalogAuthoring::BindingFormInsertOnly
        );
        assert!(projection.listed_in_studio);
        assert!(
            projection
                .fields()
                .iter()
                .all(|row| *row.identity.role == Role::Input)
        );
        assert_eq!(
            lensweft_catalog::availability(business.id, Some(1)),
            Availability::Unsupported
        );
        let [code, message] = projection.fields() else {
            panic!("canonical Business fields");
        };
        let rows = [code.descriptor, message.descriptor];
        assert_eq!(
            rows.map(|field| (&field.role, field.key, &field.ty, field.required)),
            [
                (&Role::Input, "code", &FieldType::Text, true),
                (&Role::Input, "message", &FieldType::Text, false)
            ]
        );
        let id = |s| Id::new(s).unwrap();
        let variable = |key, ty, scope| Variable {
            id: id(key),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = vec![
            variable("code_input", Scalar::Text, Scope::Input),
            variable("message_input", Scalar::Text, Scope::Input),
            variable("local", Scalar::Text, Scope::Local),
            variable("output", Scalar::Text, Scope::Output),
            variable("wrong", Scalar::Boolean, Scope::Input),
        ];
        let bind = |code, message| {
            let mut bindings = Bindings::default();
            bindings.inputs.insert("code".into(), code);
            if let Some(message) = message {
                bindings.inputs.insert("message".into(), message);
            }
            bindings
        };
        let literal = |value: &str| Input::Text(value.into());
        let reference = |key| Input::Variable(id(key));
        let prepare = |bindings| projection.prepare_business_insert(rows, bindings, &vars);
        for code in [
            literal(""),
            literal("  \t "),
            literal(&"é".repeat(MAX_TEXT_BYTES / 2 + 1)),
            reference("local"),
            reference("output"),
            reference("wrong"),
            reference("absent"),
            Input::Boolean(true),
        ] {
            assert!(prepare(bind(code, None)).is_none());
        }
        assert!(prepare(Bindings::default()).is_none());
        assert!(prepare(bind(literal("c"), Some(reference("local")))).is_none());
        assert!(
            prepare(bind(
                literal("c"),
                Some(literal(&"x".repeat(MAX_TEXT_BYTES + 1)))
            ))
            .is_none()
        );
        assert!(prepare(bind(literal(&"é".repeat(MAX_TEXT_BYTES / 2)), None)).is_some());

        let good = bind(literal("  Đơn 0007  "), Some(literal("")));
        let mut forged = good.clone();
        forged.outputs.insert("code".into(), id("output"));
        assert!(prepare(forged).is_none());
        let mut forged = good.clone();
        forged.inputs.insert("extra".into(), literal("x"));
        assert!(prepare(forged).is_none());
        assert!(
            present(v1("system.log"))
                .unwrap()
                .prepare_business_insert(rows, good.clone(), &vars)
                .is_none()
        );
        assert!(
            present(ActionIdentity {
                id: BUSINESS_ID,
                version: 2
            })
            .is_err()
        );
        assert!(
            projection
                .prepare_business_insert([rows[1], rows[0]], good.clone(), &vars)
                .is_none()
        );
        let copied = Field {
            role: Role::Input,
            key: "code",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(
            projection
                .prepare_business_insert([&copied, rows[1]], good.clone(), &vars)
                .is_none()
        );
        let mut ambiguous = vars.clone();
        ambiguous.push(vars[1].clone());
        assert!(
            projection
                .prepare_business_insert(
                    rows,
                    bind(reference("code_input"), Some(reference("message_input"))),
                    &ambiguous,
                )
                .is_none()
        );

        let flow = id("business_authoring_flow");
        let insert = |revision, action| Command::InsertAction {
            slot: InsertionSlot {
                workflow: flow.clone(),
                revision,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("business_step"),
            action,
        };
        for bindings in [
            bind(literal("MISSING_ID"), None),
            good,
            bind(reference("code_input"), Some(reference("message_input"))),
            bind(literal("MISSING_ID"), Some(literal("  private fixture  "))),
        ] {
            let action = prepare(bindings.clone()).unwrap();
            let Action::Catalog(step) = &action else {
                panic!("canonical Business action")
            };
            assert_eq!(step.bindings(), &bindings);
            assert!(super::super::binding_entry(&action).is_none());
            let doc =
                WorkflowDocument::with_variables(flow.clone(), 7, vec![], vars.clone()).unwrap();
            let mut draft = WorkflowDraft::new("Synthetic Business", EditorSession::new(doc));
            let before = draft.to_bytes().unwrap();
            assert_eq!(
                draft.dispatch(insert(6, action.clone())),
                Err(EditError::StaleRevision {
                    expected: 6,
                    actual: 7
                })
            );
            assert_eq!(draft.to_bytes().unwrap(), before);
            draft.dispatch(insert(7, action)).unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            let bytes = draft.to_bytes().unwrap();
            let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
                panic!("qualified authored Business draft reopens as editable");
            };
            assert_eq!(reopened.to_bytes().unwrap(), bytes);
            assert_eq!(reopened.editor().document().variables(), vars);
            draft.dispatch(Command::Undo).unwrap();
            assert!(draft.editor().document().body().is_empty());
            assert_eq!(draft.editor().undo_depth(), 0);
        }

        // Even the small valid Business fields can overflow an already full
        // draft. Use the same exact compact cap witness as the Map guard.
        let doc = WorkflowDocument::with_variables(flow.clone(), 7, vec![], vars).unwrap();
        let seed = WorkflowDraft::new("n", EditorSession::new(doc))
            .to_bytes()
            .unwrap();
        let mut wire: serde_json::Value = serde_json::from_slice(&seed).unwrap();
        let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
        wire["name"] = serde_json::Value::String("n".repeat(padding + 1));
        let full = serde_json::to_vec(&wire).unwrap();
        let OpenedWorkflow::Editable(mut draft) = decode(&full).unwrap() else {
            panic!("existing full draft remains editable");
        };
        assert_eq!(draft.to_bytes().unwrap(), full);
        let action = Action::catalog(business.id, 1, bind(literal("MISSING_ID"), None)).unwrap();
        let original = draft.editor().history_state();
        assert_eq!(
            draft.dispatch(insert(7, action)),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(draft.editor().history_state(), original);
        assert_eq!(draft.to_bytes().unwrap(), full);
    }

    #[test]
    fn environment_factory_saves_only_opaque_declared_text_without_grant() {
        use lensweft_catalog::Effect;
        use lensweft_editor::{
            Command, EditError, EditorSession, InsertionSlot, Scalar, Scope, WorkflowDocument,
            workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, WorkflowDraft, decode},
        };

        let env = present(v1("system.environment")).unwrap();
        let Kind::Action(descriptor) = &env.descriptor.kind else {
            panic!("existing environment descriptor")
        };
        assert_eq!(descriptor.effect, Effect::Read);
        assert_eq!(descriptor.capabilities, ["system.inspect"]);
        assert_eq!(env.authoring, CatalogAuthoring::BindingFormInsertOnly);
        assert_eq!(
            lensweft_catalog::availability(env.identity.id, Some(1)),
            Availability::Unsupported
        );
        let [name, output] = env.fields() else {
            panic!("expected the two directed rows")
        };
        assert_eq!(
            name.identity,
            directed(env.identity.id, &Role::Input, "name")
        );
        assert_eq!(
            output.identity,
            directed(env.identity.id, &Role::Output, "value")
        );
        let rows = [name.descriptor, output.descriptor];

        let id = |s| Id::new(s).unwrap();
        let variable = |key, ty, scope| Variable {
            id: id(key),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = vec![
            variable("name_a", Scalar::Text, Scope::Input),
            variable("name_b", Scalar::Text, Scope::Input),
            variable("out_a", Scalar::Text, Scope::Local),
            variable("out_b", Scalar::Text, Scope::Output),
            variable("wrong", Scalar::Boolean, Scope::Input),
        ];
        let bind = |input, dest| Bindings {
            inputs: [("name".into(), input)].into(),
            outputs: [("value".into(), id(dest))].into(),
        };
        let literal = Input::Text("  SYNTHETIC_É_0007  ".into());
        let reference = |key| Input::Variable(id(key));
        let good = bind(literal.clone(), "out_a");
        let prepare = |b| env.prepare_environment_insertion(rows, b, &vars);
        for invalid in [
            bind(reference("out_a"), "out_b"),
            bind(reference("wrong"), "out_b"),
            bind(literal.clone(), "name_b"),
            bind(literal.clone(), "absent"),
            bind(Input::Boolean(true), "out_b"),
            Bindings::default(),
        ] {
            assert!(prepare(invalid).is_none());
        }
        assert!(
            env.prepare_environment_insertion([rows[1], rows[0]], good.clone(), &vars)
                .is_none()
        );
        let detached = Field {
            key: rows[0].key,
            role: Role::Input,
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(
            env.prepare_environment_insertion([&detached, rows[1]], good.clone(), &vars)
                .is_none()
        );
        let foreign = present(v1("text.trim")).unwrap();
        assert!(
            env.prepare_environment_insertion(
                [foreign.fields()[0].descriptor, rows[1]],
                good.clone(),
                &vars
            )
            .is_none()
        );
        for (binding, index) in [(good.clone(), 2), (bind(reference("name_b"), "out_b"), 1)] {
            let mut duplicate = vars.clone();
            duplicate.push(vars[index].clone());
            assert!(
                env.prepare_environment_insertion(rows, binding, &duplicate)
                    .is_none()
            );
        }
        assert!(
            present(ActionIdentity {
                id: env.identity.id,
                version: 2
            })
            .is_err()
        );

        let workflow = id("environment_authoring");
        let insert = |revision, action| Command::InsertAction {
            slot: InsertionSlot {
                workflow: workflow.clone(),
                revision,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("author_step"),
            action,
        };
        for original in [good, bind(reference("name_b"), "out_b")] {
            let action = prepare(original.clone()).unwrap();
            let Action::Catalog(node) = &action else {
                panic!("typed authoring only")
            };
            assert_eq!(node.bindings(), &original);
            assert!(super::super::binding_entry(&action).is_none());
            let doc = WorkflowDocument::with_variables(workflow.clone(), 7, vec![], vars.clone())
                .unwrap();
            let mut draft = WorkflowDraft::new("Authoring only", EditorSession::new(doc));
            let before = draft.to_bytes().unwrap();
            assert_eq!(
                draft.dispatch(insert(6, action.clone())),
                Err(EditError::StaleRevision {
                    expected: 6,
                    actual: 7
                })
            );
            let expanded = prepare(bind(
                Input::Text("\"".repeat(MAX_WORKFLOW_BYTES / 2)),
                "out_a",
            ))
            .unwrap();
            assert_eq!(
                draft.dispatch(insert(7, expanded)),
                Err(EditError::InvalidBinding)
            );
            assert_eq!(draft.to_bytes().unwrap(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
            draft.dispatch(insert(7, action)).unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            let wire = draft.to_bytes().unwrap();
            let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
                panic!("reopen")
            };
            assert_eq!(reopened.to_bytes().unwrap(), wire);
            assert_eq!(reopened.editor().document().variables(), vars);
            let lensweft_editor::Node::Action {
                action: Action::Catalog(saved),
                ..
            } = &reopened.editor().document().body()[0]
            else {
                panic!("canonical directed action");
            };
            assert_eq!(saved.bindings(), &original);
            draft.dispatch(Command::Undo).unwrap();
            assert!(draft.editor().document().body().is_empty());
            assert_eq!(draft.editor().undo_depth(), 0);
        }
    }

    #[test]
    fn date_add_factory_requires_exact_directed_literals_and_declared_date_scopes() {
        use lensweft_editor::{Date, Scalar, Scope};
        let projection = present(v1(crate::catalog::DATE_ADD_ID)).unwrap();
        let rows = super::super::date_add_v1_fields().unwrap();
        let id = |raw| Id::new(raw).unwrap();
        let variables = [
            Variable {
                id: id("in_date"),
                name: "Same".into(),
                ty: Scalar::Date,
                scope: Scope::Input,
            },
            Variable {
                id: id("local_date"),
                name: "Same".into(),
                ty: Scalar::Date,
                scope: Scope::Local,
            },
            Variable {
                id: id("out_date"),
                name: "Same".into(),
                ty: Scalar::Date,
                scope: Scope::Output,
            },
            Variable {
                id: id("in_text"),
                name: "Same".into(),
                ty: Scalar::Text,
                scope: Scope::Input,
            },
        ];
        let prepare = |value, amount, unit, output| {
            projection.prepare_date_add_insertion(
                rows,
                Bindings {
                    inputs: [
                        ("value".into(), value),
                        ("amount".into(), amount),
                        ("unit".into(), unit),
                    ]
                    .into(),
                    outputs: [("date".into(), id(output))].into(),
                },
                &variables,
            )
        };
        let date = || Input::Date(Date::from_wire("2024-02-29").unwrap());
        let day = || Input::Text("day".into());
        for (source, target) in [
            (date(), "local_date"),
            (Input::Variable(id("in_date")), "out_date"),
        ] {
            let action = prepare(source.clone(), Input::Integer(-1), day(), target).unwrap();
            let Action::Catalog(step) = &action else {
                panic!("exact Date Add action");
            };
            assert_eq!(step.bindings().inputs["value"], source);
            assert_eq!(step.bindings().inputs["amount"], Input::Integer(-1));
            assert_eq!(step.bindings().inputs["unit"], day());
            assert_eq!(step.bindings().outputs["date"], id(target));
            assert!(super::super::binding_entry(&action).is_none());
        }
        for bad in ["local_date", "out_date", "in_text", "retired"] {
            assert!(
                prepare(
                    Input::Variable(id(bad)),
                    Input::Integer(1),
                    day(),
                    "out_date"
                )
                .is_none()
            );
        }
        assert!(prepare(date(), Input::Text("1".into()), day(), "local_date").is_none());
        assert!(
            prepare(
                date(),
                Input::Integer(1),
                Input::Text("month".into()),
                "out_date"
            )
            .is_none()
        );
        assert!(
            prepare(
                date(),
                Input::Integer(1),
                Input::Variable(id("in_text")),
                "out_date"
            )
            .is_none()
        );
        assert!(prepare(date(), Input::Integer(1), day(), "in_date").is_none());
        assert!(prepare(date(), Input::Integer(i64::MAX), day(), "out_date").is_none());
        let valid = prepare(date(), Input::Integer(0), day(), "out_date").unwrap();
        let Action::Catalog(node) = valid else {
            panic!("zero days is still explicit");
        };
        let mut exchanged = rows;
        exchanged.swap(0, 3);
        assert!(
            projection
                .prepare_date_add_insertion(exchanged, node.bindings().clone(), &variables)
                .is_none()
        );
        let mut repeated = variables.to_vec();
        repeated.push(variables[2].clone());
        assert!(
            projection
                .prepare_date_add_insertion(rows, node.bindings().clone(), &repeated)
                .is_none()
        );
    }

    #[test]
    fn date_format_factory_keeps_date_literal_and_exact_optional_locale_through_editor() {
        use lensweft_editor::{Date, Scalar, Scope};
        let projection = present(v1(super::super::DATE_FORMAT_ID)).unwrap();
        let rows = projection.date_format_insert_fields().unwrap();
        let id = |raw| Id::new(raw).unwrap();
        let vars = [
            ("date_input", Scalar::Date, Scope::Input),
            ("locale_in", Scalar::Text, Scope::Input),
            ("out", Scalar::Text, Scope::Output),
            ("other", Scalar::Date, Scope::Local),
        ]
        .map(|(raw, ty, scope)| Variable {
            id: id(raw),
            name: "Same".into(),
            ty,
            scope,
        });
        let binding = |locale: Option<Input>| {
            let mut inputs = [
                (
                    "value".into(),
                    Input::Date(Date::from_wire("2000-02-29").unwrap()),
                ),
                (
                    "format".into(),
                    Input::Text("  opaque 0007 \t\r\n  ".into()),
                ),
            ]
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>();
            inputs.extend(locale.into_iter().map(|value| ("locale".into(), value)));
            Bindings {
                inputs,
                outputs: [("text".into(), id("out"))].into(),
            }
        };
        for locale in [
            None,
            Some(Input::Text(String::new())),
            Some(Input::Text("  user-locale  ".into())),
            Some(Input::Variable(id("locale_in"))),
        ] {
            let bindings = binding(locale);
            let actual = projection.prepare_date_format_insertion(rows, bindings.clone(), &vars);
            let expected = Action::catalog(super::super::DATE_FORMAT_ID, 1, bindings).unwrap();
            assert_eq!(actual.as_ref(), Some(&expected));
            assert!(super::super::binding_entry(&expected).is_none());
        }
        let baseline = binding(None);
        let mut wrong_order = rows;
        wrong_order.swap(1, 2);
        assert!(
            projection
                .prepare_date_format_insertion(wrong_order, baseline.clone(), &vars)
                .is_none()
        );
        let lookalike = Field {
            key: "value",
            role: Role::Input,
            ty: FieldType::Any,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(
            projection
                .prepare_date_format_insertion(
                    [&lookalike, rows[1], rows[2], rows[3]],
                    baseline.clone(),
                    &vars,
                )
                .is_none()
        );
        for (key, invalid) in [
            ("value", Input::Variable(id("date_input"))),
            ("value", Input::Text("2000-02-29".into())),
            ("format", Input::Variable(id("out"))),
            ("locale", Input::Variable(id("other"))),
        ] {
            let mut wrong = baseline.clone();
            wrong.inputs.insert(key.into(), invalid);
            assert!(
                projection
                    .prepare_date_format_insertion(rows, wrong, &vars)
                    .is_none()
            );
        }
        for invalid in ["locale_in", "other", "missing"] {
            let mut wrong = baseline.clone();
            wrong.outputs.insert("text".into(), id(invalid));
            assert!(
                projection
                    .prepare_date_format_insertion(rows, wrong, &vars)
                    .is_none()
            );
        }
        let mut repeated = vars.to_vec();
        repeated.push(vars[2].clone());
        assert!(
            projection
                .prepare_date_format_insertion(rows, baseline, &repeated)
                .is_none()
        );
        assert!(
            present(ActionIdentity {
                id: super::super::DATE_FORMAT_ID,
                version: 2
            })
            .is_err()
        );
        assert_eq!(
            lensweft_catalog::availability(super::super::DATE_FORMAT_ID, Some(1)),
            Availability::Unsupported
        );
    }

    #[test]
    fn date_parse_initial_factory_requires_canonical_rows_and_existing_declarations() {
        use lensweft_editor::{Scalar, Scope};
        let f = present(v1("date.parse")).unwrap();
        let rows = super::super::date_parse_v1_fields().unwrap();
        let id = |name| Id::new(name).unwrap();
        let vars = [
            ("first_text", Scope::Input, Scalar::Text),
            ("second_text", Scope::Input, Scalar::Text),
            ("text_local", Scope::Local, Scalar::Text),
            ("date_input", Scope::Input, Scalar::Date),
            ("date_out", Scope::Output, Scalar::Date),
        ]
        .map(|(name, scope, ty)| Variable {
            id: id(name),
            name: "Same".into(),
            scope,
            ty,
        });
        let bindings = |timezone: Option<Input>, destination| {
            let mut inputs = Bindings {
                inputs: [
                    ("text".into(), Input::Variable(id("second_text"))),
                    ("format".into(), Input::Text("  opaque  ".into())),
                ]
                .into(),
                outputs: [("date".into(), id(destination))].into(),
            };
            if let Some(timezone) = timezone {
                inputs.inputs.insert("timezone".into(), timezone);
            }
            inputs
        };
        for timezone in [
            None,
            Some(Input::Text(String::new())),
            Some(Input::Text("  unknown 0007  ".into())),
            Some(Input::Variable(id("first_text"))),
        ] {
            let wire = bindings(timezone, "date_out");
            let actual = f.prepare_date_parse_insertion(rows, wire.clone(), &vars);
            assert_eq!(
                actual,
                Some(Action::catalog("date.parse", 1, wire).unwrap())
            );
        }
        for input in ["text_local", "missing"] {
            let wrong = bindings(Some(Input::Variable(id(input))), "date_out");
            assert!(f.prepare_date_parse_insertion(rows, wrong, &vars).is_none());
        }
        let wrong = bindings(None, "date_input");
        assert!(f.prepare_date_parse_insertion(rows, wrong, &vars).is_none());
        let mut exchanged = rows;
        exchanged.swap(0, 1);
        assert!(
            f.prepare_date_parse_insertion(exchanged, bindings(None, "date_out"), &vars)
                .is_none()
        );
        let valid = Action::catalog("date.parse", 1, bindings(None, "date_out")).unwrap();
        assert!(super::super::binding_entry(&valid).is_none());
    }
    #[test]
    fn excel_read_factory_selects_exact_directed_rows_and_existing_destination_without_run() {
        let factory = present(v1(super::super::EXCEL_READ_FILE_ID)).unwrap();
        const EXCEL_READ_FILE_ID: &str = lensweft_editor::EXCEL_READ_FILE_ID;
        assert!(factory.listed_in_studio);
        assert_eq!(factory.authoring, CatalogAuthoring::BindingFormInsertOnly);
        assert_eq!(
            lensweft_catalog::availability(EXCEL_READ_FILE_ID, Some(1)),
            Availability::Unsupported
        );
        let [path, sheet, range, table] = factory.fields() else {
            panic!("expected four inert Excel authoring fields")
        };
        assert_eq!(
            [path, sheet, range, table].map(|row| (&row.descriptor.role, row.descriptor.key)),
            [
                (&Role::Input, "path"),
                (&Role::Input, "sheet"),
                (&Role::Input, "range"),
                (&Role::Output, "table"),
            ]
        );
        let rows = [path, sheet, range, table].map(|row| row.descriptor);
        let variables = [
            Variable {
                id: Id::new("input_sheet").unwrap(),
                name: "Sheet".into(),
                ty: lensweft_editor::Scalar::Text,
                scope: lensweft_editor::Scope::Input,
            },
            Variable {
                id: Id::new("rows").unwrap(),
                name: "Rows".into(),
                ty: lensweft_editor::Scalar::DataTable,
                scope: lensweft_editor::Scope::Output,
            },
        ];
        let bindings = Bindings {
            inputs: [
                ("path".into(), Input::FilePath("  inert.xlsx ".into())),
                ("sheet".into(), Input::Variable(variables[0].id.clone())),
                ("range".into(), Input::Text(String::new())),
            ]
            .into(),
            outputs: [("table".into(), variables[1].id.clone())].into(),
        };
        let Some(Action::Catalog(action)) =
            factory.prepare_excel_read_file_insertion(rows, bindings.clone(), &variables, &[])
        else {
            panic!("valid ordered Excel bindings must use the actual Editor")
        };
        assert_eq!(action.bindings(), &bindings);
        for bad in [
            [rows[1], rows[0], rows[2], rows[3]],
            [
                rows[0],
                rows[1],
                rows[2],
                present(v1("csv.read"))
                    .unwrap()
                    .field(directed("csv.read", &Role::Output, "table"))
                    .unwrap()
                    .descriptor,
            ],
        ] {
            assert!(
                factory
                    .prepare_excel_read_file_insertion(bad, bindings.clone(), &variables, &[])
                    .is_none()
            );
        }
        let mut private = variables.clone();
        private[0].scope = lensweft_editor::Scope::Local;
        assert!(
            factory
                .prepare_excel_read_file_insertion(rows, bindings.clone(), &private, &[])
                .is_none()
        );
        let mut duplicate = variables.to_vec();
        duplicate.push(variables[1].clone());
        assert!(
            factory
                .prepare_excel_read_file_insertion(rows, bindings, &duplicate, &[])
                .is_none()
        );
    }
}
