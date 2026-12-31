//! Typed authoring only. A path is inert workflow data.
use super::*;
use crate::catalog::{
    BUSINESS_ID, ENVIRONMENT_ID, FILE_LIST_ID, FORMAT_ID, Msg, NOTIFY_ID, REGEX_ID,
    action_factory::{ActionIdentity, present},
    file_list_authoring_fields, file_mkdir_authoring_fields, file_unzip_authoring_fields,
};
use crate::catalog::{FILE_COPY_ID, FILE_INFO_ID, FILE_MOVE_ID, file_transfer_authoring_fields};
use crate::saved_date_parse;

const REQUEST_INPUT_NO_EXECUTION: Msg = Msg::Source(
    "Editing only · This action will not prompt or start a timer",
    "Chỉ chỉnh sửa · Không mở hộp thoại nhập liệu hoặc bộ đếm thời gian",
);
const REQUEST_INPUT_NO_RECORD: Msg = Msg::Source(
    "No writable Record destination",
    "Không có mục dữ liệu Record đích có thể ghi",
);

const NO_JSON_DESTINATION: Msg = Msg::Source(
    "No writable JSON data item",
    "Không có mục dữ liệu JSON có thể ghi",
);
const SELECT_JSON_DESTINATION: Msg = Msg::Source(
    "Choose a JSON data item destination.",
    "Chọn mục dữ liệu JSON đích.",
);

fn parse_json_insert_fields(entry: &Entry) -> Option<(&'static Field, &'static Field)> {
    ((entry.id, entry.version) == ("data.parse_json", 1) && entry.factory_insert_only())
        .then(portable_json_draft::parse_json_fields)
        .flatten()
}

fn parse_json_insert_literal<'a>(entry: &Entry, rows: &'a [Row]) -> Option<&'a Entity<TextInput>> {
    let (source, destination) = parse_json_insert_fields(entry)?;
    let [input, output] = rows else {
        return None;
    };
    if !std::ptr::eq(source, input.field)
        || !std::ptr::eq(destination, output.field)
        || input.text_modes.is_some()
        || !input.choices.is_empty()
    {
        return None;
    }
    input.literal()
}

const NO_SESSION_DESTINATION: Msg = Msg::Source(
    "No writable Record destination",
    "Không có mục dữ liệu Record đích có thể ghi",
);

#[path = "file_form/browser_target.rs"]
mod browser_target;
use browser_target::BrowserTargetDraft;

#[path = "file_form/configuration_header.rs"]
mod configuration_header;
#[path = "file_form/csv_check.rs"]
mod csv_check;
#[path = "file_form/excel_session_insert.rs"]
mod excel_session_insert;
#[path = "file_form/field_anatomy.rs"]
pub(super) mod field_anatomy;
#[path = "file_form/inline_edit.rs"]
mod inline_edit;
#[path = "file_form/mode_presentation.rs"]
mod mode_presentation;
#[path = "file_form/path_browse.rs"]
mod path_browse;
#[path = "file_form/prior_text_picker.rs"]
mod prior_text_picker;
#[path = "file_form/pure.rs"]
mod pure;
#[path = "file_form/saved_all.rs"]
mod saved_all;
#[path = "file_form/saved_fields.rs"]
mod saved_fields;
#[path = "file_form/saved_values.rs"]
mod saved_values;
#[path = "file_form/shared_field_edit.rs"]
mod shared_field_edit;
#[path = "step_rows_view.rs"]
mod step_rows_view;
#[path = "file_form/wait_duration_units.rs"]
mod wait_duration_units;
use crate::catalog::{Group, MONTH_BOUNDARIES, binding_label, month_boundary_field};
use excel_session_insert::RowKind as ExcelSessionRow;
use lensweft_catalog::{Field, FieldType, MonthBoundary, Role as FieldRole};
use lensweft_editor::{
    Binding, Bindings, Change, EditError, Id, Input, Scalar, Scope, TextField, Variable,
};
use saved_fields::SavedField;

// This submission is consumed only by the full Studio BindingForm.
impl crate::catalog::action_factory::ActionPresentation {
    /// Preserve Catalog's exact Any declaration without admitting any new Any modes.
    pub(crate) fn prepare_set_variable_text_insertion(
        &self,
        rows: [&Field; 2],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [input, output] =
            Self::ordered_insert_submission(self.set_variable_text_insert_fields()?, rows)?;
        if !matches!(bindings.inputs.get(input.key), Some(Input::Text(_))) {
            return None;
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(super) fn choose_folder_insert_fields(&self) -> Option<[&'static Field; 1]> {
        if (self.identity.id, self.identity.version) != (crate::catalog::SYSTEM_CHOOSE_FOLDER_ID, 1)
            || self.authoring
                != crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection([crate::catalog::system_choose_folder_authoring_field()?])
    }

    /// A declared FolderPath only; this never opens an OS chooser.
    pub(super) fn prepare_choose_folder_insert(
        &self,
        output: &Field,
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [output] =
            Self::ordered_insert_submission(self.choose_folder_insert_fields()?, [output])?;
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(super) fn choose_file_insert_fields(&self) -> Option<[&'static Field; 2]> {
        if (self.identity.id, self.identity.version) != (crate::catalog::SYSTEM_CHOOSE_FILE_ID, 1)
            || self.authoring
                != crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(crate::catalog::system_choose_file_authoring_fields()?)
    }

    /// Stage the optional typed filter and existing FilePath only. Never open a chooser.
    pub(super) fn prepare_choose_file_insert(
        &self,
        rows: [&Field; 2],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [filter, output] =
            Self::ordered_insert_submission(self.choose_file_insert_fields()?, rows)?;
        if let Some(Input::Variable(id)) = bindings.inputs.get(filter.key) {
            self.selected_workflow_input(filter, variables, id)?;
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(crate) fn system_session_insert_fields(&self) -> Option<[&'static Field; 1]> {
        if (self.identity.id, self.identity.version) != (crate::catalog::SYSTEM_SESSION_ID, 1)
            || self.authoring
                != crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection([crate::catalog::system_session_v1_field()?])
    }

    /// Stage only an existing writable Record. Nothing observes or reads the OS session.
    pub(crate) fn prepare_system_session_insertion(
        &self,
        row: &Field,
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [output] =
            Self::ordered_insert_submission(self.system_session_insert_fields()?, [row])?;
        if !bindings.inputs.is_empty() || bindings.outputs.len() != 1 {
            return None;
        }
        let selected = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, selected)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Draft an output binding only. No clipboard value is read.
    pub(crate) fn prepare_clipboard_read_insertion(
        &self,
        row: &Field,
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [text] = Self::ordered_insert_submission([self.clipboard_read_insert_field()?], [row])?;
        if !bindings.inputs.is_empty() || bindings.outputs.len() != 1 {
            return None;
        }
        self.selected_writable_destination(text, variables, bindings.outputs.get(text.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(super) fn file_info_insert_fields(&self) -> Option<[&'static Field; 2]> {
        if (self.identity.id, self.identity.version) != (FILE_INFO_ID, 1)
            || self.authoring
                != crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(crate::catalog::file_info_v1_fields()?)
    }

    /// Earlier Text paths must come from the Editor at the form's exact position.
    pub(super) fn prepare_file_info_insert(
        &self,
        path: &Field,
        output: &Field,
        bindings: Bindings,
        variables: &[Variable],
        earlier_paths: &[&Id],
    ) -> Result<Action, EditError> {
        let [path, output] = Self::ordered_insert_submission(
            self.file_info_insert_fields()
                .ok_or(EditError::InvalidBinding)?,
            [path, output],
        )
        .ok_or(EditError::InvalidBinding)?;
        match bindings.inputs.get(path.key) {
            Some(Input::FilePath(value)) if !value.trim().is_empty() => (),
            Some(Input::Variable(id)) if earlier_paths.contains(&id) => (),
            Some(Input::Variable(id)) => {
                self.selected_workflow_input(path, variables, id)
                    .ok_or(EditError::InvalidScope)?;
            }
            _ => return Err(EditError::InvalidBinding),
        }
        self.selected_writable_destination(
            output,
            variables,
            bindings
                .outputs
                .get(output.key)
                .ok_or(EditError::InvalidBinding)?,
        )
        .ok_or(EditError::InvalidScope)?;
        Action::catalog(self.identity.id, self.identity.version, bindings)
    }

    pub(super) fn file_transfer_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if self.authoring != crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(crate::catalog::file_transfer_authoring_fields(
            self.identity.id,
            self.identity.version,
        )?)
    }

    /// Reuse the canonical declaration and shape validation; Editor owns the wire.
    pub(super) fn prepare_file_transfer_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [source, destination, _, output] =
            Self::ordered_insert_submission(self.file_transfer_insert_fields()?, rows)?;
        for field in [source, destination] {
            if let Some(Input::Variable(id)) = bindings.inputs.get(field.key) {
                self.selected_declared_reference(field, variables, id)?;
            }
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(crate) fn request_input_insert_fields(&self) -> Option<[&'static Field; 3]> {
        if (self.identity.id, self.identity.version)
            != (
                crate::catalog::SYSTEM_REQUEST_INPUT_ID,
                crate::catalog::SYSTEM_REQUEST_INPUT_VERSION,
            )
            || self.authoring
                != crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(crate::catalog::request_input_v2_fields()?)
    }

    pub(crate) fn prepare_request_input_insertion(
        &self,
        rows: [&Field; 3],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [_, _, values] =
            Self::ordered_insert_submission(self.request_input_insert_fields()?, rows)?;
        self.selected_writable_destination(values, variables, bindings.outputs.get(values.key)?)?;
        Action::request_input_v2(bindings, variables).ok()
    }
}

fn month_boundary_label(choice: MonthBoundary) -> Msg {
    match choice {
        MonthBoundary::Start => Msg::Source("Start of month", "Đầu tháng"),
        MonthBoundary::End => Msg::Source("End of month", "Cuối tháng"),
    }
}

#[derive(Clone, Copy)]
pub(super) enum FormMode {
    Insert,
    Single(&'static Field),
    All,
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "file_form/action_factory_wiring_test.rs"]
mod action_factory_wiring_test;

#[cfg(test)]
#[path = "file_form/lookup_test.rs"]
mod lookup_test;

#[cfg(all(test, debug_assertions))]
#[path = "file_form/browser_heading_test.rs"]
mod browser_heading_test;

#[cfg(all(test, debug_assertions))]
#[path = "file_form/recipe_test.rs"]
mod recipe_test;

#[cfg(test)]
#[path = "file_form/date_test.rs"]
mod date_test;

#[cfg(all(test, debug_assertions, target_os = "linux"))]
#[path = "file_form/inline_configuration_refusal_test.rs"]
mod inline_configuration_refusal_test;

#[path = "file_form/inline_configuration_refusal.rs"]
mod inline_configuration_refusal;

#[path = "file_form/properties_sections.rs"]
mod properties_sections;

#[path = "file_form/ordinary_choice_labels.rs"]
mod ordinary_choice_labels;

#[path = "file_form/typed_editors.rs"]
mod typed_editors;
use typed_editors::{LiteralEditor, month_boundary_input};

#[path = "file_form/format_text_insert.rs"]
mod format_text_insert;

#[path = "file_form/regex_insert.rs"]
mod regex_insert;

#[path = "file_form/collision_choice.rs"]
mod collision_choice;
use collision_choice::CollisionChoice;

#[path = "file_form/write_text_insert.rs"]
mod write_text_insert;

#[path = "file_form/folder_insert.rs"]
mod folder_insert;

#[path = "file_form/destination_picker.rs"]
pub(super) mod destination_picker;

#[path = "file_form/factory_rows.rs"]
mod factory_rows;
use factory_rows::{form_fields, retains_legacy_file_path};

#[path = "file_form/saved_excel_read_destination.rs"]
mod saved_excel_read_destination;

#[path = "file_form/saved_map_destination.rs"]
mod saved_map_destination;
use saved_map_destination::InputRow as MapInputRow;

#[cfg(all(test, debug_assertions, any(target_os = "linux", windows)))]
#[path = "file_form/saved_map_source_test.rs"]
mod saved_map_source_test;

#[path = "file_form/saved_format_destination.rs"]
mod saved_format_destination;

#[path = "file_form/saved_format_template.rs"]
mod saved_format_template;

#[path = "file_form/saved_format_values.rs"]
mod saved_format_values;

#[path = "file_form/saved_regex_destination.rs"]
mod saved_regex_destination;

#[path = "file_form/saved_regex_input.rs"]
mod saved_regex_input;

#[path = "file_form/saved_parse_json_destination.rs"]
mod saved_parse_json_destination;

#[path = "file_form/saved_parse_json_source.rs"]
mod saved_parse_json_source;

#[path = "file_form/saved_extract_json_destination.rs"]
mod saved_extract_json_destination;

#[path = "file_form/saved_set_variable_destination.rs"]
mod saved_set_variable_destination;

/// Exact existing private saved Set Text literal editor presentation.
pub(super) fn saved_set_text_literal_check<'a>(
    action: &'a Action,
    variables: &[Variable],
) -> Option<(&'static Entry, &'static Field, &'a str)> {
    saved_set_variable_destination::literal_for_action(action, variables)
}

#[path = "file_form/saved_file_write_text_path.rs"]
mod saved_file_write_text_path;

#[path = "file_form/saved_file_transfer.rs"]
mod saved_file_transfer;

#[path = "file_form/saved_file_list.rs"]
mod saved_file_list;

#[path = "file_form/saved_rename.rs"]
mod saved_rename;

#[path = "file_form/saved_local_ui.rs"]
mod saved_local_ui;
#[path = "file_form/saved_request_input.rs"]
mod saved_request_input;
#[path = "file_form/web.rs"]
mod web;

fn saved_form_fields(entry: &Entry, mode: FormMode) -> Option<Vec<&'static Field>> {
    if let Some(field) = log_message_field(entry) {
        return matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
            .then_some(vec![field]);
    }
    if matches!(mode, FormMode::All)
        && let Some(fields) = saved_file_write_text_path::all_fields(entry)
    {
        return Some(fields.into_iter().collect());
    }

    if entry.file_list_insert() && !matches!(mode, FormMode::Insert) {
        return match mode {
            FormMode::Single(field) => Some(vec![saved_file_list::field(entry, field)?]),
            _ => None,
        };
    }

    if entry.file_transfer_insert() && !matches!(mode, FormMode::Insert) {
        return match mode {
            FormMode::Single(field) => Some(vec![saved_file_transfer::field(entry, field)?]),
            _ => None,
        };
    }

    if let Some(field) = saved_request_input::selected_field(entry, mode) {
        return Some(vec![field]);
    }
    if let Some(fields) = saved_all::fields(entry, mode) {
        return Some(fields);
    }
    if entry.rename_insert() && !matches!(mode, FormMode::Insert) {
        return match mode {
            FormMode::Single(field) if saved_rename::RowKind::for_field(entry, field).is_some() => {
                Some(vec![field])
            }
            _ => None,
        };
    }
    if let Some(encoding) = saved_file_write_text_path::encoding_field_for_entry(entry)
        && matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, encoding))
    {
        return Some(vec![encoding]);
    }
    if let Some(output) = saved_file_write_text_path::output_field_for_entry(entry)
        && matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, output))
    {
        return Some(vec![output]);
    }
    if let Some(text) = saved_file_write_text_path::text_field_for_entry(entry)
        && matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, text))
    {
        return Some(vec![text]);
    }
    if let Some(field) = saved_map_destination::field_for_entry(entry)
        .or_else(|| saved_excel_read_destination::field_for_entry(entry))
        .or_else(|| saved_excel_read_destination::input_field_for_entry(entry))
        .or_else(|| saved_map_destination::input_field_for_entry(entry))
        .or_else(|| saved_date_parse::saved_date_parse_destination_field(entry))
        .or_else(|| saved_format_destination::field_for_entry(entry))
        .or_else(|| saved_format_template::field_for_entry(entry))
        .or_else(|| saved_format_values::field_for_entry(entry))
        .or_else(|| saved_regex_input::field_for_entry(entry))
        .or_else(|| saved_regex_destination::field_for_entry(entry))
        .or_else(|| saved_parse_json_destination::field_for_entry(entry))
        .or_else(|| saved_parse_json_source::field_for_entry(entry))
        .or_else(|| saved_extract_json_destination::field_for_entry(entry))
        .or_else(|| saved_set_variable_destination::field_for_entry(entry))
        .or_else(|| saved_set_variable_destination::literal_for_entry(entry))
        .or_else(|| saved_file_write_text_path::field_for_entry(entry))
    {
        return matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
            .then_some(vec![field]);
    }
    form_fields(entry, mode)
}

fn log_message_field(entry: &Entry) -> Option<&'static Field> {
    (entry.id == crate::catalog::LOG.id && entry.version == crate::catalog::LOG.version)
        .then(|| entry.fields().next())
        .flatten()
}

/// What Properties calls a field of the selected step.
pub(super) fn step_field_name(draft: &Draft, index: usize, locale: Locale) -> Option<&'static str> {
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    let field = binding_entry(action)?.fields().nth(index)?;
    Some(field_anatomy::caption(field, label(field, locale), locale))
}

pub(super) fn all_fields_entry(draft: &Draft) -> Option<&'static Entry> {
    saved_all::editable(draft)
}

/// Computed File Info paths available before the selected saved step.
pub(super) fn saved_file_info_prior_paths(draft: &Draft) -> Vec<&Id> {
    let (Some([path, _]), Some(node)) = (crate::catalog::file_info_v1_fields(), &draft.selected)
    else {
        return Vec::new();
    };
    let document = draft.document();
    draft
        .editor()
        .prior_produced_text_sources(
            lensweft_editor::PriorTextTarget::Saved {
                workflow: document.id(),
                revision: document.revision(),
                node,
            },
            FILE_INFO_ID,
            1,
            path,
            None,
        )
        .unwrap_or_default()
}

fn form_label(entry: &Entry, field: &Field, locale: Locale) -> &'static str {
    if saved_file_write_text_path::output_field_for_entry(entry)
        .is_some_and(|output| std::ptr::eq(output, field))
    {
        return locale.label(saved_file_write_text_path::OUTPUT_LABEL);
    }
    if let Some(row) = MapInputRow::for_entry(entry).filter(|row| {
        row.canonical_field()
            .is_some_and(|input| std::ptr::eq(input, field))
    }) {
        locale.label(row.label())
    } else if saved_map_destination::field_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_map_destination::LABEL)
    } else if saved_excel_read_destination::field_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_excel_read_destination::LABEL)
    } else if let Some(input) =
        saved_excel_read_destination::SavedInput::for_entry(entry).filter(|input| {
            input
                .canonical()
                .is_some_and(|canonical| std::ptr::eq(canonical, field))
        })
    {
        locale.label(input.label())
    } else if saved_date_parse::saved_date_parse_destination_field(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_date_parse::DESTINATION_LABEL)
    } else if saved_file_write_text_path::text_field_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_file_write_text_path::TEXT_LABEL)
    } else if saved_file_write_text_path::encoding_field_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(Msg::FieldEncoding)
    } else if saved_format_values::field_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_format_values::LABEL)
    } else if saved_format_destination::field_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_format_destination::LABEL)
    } else if saved_parse_json_destination::field_for_entry(entry)
        .or_else(|| saved_extract_json_destination::field_for_entry(entry))
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_parse_json_destination::LABEL)
    } else if saved_parse_json_source::field_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_parse_json_source::LABEL)
    } else if saved_set_variable_destination::field_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_set_variable_destination::LABEL)
    } else if saved_set_variable_destination::literal_for_entry(entry)
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
    {
        locale.label(saved_set_variable_destination::LITERAL_LABEL)
    } else {
        label(field, locale)
    }
}

fn rename_source_field(field: &Field) -> bool {
    crate::catalog::rename_v2_fields().is_some_and(|[source, _, _, _]| std::ptr::eq(field, source))
}

fn pdf_insert_field_action(field: &Field, position: usize) -> Option<&'static str> {
    use crate::catalog::{PDF_EXTRACT_ID, PDF_SPLIT_ID, pdf_pages_v1_fields};
    [PDF_EXTRACT_ID, PDF_SPLIT_ID].into_iter().find(|id| {
        pdf_pages_v1_fields(id)
            .and_then(|fields| fields.get(position).copied())
            .is_some_and(|canonical| std::ptr::eq(field, canonical))
    })
}

fn file_collection_field_action(field: &Field, index: usize) -> Option<&'static str> {
    use crate::catalog::{PDF_MERGE_ID, ZIP_ID, file_collection_v1_fields};
    [ZIP_ID, PDF_MERGE_ID].into_iter().find(|id| {
        file_collection_v1_fields(id)
            .and_then(|fields| fields.get(index).copied())
            .is_some_and(|canonical| std::ptr::eq(field, canonical))
    })
}

fn csv_write_output_field(field: &Field) -> bool {
    crate::catalog::csv_write_v1_fields()
        .is_some_and(|[_, _, _, output]| std::ptr::eq(field, output))
}

fn excel_create_file_output_field(field: &Field) -> bool {
    crate::catalog::excel_create_file_v1_fields()
        .is_some_and(|[_, _, _, _, output]| std::ptr::eq(field, output))
}

fn file_transfer_field(field: &Field, index: usize) -> bool {
    [FILE_COPY_ID, FILE_MOVE_ID].into_iter().any(|id| {
        file_transfer_authoring_fields(id, 1)
            .and_then(|fields| fields.get(index).copied())
            .is_some_and(|canonical| std::ptr::eq(canonical, field))
    })
}

fn pdf_extract_output_field(field: &Field) -> bool {
    pdf_insert_field_action(field, 4) == Some(crate::catalog::PDF_EXTRACT_ID)
}

fn rename_output_field(field: &Field) -> bool {
    crate::catalog::rename_v2_fields().is_some_and(|[_, _, _, output]| std::ptr::eq(field, output))
}

const FILE_COLLECTION_DESTINATION_REQUIRED: Msg = Msg::Source(
    "Use a destination not listed among the source paths, at most 1,024 bytes.",
    "Dùng đường dẫn đích không nằm trong danh sách nguồn, tối đa 1.024 byte.",
);

const PDF_SPLIT_PATHS_REQUIRED: Msg = Msg::Source(
    "Use a nonblank source FilePath and a destination FolderPath, each at most 1,024 bytes.",
    "Nhập đường dẫn tệp nguồn và đường dẫn thư mục đích không để trống, tối đa 1.024 byte mỗi đường dẫn.",
);

const PDF_DISTINCT_PATHS_REQUIRED: Msg = Msg::Source(
    "Use two different nonblank path strings of at most 1,024 bytes each.",
    "Nhập hai đường dẫn khác nhau, không để trống và tối đa 1.024 byte mỗi đường dẫn.",
);

const CHOOSE_FILE_COLLISION: Msg =
    Msg::Source("Choose Fail on conflict", "Chọn Báo lỗi khi trùng tên");

fn requires_reference(field: &Field) -> bool {
    matches!(
        (&field.role, field.key, &field.ty),
        (FieldRole::Input, "table", FieldType::DataTable)
            | (FieldRole::Input, "key", FieldType::Record)
    )
}

pub(super) fn required(field: TextField, locale: Locale) -> &'static str {
    locale.label(match field {
        TextField::Source => Msg::SourceRequired,
        TextField::Find => Msg::FindRequired,
    })
}

fn label(field: &Field, locale: Locale) -> &'static str {
    // Log has a dedicated Properties editor. Only its source picker uses this form.
    if field.key == "message"
        && log_message_field(&crate::catalog::LOG).is_some_and(|log| std::ptr::eq(log, field))
    {
        return locale.label(Msg::Source("Message", "Thông báo"));
    }
    locale.label(binding_label(field).expect("supported binding"))
}

fn ea01_properties(entry: &Entry) -> bool {
    matches!(
        (entry.id, entry.version),
        ("text.trim" | "text.replace" | "date.boundary", 1)
    )
}

// This edit-mode policy doesn't extend the EA01 disclosure or expose new
// bindings in Insert, Edit All, or destination pickers.
fn uses_text_mode_drafts(entry: &Entry, mode: FormMode, field: &Field) -> bool {
    field.ty == FieldType::Text
        && (ea01_properties(entry)
            || (matches!(mode, FormMode::Insert)
                && entry.clipboard_write_insert()
                && crate::catalog::clipboard_write_v1_field()
                    .is_some_and(|canonical| std::ptr::eq(canonical, field)))
            || (matches!(mode, FormMode::Insert)
                && entry.confirm_insert()
                && crate::catalog::confirm_v2_fields()
                    .is_some_and(|[message, _, _]| std::ptr::eq(message, field)))
            || (matches!(mode, FormMode::Insert)
                && (entry.id, entry.version) == (ENVIRONMENT_ID, 1)
                && entry.factory_insert_only()
                && field.role == FieldRole::Input
                && field.key == "name"
                && entry
                    .fields()
                    .any(|canonical| std::ptr::eq(field, canonical)))
            || (matches!(mode, FormMode::Insert)
                && (entry.id, entry.version) == (FORMAT_ID, 1)
                && entry.factory_insert_only()
                && crate::catalog::format_v1_fields()
                    .is_some_and(|[template, _, _]| std::ptr::eq(template, field)))
            || (matches!(mode, FormMode::Insert)
                && (entry.id, entry.version) == (REGEX_ID, 1)
                && entry.factory_insert_only()
                && crate::catalog::regex_v1_fields().is_some_and(|[source, pattern, _]| {
                    std::ptr::eq(source, field) || std::ptr::eq(pattern, field)
                }))
            || (matches!(mode, FormMode::Insert)
                && (entry.id, entry.version) == (NOTIFY_ID, 1)
                && entry.factory_insert_only()
                && crate::catalog::notify_v1_fields().is_some_and(|fields| {
                    fields
                        .into_iter()
                        .any(|canonical| std::ptr::eq(canonical, field))
                }))
            || (matches!(mode, FormMode::All)
                && saved_file_write_text_path::text_field_for_entry(entry)
                    .is_some_and(|canonical| std::ptr::eq(canonical, field)))
            || (matches!(mode, FormMode::Single(requested) if std::ptr::eq(field, requested))
                && (crate::saved_date_parse::saved_date_parse_input_field(entry)
                    .is_some_and(|(_, canonical)| std::ptr::eq(canonical, field))
                    || saved_format_template::field_for_entry(entry)
                        .is_some_and(|canonical| std::ptr::eq(canonical, field))
                    || saved_regex_input::field_for_entry(entry)
                        .is_some_and(|canonical| std::ptr::eq(canonical, field))
                    || read_text_saved_encoding_field(entry, field)
                    || saved_file_write_text_path::text_field_for_entry(entry)
                        .is_some_and(|canonical| std::ptr::eq(canonical, field))))
            || (matches!(
                (entry.id, entry.version),
                ("text.sanitize_filename" | "text.split", 1)
            ) && matches!(mode, FormMode::Single(requested) if std::ptr::eq(field, requested))
                && field.role == FieldRole::Input
                && (field.key == "text" || (entry.id == "text.split" && field.key == "delimiter"))
                && field.required
                && field.choices == lensweft_catalog::Choices::Unspecified
                && entry
                    .fields()
                    .any(|canonical| std::ptr::eq(field, canonical))))
}

/// The exact facts behind the plain words above: identity, place and effect.
fn support_details(draft: &Draft, locale: Locale) -> Option<[(&'static str, String); 4]> {
    use lensweft_catalog::{Effect, Kind};
    let node = draft.selected_node()?;
    let Node::Action { id, action } = node else {
        return None;
    };
    let descriptor = lensweft_catalog::resolve(action.id(), Some(action.version())).ok()?;
    let Kind::Action(kind) = &descriptor.kind else {
        return None;
    };
    let effect = locale.label(match kind.effect {
        Effect::Pure => Msg::Source(
            "Works out a value. Changes nothing outside the workflow.",
            "Tính ra giá trị. Không thay đổi gì ngoài quy trình.",
        ),
        Effect::Read => Msg::Source(
            "Reads data from outside the workflow.",
            "Đọc dữ liệu từ bên ngoài quy trình.",
        ),
        Effect::Conditional => Msg::Source(
            "May change something outside the workflow, depending on its fields.",
            "Có thể thay đổi bên ngoài quy trình, tùy theo các trường.",
        ),
        Effect::Mutation => Msg::Source(
            "Changes something outside the workflow.",
            "Thay đổi bên ngoài quy trình.",
        ),
        Effect::Destructive => Msg::Source(
            "Can delete or overwrite something outside the workflow.",
            "Có thể xóa hoặc ghi đè bên ngoài quy trình.",
        ),
        Effect::Arbitrary => Msg::Source(
            "Can do anything its fields tell it to.",
            "Có thể làm bất cứ việc gì các trường yêu cầu.",
        ),
    });
    let support = library::RunSupport::of_node(draft.document(), node);
    let run = locale.label(if support.runs() {
        Msg::Source(
            "Runs in this version. Each run first checks the whole workflow.",
            "Chạy được ở phiên bản này. Mỗi lần chạy đều kiểm tra toàn bộ quy trình trước.",
        )
    } else {
        support.sentence()
    });
    let (action_label, version, step, revision) = match locale {
        Locale::En => ("Action", "version", "Step", "Workflow revision"),
        Locale::Vi => ("Hành động", "phiên bản", "Bước", "Bản sửa quy trình"),
    };
    Some([
        (
            "action",
            format!(
                "{action_label}: {}, {version} {}",
                action.id(),
                action.version()
            ),
        ),
        (
            "step",
            format!(
                "{step}: {} · {revision}: {}",
                id.as_str(),
                draft.document().revision()
            ),
        ),
        ("effect", effect.to_owned()),
        ("run", run.to_owned()),
    ])
}

pub(super) const ABOUT_ACTION: Msg = Msg::Source("About this action", "Về hành động này");

/// There is something to say about the action of the selected step.
pub(super) fn describes_action(draft: &Draft) -> bool {
    support_details(draft, Locale::En).is_some()
}

/// Which step shows what its action does. Never grants any execution or authoring.
pub(super) type StepDetails = Option<(Rc<DraftPin>, Id)>;

impl Studio {
    fn step_details_available(&self, window: &Window, cx: &App) -> bool {
        !self.blocked(cx)
            && self.show_panel(Panel::Properties, window)
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
    }

    pub(super) fn step_details_open(&self) -> bool {
        self.step_details.as_ref().is_some_and(|(pin, node)| {
            pin.matches(self)
                && self.document.editable().is_some_and(|draft| {
                    draft.selected.as_ref() == Some(node)
                        && matches!(draft.selected_node(), Some(Node::Action { .. }))
                })
        })
    }

    pub(super) fn reconcile_step_details(&mut self, window: &Window, cx: &App) {
        // Its own menu lies over it for a moment.
        let menu = self.menu == Some(Menu::Step);
        if self.step_details.is_some()
            && !(self.step_details_open() && (menu || self.step_details_available(window, cx)))
        {
            self.step_details = None;
        }
    }

    pub(super) fn close_step_details(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self.step_details.take().is_some();
        if closed {
            cx.notify();
        }
        closed
    }

    pub(super) fn toggle_step_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.step_details_available(window, cx) || self.close_step_details(cx) {
            return;
        }
        if let Some(draft) = self.document.editable()
            && let Some(node) = draft.selected.clone()
            && describes_action(draft)
        {
            let pin = Rc::new(DraftPin::for_draft(&self.document_session, draft));
            self.step_details = Some((pin, node));
            cx.notify();
        }
    }

    /// Under the name of the step, while asked for.
    fn step_details(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> Option<Div> {
        if !self.step_details_open() {
            return None;
        }
        let close = self.locale.label(Msg::Source("Close", "Đóng"));
        let mut details = div()
            .debug_selector(|| "step-details".into())
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .pb_2()
            .border_b_1()
            .border_color(rgb(theme.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.locale.label(ABOUT_ACTION)),
                    )
                    .child(
                        // Escape on the button of the menu does the same.
                        button(theme, "step-details-close")
                            .debug_selector(|| "step-details-close".into())
                            .size(px(28.))
                            .p_0()
                            .justify_center()
                            .aria_label(close)
                            .child(Icon::Close.glyph(theme.muted).size(px(14.)))
                            .on_click(cx.listener(|this, _, w, c| {
                                if this.close_step_details(c) {
                                    w.focus(&this.properties_menu, c);
                                }
                            })),
                    ),
            );
        for (axis, text) in support_details(draft, self.locale)? {
            details = details.child(
                div()
                    .id(axis)
                    .debug_selector(move || format!("ea-support-{axis}"))
                    .role(Role::Label)
                    .aria_label(text.clone())
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(text),
            );
        }
        Some(details)
    }
}

fn file_transfer_output_field(field: &Field) -> bool {
    file_transfer_field(field, 3)
}

const NO_TRANSFER_DESTINATION: Msg = Msg::Source(
    "No writable FilePath destination",
    "Không có mục dữ liệu FilePath đích có thể ghi",
);
const TRANSFER_DISTINCT_PATHS_REQUIRED: Msg = Msg::Source(
    "Choose different FilePath bindings for the source and destination.",
    "Chọn liên kết FilePath khác nhau cho nguồn và đích.",
);

const NO_WRITABLE_FOLDERPATH_DESTINATION: Msg = Msg::Source(
    "No writable FolderPath destination",
    "Không có mục dữ liệu FolderPath đích có thể ghi",
);

fn mkdir_output_field(field: &Field) -> bool {
    file_mkdir_authoring_fields().is_some_and(|[_, output]| std::ptr::eq(output, field))
}

fn unzip_output_field(field: &Field) -> bool {
    file_unzip_authoring_fields().is_some_and(|[_, _, _, output]| std::ptr::eq(output, field))
}

fn file_list_output_field(field: &Field) -> bool {
    file_list_authoring_fields().is_some_and(|[_, _, output]| std::ptr::eq(output, field))
}

fn choose_folder_output_field(field: &Field) -> bool {
    crate::catalog::system_choose_folder_authoring_field()
        .is_some_and(|output| std::ptr::eq(output, field))
}

fn choose_file_output_field(field: &Field) -> bool {
    crate::catalog::system_choose_file_authoring_fields()
        .is_some_and(|[_, output]| std::ptr::eq(output, field))
}

fn choose_file_destination(entry: &Entry, field: &Field) -> bool {
    entry.choose_file_insert() && choose_file_output_field(field)
}

fn notice(entry: &Entry, locale: Locale) -> &'static str {
    if entry.http_get() {
        return locale.label(if cfg!(windows) {
            Msg::Source(
                "GET over HTTPS · You review the requests before each run.",
                "GET qua HTTPS · Bạn xem các yêu cầu trước mỗi lượt chạy.",
            )
        } else {
            super::web_run::WINDOWS_ONLY
        });
    }
    if entry.browser_insert() {
        return locale.label(Msg::Source(
            "Offline editing · Browser actions cannot run in this version.",
            "Chỉnh sửa ngoại tuyến · Phiên bản này chưa chạy được hành động Browser.",
        ));
    }
    // A run reads files only after its own confirmation, never while editing.
    if library::RunSupport::of(entry).runs() {
        return locale.label(Msg::Source(
            "Nothing runs while you edit.",
            "Không có gì chạy khi bạn chỉnh sửa.",
        ));
    }
    if entry.excel_session_insert() {
        return locale.label(excel_session_insert::NOTICE);
    }
    if entry.file_mkdir_insert() {
        return locale.label(Msg::Source(
            "Editing only · No folder will be created",
            "Chỉ chỉnh sửa · Không tạo thư mục",
        ));
    }
    if entry.file_unzip_insert() {
        return locale.label(Msg::Source(
            "Editing only · Archives cannot be opened or extracted",
            "Chỉ chỉnh sửa · Không mở hoặc giải nén tệp",
        ));
    }
    if entry.file_transfer_insert() {
        return locale.label(if entry.id == crate::catalog::FILE_MOVE_ID {
            Msg::Source(
                "Editing only · No file is moved",
                "Chỉ chỉnh sửa · Không di chuyển tệp",
            )
        } else {
            Msg::Source(
                "Editing only · No file is copied",
                "Chỉ chỉnh sửa · Không sao chép tệp",
            )
        });
    }
    if entry.request_input_insert() {
        return locale.label(REQUEST_INPUT_NO_EXECUTION);
    }
    if entry.clipboard_read_insert() {
        return locale.label(Msg::Source(
            "Editing only · Clipboard access is unavailable",
            "Chỉ chỉnh sửa · Không thể truy cập clipboard",
        ));
    }
    if entry.file_list_insert() {
        return locale.label(Msg::Source(
            "Editing only · No folder is listed",
            "Chỉ chỉnh sửa · Không liệt kê thư mục",
        ));
    }
    if entry.clipboard_write_insert() {
        return locale.label(Msg::Source(
            "Editing only · Clipboard writing is unavailable",
            "Chỉ chỉnh sửa · Không thể ghi clipboard",
        ));
    }
    if entry.file_write_text_insert() {
        return locale.label(Msg::Source(
            "Editing only · Writing files is unavailable",
            "Chỉ chỉnh sửa · Không thể ghi tệp",
        ));
    }
    if entry.system_session_insert() {
        return locale.label(Msg::Source(
            "Editing only · OS session state is not read",
            "Chỉ chỉnh sửa · Không đọc trạng thái phiên hệ điều hành",
        ));
    }
    if entry.id == crate::catalog::ZIP_ID && entry.file_collection_insert() {
        return locale.label(Msg::Source(
            "Editing only · No files or archives are accessed.",
            "Chỉ chỉnh sửa · Không truy cập tệp hoặc tệp nén.",
        ));
    }
    if entry.pdf_pages_insert() || entry.file_collection_insert() {
        return locale.label(Msg::Source(
            "Editing only · No PDF is opened or created.",
            "Chỉ chỉnh sửa · Không mở hoặc tạo tệp PDF.",
        ));
    }
    if entry.excel_read_file_insert() {
        return locale.label(Msg::Source(
            "Editing only · No workbook is opened or accessed.",
            "Chỉ chỉnh sửa · Không mở hoặc truy cập sổ làm việc.",
        ));
    }
    if entry.rename_insert() {
        return locale.label(Msg::Source(
            "Editing only · Use existing FilePath data items. No files are accessed.",
            "Chỉ chỉnh sửa · Dùng các mục dữ liệu FilePath hiện có. Không truy cập tệp.",
        ));
    }
    if entry.choose_file_insert() || entry.choose_folder_insert() {
        return locale.label(Msg::Source(
            "Editing only · Does not open a chooser or access paths",
            "Chỉ chỉnh sửa · Không mở hộp thoại chọn hay truy cập đường dẫn",
        ));
    }
    if entry.file_info_insert() {
        return locale.label(Msg::Source(
            "Editing only · No file is inspected",
            "Chỉ chỉnh sửa · Không kiểm tra tệp",
        ));
    }
    if entry.confirm_insert() {
        return locale.label(Msg::Source(
            "Editing only · Confirmation prompts are unavailable",
            "Chỉ chỉnh sửa · Không hiển thị hộp thoại xác nhận",
        ));
    }
    if (entry.id, entry.version) == (NOTIFY_ID, 1) && entry.factory_insert_only() {
        return locale.label(Msg::Source(
            "Editing only · Notifications cannot run",
            "Chỉ chỉnh sửa · Không thể gửi thông báo",
        ));
    }
    if (entry.id, entry.version) == (ENVIRONMENT_ID, 1) && entry.factory_insert_only() {
        return locale.label(Msg::Source(
            "Editing only · Environment access is unavailable",
            "Chỉ chỉnh sửa · Không truy cập biến môi trường",
        ));
    }
    if entry.excel_create_file_insert() {
        return locale.label(Msg::Source(
            "Editing only · No workbook is created or accessed",
            "Chỉ chỉnh sửa · Không tạo hoặc truy cập sổ làm việc",
        ));
    }
    if matches!(entry.group, Group::Text | Group::Data)
        || ((entry.id, entry.version) == (BUSINESS_ID, 1) && entry.factory_insert_only())
    {
        return locale.label(Msg::Source(
            "Nothing runs while you edit.",
            "Không có gì chạy khi bạn chỉnh sửa.",
        ));
    }
    locale.label(Msg::FormNoFile)
}

// Display a stable disambiguator only when the name alone cannot identify a variable.
pub(super) fn variable_label(variable: &Variable, names: &HashMap<&str, usize>) -> String {
    let duplicate = names
        .get(variable.name.as_str())
        .is_some_and(|&count| count > 1);
    variable_label_with_duplicate(variable, duplicate)
}

pub(super) fn variable_label_with_duplicate(variable: &Variable, duplicate: bool) -> String {
    if variable.name.trim().is_empty() {
        variable.id.as_str().to_owned()
    } else if duplicate {
        format!("{} · {}", variable.name, variable.id.as_str())
    } else {
        variable.name.clone()
    }
}

pub(super) fn name_counts(vars: &[Variable]) -> HashMap<&str, usize> {
    let mut names = HashMap::new();
    for var in vars {
        *names.entry(var.name.as_str()).or_default() += 1;
    }
    names
}

// Describe only a declaration's scope. No value, producer, execution state
// or grant is added to an existing or staged binding label.
fn binding_relationship(
    variable: &Variable,
    field: &Field,
    locale: Locale,
) -> Option<&'static str> {
    variable.validate_reference(field).ok()?;
    match (&field.role, variable.scope) {
        (FieldRole::Input, Scope::Input) => Some(locale.label(Msg::BindingFromInput)),
        (FieldRole::VariableInput, Scope::Local) if field.ty == FieldType::BrowserSession => {
            Some(locale.label(Msg::BindingLocal))
        }
        (FieldRole::Output, Scope::Local) => Some(locale.label(Msg::BindingLocal)),
        (FieldRole::Output, Scope::Output) => Some(locale.label(Msg::BindingOutput)),
        _ => None,
    }
}

fn date_boundary_destination_field(field: &Field) -> bool {
    use lensweft_catalog::{Choices, Kind, resolve};
    if !matches!(
        (
            &field.role,
            field.key,
            &field.ty,
            field.required,
            &field.choices
        ),
        (
            FieldRole::Output,
            "date",
            FieldType::Date,
            true,
            Choices::Unspecified
        )
    ) {
        return false;
    }
    let Ok(entry) = resolve("date.boundary", Some(1)) else {
        return false;
    };
    let Kind::Action(action) = &entry.kind else {
        return false;
    };
    action
        .fields
        .iter()
        .any(|candidate| std::ptr::eq(candidate, field))
}

fn lookup_record_destination_field(entry: &Entry, mode: FormMode, field: &Field) -> bool {
    (entry.id, entry.version) == ("data.lookup", 1)
        && matches!(mode, FormMode::Single(requested) if std::ptr::eq(field, requested))
        && field.role == FieldRole::Output
        && field.key == "record"
        && field.ty == FieldType::Record
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(field, canonical))
}

// Text value/reference staging is only for the already-admitted Encoding Single.
fn read_text_saved_encoding_field(entry: &Entry, field: &Field) -> bool {
    (entry.id, entry.version) == ("file.read_text", 1)
        && field.role == FieldRole::Input
        && field.key == "encoding"
        && field.ty == FieldType::Text
        && !field.required
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}

fn read_text_destination_field(entry: &Entry, field: &Field) -> bool {
    (entry.id, entry.version) == ("file.read_text", 1)
        && field.role == FieldRole::Output
        && field.key == "text"
        && field.ty == FieldType::Text
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}

// The already-admitted saved Path Single for only Exists and Checksum.
fn saved_legacy_file_path_field(entry: &Entry, field: &Field) -> bool {
    matches!(
        (entry.id, entry.version),
        ("file.exists" | "file.checksum", 1)
    ) && (field.role == FieldRole::Input && field.key == "path" && field.ty == FieldType::FilePath)
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}

// Saved CSV Read uses an opaque authored path; this does not open the input.
fn saved_csv_read_path_field(entry: &Entry, field: &Field) -> bool {
    (entry.id, entry.version) == ("csv.read", 1)
        && (field.role == FieldRole::Input
            && field.key == "path"
            && field.ty == FieldType::FilePath)
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}

// Exact existing file results; these forms never open the input path.
fn saved_file_result_field(entry: &Entry, field: &Field) -> bool {
    matches!(
        (entry.id, entry.version, &field.role, field.key, &field.ty),
        (
            "file.checksum",
            1,
            FieldRole::Output,
            "sha256",
            FieldType::Text
        ) | (
            "file.exists",
            1,
            FieldRole::Output,
            "exists",
            FieldType::Boolean
        )
    ) && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}

fn saved_split_parts_capacity_field(entry: &Entry, field: &Field) -> bool {
    (entry.id, entry.version) == ("text.split", 1)
        && field.role == FieldRole::Output
        && field.key == "parts"
        && field.ty == FieldType::List
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}

// Keep typed size errors on existing CSV Read v1 Single fields only.
fn csv_read_saved_capacity_field(entry: &Entry, field: &Field) -> bool {
    (entry.id, entry.version) == ("csv.read", 1)
        && matches!(
            (&field.role, field.key, &field.ty, field.required),
            (FieldRole::Input, "path", FieldType::FilePath, true)
                | (
                    FieldRole::Input,
                    "delimiter" | "encoding",
                    FieldType::Text,
                    false
                )
                | (FieldRole::Output, "table", FieldType::DataTable, true)
        )
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}

const CSV_READ_TABLE_FIELD: crate::catalog::action_factory::FieldIdentity<'static> =
    crate::catalog::action_factory::FieldIdentity {
        action: ActionIdentity {
            id: "csv.read",
            version: 1,
        },
        role: &FieldRole::Output,
        key: "table",
    };

fn csv_read_table_presentation(
    field: &Field,
) -> Option<crate::catalog::action_factory::ActionPresentation> {
    let factory = present(CSV_READ_TABLE_FIELD.action).ok()?;
    (std::ptr::eq(factory.field(CSV_READ_TABLE_FIELD)?.descriptor, field)
        && field.ty == FieldType::DataTable
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified)
        .then_some(factory)
}

fn saved_csv_read_table_filter_current(entry: &Entry, draft: &Draft, field: &Field) -> bool {
    let Some(Node::Action {
        action: action @ Action::Catalog(node),
        ..
    }) = draft.selected_node()
    else {
        return false;
    };
    (entry.id, entry.version) == ("csv.read", 1)
        && crate::catalog::binding_entry(action).is_some_and(|live| std::ptr::eq(live, entry))
        && csv_read_table_presentation(field).is_some_and(|factory| {
            let variables = draft.document().variables();
            let Some(incumbent) = node.bindings().outputs.get(field.key) else {
                return false;
            };
            if factory
                .selected_writable_destination(field, variables, incumbent)
                .is_none()
            {
                return false;
            }
            variables.iter().any(|variable| {
                &variable.id != incumbent
                    && factory
                        .selected_writable_destination(field, variables, &variable.id)
                        .is_some()
            })
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CsvReadOption {
    Encoding,
    Delimiter,
}

impl CsvReadOption {
    fn exact(field: &Field) -> Option<Self> {
        let option = Self::for_field(field)?;
        option.presentation(field)?;
        Some(option)
    }

    pub(super) const fn ids(self) -> &'static [&'static str] {
        use lensweft_runtime::{csv::Delimiter, file_encoding::FileEncoding};
        const ENCODINGS: &[&str] = &[
            FileEncoding::Utf8.id(),
            FileEncoding::Utf16.id(),
            FileEncoding::Windows1252.id(),
            FileEncoding::Windows1258.id(),
        ];
        const DELIMITERS: &[&str] = &[
            Delimiter::Comma.id(),
            Delimiter::Semicolon.id(),
            Delimiter::Tab.id(),
            Delimiter::Pipe.id(),
        ];
        match self {
            Self::Encoding => ENCODINGS,
            Self::Delimiter => DELIMITERS,
        }
    }

    fn caption(self, value: Option<&Input>, locale: Locale) -> &'static str {
        match value {
            None => self.choice_label(0, locale),
            Some(Input::Text(id)) => self.ids().iter().position(|choice| choice == id).map_or(
                locale.label(Msg::Source(
                    "Unsupported setting",
                    "Tùy chọn không được hỗ trợ",
                )),
                |index| self.choice_label(index + 1, locale),
            ),
            _ => locale.label(Msg::Source(
                "Unsupported setting",
                "Tùy chọn không được hỗ trợ",
            )),
        }
    }

    /// The name of the input that holds it.
    pub(super) fn key(self) -> &'static str {
        self.field_identity().key
    }

    pub(super) fn choice_label(self, index: usize, locale: Locale) -> &'static str {
        locale.label(match (self, index) {
            (Self::Delimiter, 0) => Msg::Source("Default (comma)", "Mặc định (dấu phẩy)"),
            (Self::Delimiter, 1) => Msg::Source("Comma ,", "Dấu phẩy ,"),
            (Self::Delimiter, 2) => Msg::Source("Semicolon ;", "Dấu chấm phẩy ;"),
            (Self::Delimiter, 3) => Msg::Source("Tab", "Tab"),
            (Self::Delimiter, 4) => Msg::Source("Pipe |", "Dấu gạch đứng |"),
            (Self::Encoding, 0) => Msg::Source("Default (UTF-8)", "Mặc định (UTF-8)"),
            (Self::Encoding, 1) => Msg::Source("UTF-8", "UTF-8"),
            (Self::Encoding, 2) => Msg::Source(
                "UTF-16 (Unicode text from Excel)",
                "UTF-16 (văn bản Unicode từ Excel)",
            ),
            (Self::Encoding, 3) => {
                Msg::Source("Windows-1252 (Western European)", "Windows-1252 (Tây Âu)")
            }
            (Self::Encoding, 4) => {
                Msg::Source("Windows-1258 (Vietnamese)", "Windows-1258 (tiếng Việt)")
            }
            _ => Msg::Source("Unsupported setting", "Tùy chọn không được hỗ trợ"),
        })
    }

    fn stage(self, row: &mut Row, prior: Option<&Input>) {
        row.options = self.ids();
        row.choices.clear();
        row.input = None;
        row.index = match prior {
            None => 0,
            Some(Input::Text(value)) => self
                .ids()
                .iter()
                .position(|id| id == value)
                .map_or(row.options.len() + 1, |i| i + 1),
            Some(_) => row.options.len() + 1,
        };
        row.read_choice_original = prior.cloned();
    }

    fn for_field(field: &Field) -> Option<Self> {
        match field.key {
            "encoding" => Some(Self::Encoding),
            "delimiter" => Some(Self::Delimiter),
            _ => None,
        }
    }

    fn field_identity(self) -> crate::catalog::action_factory::FieldIdentity<'static> {
        crate::catalog::action_factory::FieldIdentity {
            action: CSV_READ_TABLE_FIELD.action,
            role: &FieldRole::Input,
            key: match self {
                Self::Encoding => "encoding",
                Self::Delimiter => "delimiter",
            },
        }
    }

    fn presentation(
        self,
        field: &Field,
    ) -> Option<crate::catalog::action_factory::ActionPresentation> {
        let identity = self.field_identity();
        let factory = present(identity.action).ok()?;
        (std::ptr::eq(factory.field(identity)?.descriptor, field)
            && field.ty == FieldType::Text
            && !field.required
            && field.choices == lensweft_catalog::Choices::Unspecified)
            .then_some(factory)
    }

    fn current(self, entry: &Entry, draft: &Draft, field: &Field) -> bool {
        let Some(Node::Action {
            action: action @ Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            return false;
        };
        if (action.id(), action.version()) != ("csv.read", 1)
            || crate::catalog::binding_entry(action).is_none_or(|live| !std::ptr::eq(live, entry))
        {
            return false;
        }
        let Some(factory) = self.presentation(field) else {
            return false;
        };
        let variables = draft.document().variables();
        let eligible = |id: &Id| {
            factory
                .selected_declared_reference(field, variables, id)
                .is_some()
        };
        // Keep the existing optional Value/empty/Variable semantics. Search is
        // rendered only when this Single has an active Variable choice.
        let current_valid = match node.bindings().inputs.get(field.key) {
            None | Some(Input::Text(_)) => true,
            Some(Input::Variable(id)) => eligible(id),
            _ => false,
        };
        current_valid
            && variables
                .iter()
                .filter(|variable| eligible(&variable.id))
                .take(2)
                .count()
                == 2
    }
}

pub(super) fn csv_delimiter_label(
    delimiter: lensweft_runtime::csv::Delimiter,
    locale: Locale,
) -> &'static str {
    let option = CsvReadOption::Delimiter;
    option.choice_label(
        option
            .ids()
            .iter()
            .position(|&id| id == delimiter.id())
            .map_or(0, |i| i + 1),
        locale,
    )
}

fn binding_choice_label(name: &str, choice: &str, scope: Option<&str>) -> String {
    match scope {
        Some(scope) => format!("{name} · {choice} · {scope}"),
        None => format!("{name} · {choice}"),
    }
}

/// What the variable in this field holds.
fn bound_type(
    bindings: &Bindings,
    field: &Field,
    variables: &[Variable],
) -> Option<lensweft_editor::Scalar> {
    let id = match field.role {
        FieldRole::Output => bindings.outputs.get(field.key)?,
        _ => match bindings.inputs.get(field.key)? {
            Input::Variable(id) => id,
            _ => return None,
        },
    };
    Some(variables.iter().find(|variable| variable.id == *id)?.ty)
}

fn binding_display(
    field: &Field,
    bindings: &Bindings,
    variables: &[Variable],
    names: &HashMap<&str, usize>,
    locale: Locale,
) -> (String, Option<String>) {
    let input = if matches!(field.role, FieldRole::Input | FieldRole::VariableInput) {
        bindings.inputs.get(field.key)
    } else {
        None
    };
    let reference = if field.role == FieldRole::Output {
        bindings.outputs.get(field.key)
    } else if let Some(Input::Variable(id)) = input {
        Some(id)
    } else {
        None
    };
    if let Some(id) = reference {
        // Set v2's two Any rows share a key. A produced input still needs
        // the earlier-step proof in saved_source, even when its type matches.
        if field.ty == FieldType::Any
            && let Some([input, output]) = lensweft_editor::set_variable_scalar_fields()
            && (std::ptr::eq(field, input) || std::ptr::eq(field, output))
            && let Ok(kind) = lensweft_editor::set_variable_scalar_type(bindings, variables)
            && let Some(variable) = variables.iter().find(|v| v.id == *id)
            && let Some(scope) = (match (&field.role, variable.scope) {
                (FieldRole::Input, Scope::Input) => Some(locale.label(Msg::BindingFromInput)),
                (FieldRole::Output, scope) => field_anatomy::scope_label(scope, locale),
                _ => None,
            })
        {
            return (
                format!("{{{}}}", variable_label(variable, names)),
                Some(format!("{kind:?} · {scope}")),
            );
        }
        if let Some(variable) = variables.iter().find(|v| v.id == *id)
            && let Some(scope) = binding_relationship(variable, field, locale)
        {
            let kind = field_anatomy::csv_type_label(field, locale).unwrap_or(match field.ty {
                FieldType::Text => "Text",
                FieldType::Boolean => "Boolean",
                FieldType::FilePath => "FilePath",
                FieldType::DataTable => "DataTable",
                FieldType::List => "List",
                FieldType::Record => "Record",
                FieldType::Date => "Date",
                FieldType::BrowserSession => "BrowserSession",
                _ => "",
            });
            let hint = if kind.is_empty() {
                scope.to_owned()
            } else {
                format!("{kind} · {scope}")
            };
            return (
                format!("{{{}}}", variable_label(variable, names)),
                Some(hint),
            );
        }
        return (locale.label(Msg::BindingUnavailable).to_owned(), None);
    }
    let value = match input {
        Some(Input::Text(value)) if browser_wait_condition(field) => {
            browser_condition_title(value, locale).to_owned()
        }
        Some(Input::Date(date)) => date.to_string(),
        Some(Input::Integer(value)) => value.to_string(),
        Some(Input::Duration(duration)) if field.ty == FieldType::Duration => {
            format!("{} ms", duration.as_wire())
        }
        Some(Input::TargetRef(target)) => match &target.locator {
            lensweft_editor::BrowserLocator::TestId(value)
            | lensweft_editor::BrowserLocator::Text(value) => value.clone(),
            lensweft_editor::BrowserLocator::RoleName { role, name } => format!("{role} · {name}"),
        },
        Some(Input::Boolean(value)) => locale
            .label(if *value { Msg::True } else { Msg::False })
            .into(),
        Some(Input::Json(value)) => value.as_value().to_string(),
        Some(Input::Text(wire)) if month_boundary_field(field) => MonthBoundary::from_wire(wire)
            .map(|value| locale.label(month_boundary_label(value)))
            .unwrap_or_else(|| locale.label(Msg::NotSet))
            .to_owned(),
        Some(Input::Text(s)) if s.is_empty() => locale.label(Msg::EmptyText).to_owned(),
        Some(Input::FilePath(s) | Input::Text(s)) => s.clone(),
        _ => locale.label(Msg::NotSet).to_owned(),
    };
    (value, None)
}

// A declaration stays in the form until the existing atomic insert succeeds.
struct NewLocal {
    declaration: Variable,
    name: Entity<TextInput>,
    direct_focus: Option<FocusHandle>,
    previous_existing: Option<Id>,
}

fn local_destination(entry: &Entry, field: &Field, vars: &[Variable]) -> Option<Scalar> {
    if entry.http_get() && field.role == FieldRole::Output {
        return Some(if field.ty == FieldType::DataTable {
            Scalar::DataTable
        } else {
            Scalar::Text
        });
    }
    if field.role == FieldRole::Output
        && let Some(recipe) = lensweft_editor::recipe::find(entry.id, entry.version)
    {
        return recipe.output().map(|(_, ty)| ty);
    }
    if entry.typed_pure_form()
        && field.role == FieldRole::Output
        // Other pure profiles require a predeclared destination in Editor.
        && lensweft_editor::scalar_ops::ScalarOperation::from_identity(entry.id, entry.version).is_some()
    {
        return match field.ty {
            FieldType::Integer => Some(Scalar::Integer),
            FieldType::Boolean => Some(Scalar::Boolean),
            _ => None,
        };
    }
    if entry.version != 1 || field.role != FieldRole::Output {
        return None;
    }
    match (entry.id, field.key, &field.ty) {
        (crate::catalog::BROWSER_LAUNCH_ID, "session", FieldType::BrowserSession) => {
            Some(Scalar::BrowserSession)
        }
        ("text.trim" | "text.replace", "text", FieldType::Text)
        | ("text.sanitize_filename", "name", FieldType::Text) => Some(Scalar::Text),
        ("text.split", "parts", FieldType::List) => Some(Scalar::List),
        ("data.parse_json", "value", FieldType::JSON)
            if entry.factory_insert_only()
                && portable_json_draft::offers_factory_local_output(field, vars) =>
        {
            Some(Scalar::Json)
        }
        ("date.boundary", "date", FieldType::Date) if field.required => Some(Scalar::Date),
        ("data.lookup", "record", FieldType::Record)
            if field.required
                && entry
                    .fields()
                    .filter(|input| requires_reference(input))
                    .all(|input| vars.iter().any(|v| v.validate_reference(input).is_ok())) =>
        {
            Some(Scalar::Record)
        }
        _ => None,
    }
}

// The literal stays in its existing TextInput entity. The variable draft is
// an ID, never a display name or an ordinal into the current choice list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TextMode {
    Unset,
    Value,
    Variable,
}

#[derive(Clone, Copy)]
enum BindingChoiceIntent {
    Cycle,
    TextMode(TextMode),
    LocalDestination(bool),
}

struct TextModeDraft {
    mode: TextMode,
    allow_unset: bool,
    variable_id: Option<Id>,
    variable_focus: FocusHandle,
    // Exact saved optional Range only. Other rows keep their established modes.
    clear_focus: Option<FocusHandle>,
}

impl TextModeDraft {
    fn cycle_mode(&mut self, has_variables: bool) {
        self.mode = match self.mode {
            TextMode::Unset => TextMode::Value,
            TextMode::Value if has_variables => TextMode::Variable,
            TextMode::Value | TextMode::Variable if self.allow_unset => TextMode::Unset,
            TextMode::Value | TextMode::Variable => TextMode::Value,
        };
    }

    /// Direct selection is the same staged mode, not a binding write. No
    /// variable mode is entered without an actual eligible candidate.
    fn choose_mode(&mut self, requested: TextMode, has_variables: bool) -> bool {
        if requested != TextMode::Value && !(requested == TextMode::Variable && has_variables) {
            return false;
        }
        self.mode = requested;
        true
    }

    fn choice<'a>(&self, choices: &'a [(Id, String)]) -> Option<&'a (Id, String)> {
        if self.mode != TextMode::Variable {
            return None;
        }
        let id = self.variable_id.as_ref()?;
        choices.iter().find(|(candidate, _)| candidate == id)
    }

    fn next_choice(&mut self, choices: &[(Id, String)]) {
        if self.mode != TextMode::Variable || choices.is_empty() {
            return;
        }
        let next = self
            .choice(choices)
            .and_then(|(id, _)| choices.iter().position(|(candidate, _)| candidate == id))
            .map_or(0, |index| (index + 1) % choices.len());
        self.variable_id = Some(choices[next].0.clone());
    }
}

fn text_literal_refusal(
    entry: &Entry,
    row: &Row,
    locale: Locale,
    cx: &App,
) -> Option<&'static str> {
    let input = row.literal()?;
    let blank = TextField::blank(
        entry.id,
        entry.version,
        row.field.key,
        input.read(cx).value(),
    )?;
    Some(required(blank, locale))
}

fn browser_wait_condition(field: &Field) -> bool {
    lensweft_editor::workflow::browser::fields(crate::catalog::BROWSER_WAIT_ID, 1)
        .and_then(|fields| fields.iter().find(|field| field.key == "condition"))
        .is_some_and(|condition| std::ptr::eq(condition, field))
}

fn browser_condition_title(value: &str, locale: Locale) -> &'static str {
    locale.label(match value {
        "exists" => Msg::Source("Exists", "Tồn tại"),
        "absent" => Msg::Source("Absent", "Không tồn tại"),
        "visible" => Msg::Source("Visible", "Hiển thị"),
        "hidden" => Msg::Source("Hidden", "Ẩn"),
        "enabled" => Msg::Source("Enabled", "Được bật"),
        "editable" => Msg::Source("Editable", "Chỉnh sửa được"),
        "stable" => Msg::Source("Stable", "Ổn định"),
        "receives_input" => Msg::Source("Receives input", "Nhận đầu vào"),
        "value_equals" => Msg::Source("Value equals", "Giá trị bằng"),
        "text_contains" => Msg::Source("Text contains", "Văn bản chứa"),
        _ => Msg::NotSet,
    })
}

struct Row {
    options: &'static [&'static str],
    read_choice_original: Option<Input>,
    text_modes: Option<TextModeDraft>,
    collision: Option<CollisionChoice>,
    field: &'static Field,
    date_destination_scopes: Option<HashMap<Id, &'static str>>,
    lookup_destination_scopes: Option<HashMap<Id, &'static str>>,
    input: Option<LiteralEditor>,
    browser_target: Option<BrowserTargetDraft>,
    choices: Vec<(Id, String)>,
    index: usize,
    focus: FocusHandle,
    new_local: Option<NewLocal>,
    web_connection: Option<web::ConnectionField>,
    projection: Option<web::ProjectionForm>,
}

impl Row {
    fn new(
        field: &'static Field,
        vars: &[Variable],
        names: &HashMap<&str, usize>,
        current: Option<&Bindings>,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut selected = None;
        let key = field.key;
        let boundary = month_boundary_field(field);
        let encoding = saved_file_write_text_path::is_encoding_field(field);
        let prior_boundary = if boundary {
            match current.and_then(|b| b.inputs.get(key)) {
                Some(Input::Text(wire)) => MonthBoundary::from_wire(wire),
                _ => None,
            }
        } else {
            None
        };
        let prior_input = current.and_then(|b| b.inputs.get(key));
        let browser_target = (field.ty == FieldType::TargetRef && field.role == FieldRole::Input)
            .then(|| BrowserTargetDraft::new(prior_input, theme, locale, cx));
        let input = if field.role == FieldRole::Input {
            let prior = prior_input;
            if let Some(Input::Variable(id)) = prior {
                selected = Some(id);
            }
            (!rename_source_field(field) && field.ty != FieldType::TargetRef)
                .then(|| LiteralEditor::new(field, prior, theme, locale, cx))
                .flatten()
        } else if field.role == FieldRole::VariableInput {
            if let Some(Input::Variable(id)) = current.and_then(|b| b.inputs.get(key)) {
                selected = Some(id);
            }
            None
        } else {
            selected = current.and_then(|b| b.outputs.get(key));
            None
        };
        let mut date_destination_scopes = date_boundary_destination_field(field).then(HashMap::new);
        let choices: Vec<_> = vars
            .iter()
            .filter(|v| {
                !boundary
                    && !encoding
                    && !(field.role == FieldRole::Input && field.ty == FieldType::Date)
                    && v.validate_reference(field).is_ok()
            })
            .map(|variable| {
                if let Some(scopes) = &mut date_destination_scopes
                    && let Some(scope) = binding_relationship(variable, field, locale)
                {
                    scopes.insert(variable.id.clone(), scope);
                }
                (variable.id.clone(), variable_label(variable, names))
            })
            .collect();
        let index = if boundary {
            MONTH_BOUNDARIES
                .iter()
                .position(|choice| Some(*choice) == prior_boundary)
                .map_or(0, |n| n + 1)
        } else if encoding {
            usize::from(matches!(
                current.and_then(|bindings| bindings.inputs.get(key)),
                Some(Input::Text(value)) if value == lensweft_catalog::FILE_WRITE_TEXT_UTF8
            ))
        } else {
            choices
                .iter()
                .position(|(id, _)| Some(id) == selected)
                .map_or(0, |n| n + 1)
        };
        Self {
            options: &[],
            read_choice_original: None,
            text_modes: None,
            collision: None,
            field,
            date_destination_scopes,
            lookup_destination_scopes: None,
            input,
            browser_target,
            choices,
            index,
            focus: cx.focus_handle().tab_stop(true),
            new_local: None,
            web_connection: None,
            projection: None,
        }
    }

    fn active_local(&self) -> Option<&NewLocal> {
        self.new_local
            .as_ref()
            .filter(|_| self.index > self.choices.len())
    }

    fn month_boundary(&self) -> Option<MonthBoundary> {
        self.index
            .checked_sub(1)
            .and_then(|i| MONTH_BOUNDARIES.get(i).copied())
    }

    fn has_choices(&self) -> bool {
        !self.options.is_empty()
            || month_boundary_field(self.field)
            || self.collision.is_some()
            || saved_file_write_text_path::is_encoding_field(self.field)
            || !self.choices.is_empty()
            || self.new_local.is_some()
            || self.text_modes.is_some()
    }

    fn literal(&self) -> Option<&Entity<TextInput>> {
        self.active_literal().map(LiteralEditor::entity)
    }

    fn active_literal(&self) -> Option<&LiteralEditor> {
        let literal = self
            .text_modes
            .as_ref()
            .map_or(self.index == 0, |mode| mode.mode == TextMode::Value);
        self.input.as_ref().filter(|_| literal)
    }
    fn selected(&self) -> Option<&(Id, String)> {
        if let Some(mode) = &self.text_modes {
            return mode.choice(&self.choices);
        }
        self.index
            .checked_sub(self.options.len() + 1)
            .and_then(|i| self.choices.get(i))
    }
    fn selected_date_scope(&self) -> Option<&'static str> {
        let (id, _) = self.selected()?;
        self.date_destination_scopes.as_ref()?.get(id).copied()
    }
    fn selected_lookup_scope(&self) -> Option<&'static str> {
        let (id, _) = self.selected()?;
        self.lookup_destination_scopes.as_ref()?.get(id).copied()
    }
    fn variable_focus(&self) -> Option<&FocusHandle> {
        self.text_modes
            .as_ref()
            .filter(|mode| mode.mode == TextMode::Variable)
            .map(|mode| &mode.variable_focus)
    }
    fn missing_destination(&self, locale: Locale) -> &'static str {
        locale.label(if rename_source_field(self.field) {
            Msg::Source(
                "No FilePath workflow input",
                "Không có đầu vào FilePath của quy trình",
            )
        } else if rename_output_field(self.field)
            || pdf_extract_output_field(self.field)
            || file_collection_field_action(self.field, 3).is_some()
            || csv_write_output_field(self.field)
            || file_transfer_output_field(self.field)
            || choose_file_output_field(self.field)
            || excel_create_file_output_field(self.field)
        {
            Msg::Source(
                "No writable FilePath data item",
                "Không có mục dữ liệu FilePath có thể ghi",
            )
        } else if mkdir_output_field(self.field) || choose_folder_output_field(self.field) {
            NO_WRITABLE_FOLDERPATH_DESTINATION
        } else if requires_reference(self.field) || self.field.ty == FieldType::Record {
            Msg::BindingUnavailable
        } else if self.field.ty == FieldType::Boolean {
            Msg::NoBoolean
        } else if self.field.ty == FieldType::Integer {
            Msg::Source(
                "No writable Integer data item",
                "Không có mục dữ liệu Integer có thể ghi",
            )
        } else if self.field.ty == FieldType::DataTable {
            Msg::NoTable
        } else if self.field.ty == FieldType::List {
            Msg::NoList
        } else if self.field.ty == FieldType::Date {
            Msg::Source(
                "No writable Date data item",
                "Không có mục dữ liệu Date có thể ghi",
            )
        } else if self.field.ty == FieldType::JSON {
            NO_JSON_DESTINATION
        } else {
            Msg::NoText
        })
    }
    fn change(&self, locale: Locale, cx: &App) -> Result<Change, &'static str> {
        let variable = self.selected().map(|(id, _)| id.clone());
        let key = self.field.key;
        if let Some(web) = &self.web_connection {
            return Ok(Change::Input {
                key: key.into(),
                value: web
                    .selected(self.index)
                    .map(|id| Input::Text(id.as_str().into())),
            });
        }
        if let Some(projection) = &self.projection {
            return Ok(Change::Input {
                key: key.into(),
                value: Some(projection.binding(locale, cx)?),
            });
        }
        if web::field(self.field, "timeout")
            && self
                .literal()
                .is_some_and(|input| input.read(cx).value().trim().is_empty())
        {
            return Ok(Change::Input {
                key: key.into(),
                value: None,
            });
        }
        if let Some(target) = &self.browser_target {
            return Ok(Change::Input {
                key: key.into(),
                value: Some(target.parse(cx).map_err(|msg| locale.label(msg))?),
            });
        }
        if let Some(local) = self.active_local() {
            return Ok(Change::Output {
                key: key.into(),
                value: Some(local.declaration.id.clone()),
            });
        }
        match self.field.role {
            FieldRole::Output
                if !self.has_choices()
                    || (self.choices.is_empty()
                        && self.field.ty == FieldType::JSON
                        && self.new_local.is_some()
                        && portable_json_draft::parse_json_fields()
                            .is_some_and(|(_, output)| std::ptr::eq(output, self.field))) =>
            {
                Err(self.missing_destination(locale))
            }
            FieldRole::Output => Ok(Change::Output {
                key: key.into(),
                value: Some(variable.ok_or_else(|| {
                    locale.label(
                        if rename_output_field(self.field)
                            || pdf_extract_output_field(self.field)
                            || file_collection_field_action(self.field, 3).is_some()
                            || csv_write_output_field(self.field)
                            || file_transfer_output_field(self.field)
                            || choose_file_output_field(self.field)
                            || excel_create_file_output_field(self.field)
                        {
                            Msg::Source(
                                "Choose a FilePath destination",
                                "Chọn mục dữ liệu FilePath đích",
                            )
                        } else if mkdir_output_field(self.field)
                            || choose_folder_output_field(self.field)
                        {
                            Msg::Source(
                                "Choose a FolderPath destination",
                                "Chọn mục dữ liệu FolderPath đích",
                            )
                        } else if self.field.ty == FieldType::Record {
                            Msg::FormVariable
                        } else if self.field.ty == FieldType::Boolean {
                            Msg::SelectBoolean
                        } else if self.field.ty == FieldType::Integer {
                            Msg::Source(
                                "Choose an Integer destination",
                                "Chọn mục dữ liệu Integer đích",
                            )
                        } else if self.field.ty == FieldType::DataTable {
                            Msg::SelectTable
                        } else if self.field.ty == FieldType::List {
                            Msg::SelectList
                        } else if self.field.ty == FieldType::Date {
                            Msg::Source("Choose a Date destination", "Chọn mục dữ liệu Date đích")
                        } else if self.field.ty == FieldType::JSON {
                            SELECT_JSON_DESTINATION
                        } else {
                            Msg::SelectText
                        },
                    )
                })?),
            }),
            FieldRole::Input | FieldRole::VariableInput => {
                let value = if let Some(option) = self.option() {
                    Some(if self.field.ty == FieldType::Boolean {
                        Input::Boolean(option == "true")
                    } else {
                        Input::Text(option.into())
                    })
                } else if !self.options.is_empty() && CsvReadOption::exact(self.field).is_some() {
                    (self.index != 0)
                        .then(|| self.read_choice_original.clone())
                        .flatten()
                } else if browser_wait_condition(self.field) {
                    None
                } else if saved_file_write_text_path::is_encoding_field(self.field) {
                    match self.index {
                        0 => None,
                        1 => Some(Input::Text(lensweft_catalog::FILE_WRITE_TEXT_UTF8.into())),
                        _ => return Err(locale.label(Msg::BindingUnavailable)),
                    }
                } else if let Some(collision) = self.collision {
                    Some(
                        collision
                            .binding(self.index)
                            .map_err(|msg| locale.label(msg))?,
                    )
                } else if rename_source_field(self.field) && self.input.is_none() {
                    Some(Input::Variable(variable.ok_or_else(|| {
                        if self.choices.is_empty() {
                            self.missing_destination(locale)
                        } else {
                            locale.label(Msg::FormVariable)
                        }
                    })?))
                } else if month_boundary_field(self.field) {
                    Some(
                        month_boundary_input(self.month_boundary())
                            .map_err(|msg| locale.label(msg))?,
                    )
                } else if let Some(id) = variable {
                    Some(Input::Variable(id))
                } else if self
                    .text_modes
                    .as_ref()
                    .is_some_and(|draft| draft.mode == TextMode::Unset)
                {
                    None
                } else {
                    let editor = self.active_literal().ok_or_else(|| {
                        locale.label(if self.has_choices() {
                            Msg::FormVariable
                        } else {
                            Msg::BindingUnavailable
                        })
                    })?;
                    if self
                        .text_modes
                        .as_ref()
                        .is_some_and(|draft| draft.allow_unset)
                        && editor.entity().read(cx).value().is_empty()
                    {
                        // On an opted-in optional Text row, explicit empty is not Unset.
                        Some(Input::Text(String::new()))
                    } else {
                        editor.parse(cx).map_err(|msg| locale.label(msg))?
                    }
                };
                if let Some([_, path, sheet, _, _]) = crate::catalog::excel_create_file_v1_fields()
                {
                    if std::ptr::eq(path, self.field)
                        && matches!(&value, Some(Input::FilePath(raw)) if !lensweft_editor::excel_create_file_path_valid(raw))
                    {
                        return Err(locale.label(Msg::Source(
                            "Enter a nonblank FilePath of at most 1024 UTF-8 bytes.",
                            "Nhập FilePath không để trống và dài tối đa 1024 byte UTF-8.",
                        )));
                    }
                    if std::ptr::eq(sheet, self.field)
                        && !matches!(&value, Some(Input::Text(name)) if lensweft_editor::excel_create_file_sheet_valid(name))
                    {
                        return Err(locale.label(Msg::Source(
                            "Enter a valid worksheet name of 1 to 31 Unicode characters.",
                            "Nhập tên trang tính hợp lệ dài từ 1 đến 31 ký tự Unicode.",
                        )));
                    }
                }
                Ok(Change::Input {
                    key: key.into(),
                    value,
                })
            }
            _ => unreachable!("unsupported binding role"),
        }
    }
}

// Only opted-in saved single opaque Text and Path fields use logical-line navigation.
// Exact proxy and canonical field identity keep Insert, Edit All and Timezone out.
fn saved_opaque_text_uses_logical_lines(entry: &Entry, field: &Field) -> bool {
    saved_format_template::field_for_entry(entry)
        .or_else(|| saved_file_write_text_path::field_for_entry(entry))
        .or_else(|| saved_date_parse::saved_date_parse_input_field(entry).map(|(_, field)| field))
        .or_else(
            || match saved_excel_read_destination::SavedInput::for_entry(entry) {
                Some(input @ saved_excel_read_destination::SavedInput::Range) => input.canonical(),
                _ => None,
            },
        )
        .is_some_and(|canonical| std::ptr::eq(canonical, field))
}

fn current_saved_date_parse_input(draft: &Draft, entry: &Entry) -> Option<&'static Field> {
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    crate::saved_date_parse::saved_date_parse_binding_for_entry(
        action,
        draft.document().variables(),
        entry,
    )
}

fn current_saved_date_parse_destination(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    saved_date_parse::saved_date_parse_destination(action, draft.document().variables())
}

const DESTINATION_FILTER_LABEL: Msg = Msg::Source("Filter destinations", "Lọc mục dữ liệu đích");
const DESTINATION_FILTER_VISIBLE: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SavedFilterTarget {
    Destination,
    ParseSource,
    CsvReadTable,
    CsvReadOption(CsvReadOption),
    ExcelReadTable,
    ExcelReadWorksheet,
    MapDestination,
    MapWorkflowInput,
    ReplaceReplacement,
    ReplaceFind,
    ReplaceSource,
    ReplaceDestination,
    TrimDestination,
    TrimSource,
    FormatTemplate,
    FormatValues,
    FormatDestination,
    RegexSource,
    RegexPattern,
    RegexDestination,
    SplitParts,
    LookupKey,
    LookupTable,
    LookupRecord,
}

const REPLACE_REPLACEMENT: ActionIdentity<'static> = ActionIdentity {
    id: "text.replace",
    version: 1,
};

const TRIM_SOURCE_FIELD: crate::catalog::action_factory::FieldIdentity<'static> =
    crate::catalog::action_factory::FieldIdentity {
        action: ActionIdentity {
            id: "text.trim",
            version: 1,
        },
        role: &FieldRole::Input,
        key: "text",
    };

fn trim_source_projection(
    field: &Field,
) -> Option<crate::catalog::action_factory::ActionPresentation> {
    let projection = present(TRIM_SOURCE_FIELD.action).ok()?;
    let canonical = projection.field(TRIM_SOURCE_FIELD)?.descriptor;
    (std::ptr::eq(field, canonical)
        && field.ty == FieldType::Text
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified)
        .then_some(projection)
}

fn trim_source_filter_current(entry: &Entry, draft: &Draft, field: &Field) -> bool {
    let identity = TRIM_SOURCE_FIELD.action;
    if (entry.id, entry.version) != (identity.id, identity.version)
        || !entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
    {
        return false;
    }
    let Some(Node::Action {
        action: action @ Action::Catalog(node),
        ..
    }) = draft.selected_node()
    else {
        return false;
    };
    (action.id(), action.version()) == (identity.id, identity.version)
        && crate::catalog::binding_entry(action).is_some_and(|current| std::ptr::eq(entry, current))
        && trim_source_projection(field).is_some_and(|projection| {
            projection
                .validate_opaque_text_input(field, node.bindings(), draft.document().variables())
                .is_some()
                || matches!(node.bindings().inputs.get(field.key), Some(Input::Variable(id))
                    if prior_text_picker::saved_outputs(draft, entry, field, false)
                        .is_ok_and(|outputs| outputs.contains(&id))
                        || prior_text_picker::saved_loop_items(draft, entry, field).any(|v| &v.id == id))
        })
}

fn replacement_field(entry: &Entry) -> Option<&'static Field> {
    if (entry.id, entry.version) != (REPLACE_REPLACEMENT.id, REPLACE_REPLACEMENT.version) {
        return None;
    }
    let projection = present(REPLACE_REPLACEMENT).ok()?;
    let field = projection
        .field(crate::catalog::action_factory::FieldIdentity {
            action: REPLACE_REPLACEMENT,
            role: &FieldRole::Input,
            key: "to",
        })?
        .descriptor;
    (field.ty == FieldType::Text
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field)))
    .then_some(field)
}

fn replacement_filter_current(entry: &Entry, draft: &Draft, field: &Field) -> bool {
    let Some(Node::Action {
        action: action @ Action::Catalog(node),
        ..
    }) = draft.selected_node()
    else {
        return false;
    };
    (action.id(), action.version()) == (REPLACE_REPLACEMENT.id, REPLACE_REPLACEMENT.version)
        && crate::catalog::binding_entry(action).is_some_and(|current| std::ptr::eq(entry, current))
        && replacement_field(entry).is_some_and(|canonical| std::ptr::eq(field, canonical))
        && present(REPLACE_REPLACEMENT).ok().is_some_and(|projection| {
            projection
                .validate_opaque_text_input(field, node.bindings(), draft.document().variables())
                .is_some()
        })
}

fn replacement_choice<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    if field.role != FieldRole::Input || field.key != "to" || field.ty != FieldType::Text {
        return None;
    }
    present(REPLACE_REPLACEMENT)
        .ok()?
        .selected_declared_reference(field, variables, id)
}

const SPLIT_PARTS_FIELD: crate::catalog::action_factory::FieldIdentity<'static> =
    crate::catalog::action_factory::FieldIdentity {
        action: ActionIdentity {
            id: "text.split",
            version: 1,
        },
        role: &FieldRole::Output,
        key: "parts",
    };

fn saved_split_parts(
    entry: &Entry,
) -> Option<(
    &'static Field,
    crate::catalog::action_factory::ActionPresentation,
)> {
    let identity = SPLIT_PARTS_FIELD.action;
    if (entry.id, entry.version) != (identity.id, identity.version) {
        return None;
    }
    let projection = present(identity).ok()?;
    let field = projection.field(SPLIT_PARTS_FIELD)?.descriptor;
    saved_split_parts_capacity_field(entry, field).then_some((field, projection))
}

fn saved_split_parts_current(entry: &Entry, draft: &Draft, field: &Field) -> bool {
    let Some((canonical, projection)) = saved_split_parts(entry) else {
        return false;
    };
    let Some(Node::Action {
        action: action @ Action::Catalog(step),
        ..
    }) = draft.selected_node()
    else {
        return false;
    };
    std::ptr::eq(field, canonical)
        && (action.id(), action.version())
            == (
                SPLIT_PARTS_FIELD.action.id,
                SPLIT_PARTS_FIELD.action.version,
            )
        && crate::catalog::binding_entry(action).is_some_and(|current| std::ptr::eq(entry, current))
        && step
            .bindings()
            .outputs
            .get(field.key)
            .and_then(|id| {
                projection.selected_writable_destination(field, draft.document().variables(), id)
            })
            .is_some()
}

impl SavedFilterTarget {
    fn field_for_entry(entry: &Entry) -> Option<(&'static Field, Self)> {
        if let Some(output) = saved_excel_read_destination::field_for_entry(entry) {
            return Some((output, Self::ExcelReadTable));
        }
        if let Some(input @ saved_excel_read_destination::SavedInput::Worksheet) =
            saved_excel_read_destination::SavedInput::for_entry(entry)
        {
            return Some((input.canonical()?, Self::ExcelReadWorksheet));
        }
        if let Some(input) = MapInputRow::for_entry(entry) {
            return Some((input.canonical_field()?, Self::MapWorkflowInput));
        }
        if let Some(output) = saved_map_destination::field_for_entry(entry) {
            return Some((output, Self::MapDestination));
        }
        if let Some(field) = saved_format_template::field_for_entry(entry) {
            return Some((field, Self::FormatTemplate));
        }
        if let Some(field) = saved_format_values::field_for_entry(entry) {
            return Some((field, Self::FormatValues));
        }
        if let Some(field) = saved_format_destination::field_for_entry(entry) {
            return Some((field, Self::FormatDestination));
        }
        if let Some(input) = saved_regex_input::InputRow::for_entry(entry) {
            let target = match input {
                saved_regex_input::InputRow::Source => Self::RegexSource,
                saved_regex_input::InputRow::Pattern => Self::RegexPattern,
            };
            return Some((input.canonical()?, target));
        }
        if let Some(output) = saved_regex_destination::field_for_entry(entry) {
            return Some((output, Self::RegexDestination));
        }
        if let Some((field, _)) = saved_split_parts(entry) {
            return Some((field, Self::SplitParts));
        }
        searchable_saved_destination_field(entry).map(|field| (field, Self::Destination))
    }

    fn is_map_input(self) -> bool {
        self == Self::MapWorkflowInput
    }

    fn regex_input(self) -> Option<saved_regex_input::InputRow> {
        match self {
            Self::RegexSource => Some(saved_regex_input::InputRow::Source),
            Self::RegexPattern => Some(saved_regex_input::InputRow::Pattern),
            _ => None,
        }
    }

    fn is_workflow_input(self) -> bool {
        matches!(
            self,
            Self::MapWorkflowInput
                | Self::CsvReadOption(_)
                | Self::ExcelReadWorksheet
                | Self::ParseSource
                | Self::ReplaceReplacement
                | Self::ReplaceFind
                | Self::ReplaceSource
                | Self::TrimSource
                | Self::FormatTemplate
                | Self::FormatValues
                | Self::RegexSource
                | Self::RegexPattern
                | Self::LookupKey
                | Self::LookupTable
        )
    }

    fn stages_text_reference(self) -> bool {
        matches!(
            self,
            Self::ExcelReadWorksheet
                | Self::ReplaceReplacement
                | Self::ReplaceFind
                | Self::ReplaceSource
                | Self::TrimSource
                | Self::FormatTemplate
                | Self::RegexSource
                | Self::RegexPattern
        )
    }

    fn directed_text_identity(
        self,
    ) -> Option<crate::catalog::action_factory::FieldIdentity<'static>> {
        let (action, role, key) = match self {
            Self::ReplaceSource => (REPLACE_REPLACEMENT, &FieldRole::Input, "text"),
            Self::ReplaceFind => (REPLACE_REPLACEMENT, &FieldRole::Input, "from"),
            Self::ReplaceDestination => (REPLACE_REPLACEMENT, &FieldRole::Output, "text"),
            Self::TrimDestination => (TRIM_SOURCE_FIELD.action, &FieldRole::Output, "text"),
            _ => return None,
        };
        Some(crate::catalog::action_factory::FieldIdentity { action, role, key })
    }

    fn directed_text_projection(
        self,
        field: &Field,
    ) -> Option<crate::catalog::action_factory::ActionPresentation> {
        let identity = self.directed_text_identity()?;
        let projection = present(identity.action).ok()?;
        let canonical = projection.field(identity)?.descriptor;
        (std::ptr::eq(field, canonical)
            && field.ty == FieldType::Text
            && field.required
            && field.choices == lensweft_catalog::Choices::Unspecified)
            .then_some(projection)
    }

    fn directed_text_current(self, entry: &Entry, draft: &Draft, field: &Field) -> bool {
        let Some(identity) = self.directed_text_identity() else {
            return false;
        };
        let Some(projection) = self.directed_text_projection(field) else {
            return false;
        };
        let Some(Node::Action {
            action: action @ Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            return false;
        };
        if (action.id(), action.version()) != (identity.action.id, identity.action.version)
            || !crate::catalog::binding_entry(action)
                .is_some_and(|current| std::ptr::eq(current, entry))
            || !entry
                .fields()
                .any(|canonical| std::ptr::eq(canonical, field))
        {
            return false;
        }
        let vars = draft.document().variables();
        match self {
            Self::ReplaceSource | Self::ReplaceFind => {
                projection
                    .validate_opaque_text_input(field, node.bindings(), vars)
                    .is_some()
                    || matches!(node.bindings().inputs.get(field.key), Some(Input::Variable(id))
                        if prior_text_picker::saved_outputs(draft, entry, field, false)
                            .is_ok_and(|outputs| outputs.contains(&id))
                            || prior_text_picker::saved_loop_items(draft, entry, field).any(|v| &v.id == id))
            }
            Self::ReplaceDestination | Self::TrimDestination => node
                .bindings()
                .outputs
                .get(field.key)
                .and_then(|id| projection.selected_writable_destination(field, vars, id))
                .is_some(),
            _ => false,
        }
    }

    fn directed_text_choice<'a>(
        self,
        field: &Field,
        variables: &'a [Variable],
        id: &Id,
    ) -> Option<&'a Variable> {
        let projection = self.directed_text_projection(field)?;
        match self {
            Self::ReplaceSource | Self::ReplaceFind => {
                projection.selected_declared_reference(field, variables, id)
            }
            Self::ReplaceDestination | Self::TrimDestination => {
                projection.selected_writable_destination(field, variables, id)
            }
            _ => None,
        }
    }

    fn lookup_for_field(field: &Field) -> Option<Self> {
        if !field.required || field.choices != lensweft_catalog::Choices::Unspecified {
            return None;
        }
        match (&field.role, field.key, &field.ty) {
            (FieldRole::Input, "key", FieldType::Record) => Some(Self::LookupKey),
            (FieldRole::Input, "table", FieldType::DataTable) => Some(Self::LookupTable),
            (FieldRole::Output, "record", FieldType::Record) => Some(Self::LookupRecord),
            _ => None,
        }
    }

    fn lookup_field(self) -> Option<crate::catalog::action_factory::FieldIdentity<'static>> {
        let (role, key) = match self {
            Self::LookupKey => (&FieldRole::Input, "key"),
            Self::LookupTable => (&FieldRole::Input, "table"),
            Self::LookupRecord => (&FieldRole::Output, "record"),
            _ => return None,
        };
        Some(crate::catalog::action_factory::FieldIdentity {
            action: ActionIdentity {
                id: "data.lookup",
                version: 1,
            },
            role,
            key,
        })
    }

    fn lookup_choice<'a>(
        self,
        field: &Field,
        variables: &'a [Variable],
        id: &Id,
    ) -> Option<&'a Variable> {
        let field_id = self.lookup_field()?;
        let projection = present(field_id.action).ok()?;
        if Self::lookup_for_field(field) != Some(self)
            || !std::ptr::eq(projection.field(field_id)?.descriptor, field)
        {
            return None;
        }
        if field_id.role == &FieldRole::Output {
            projection.selected_writable_destination(field, variables, id)
        } else {
            projection.selected_declared_reference(field, variables, id)
        }
    }

    fn lookup_bound<'a>(
        self,
        entry: &Entry,
        draft: &'a Draft,
        field: &Field,
    ) -> Option<&'a Variable> {
        let field_id = self.lookup_field()?;
        let Node::Action {
            action: action @ Action::Catalog(node),
            ..
        } = draft.selected_node()?
        else {
            return None;
        };
        if (action.id(), action.version()) != (field_id.action.id, field_id.action.version)
            || !std::ptr::eq(crate::catalog::binding_entry(action)?, entry)
        {
            return None;
        }
        let id = if field_id.role == &FieldRole::Output {
            let canonical = entry
                .fields()
                .find(|canonical| std::ptr::eq(*canonical, field))?;
            if !lookup_record_destination_field(entry, FormMode::Single(canonical), field) {
                return None;
            }
            node.bindings().outputs.get(field_id.key)?
        } else {
            let Input::Variable(id) = node.bindings().inputs.get(field_id.key)? else {
                return None;
            };
            id
        };
        self.lookup_choice(field, draft.document().variables(), id)
    }
}

struct FilterQueryPaint {
    edit: Rc<()>,
    // Element identity only; keyboard focus remains on the stable result handle.
    identity: FocusHandle,
}

#[derive(Clone, Copy, PartialEq)]
struct SearchLayout {
    viewport: gpui::Size<Pixels>,
    top: Pixels,
}

struct DestinationFilter {
    target: SavedFilterTarget,
    has_earlier_outputs: bool,
    lookup_incumbent: Option<Box<Id>>,
    parse_source_ids: Option<Box<(Id, Id)>>,
    input: Entity<TextInput>,
    result_focus: Vec<FocusHandle>,
    guarded_query_paint: Option<Box<FilterQueryPaint>>,
    map_output_aliases: HashMap<Id, String>,
    // Explicit R4 browse is a visit-local display mode, not a staged binding.
    browse_all: bool,
    page: usize,
    page_query: String,
    search_layout: Rc<Cell<Option<SearchLayout>>>,
    page_controls: [FocusHandle; 2],
    browse_focus: FocusHandle,
    scroll: ScrollHandle,
    _watch: gpui::Subscription,
}

impl DestinationFilter {
    fn new(
        target: SavedFilterTarget,
        lookup_incumbent: Option<Id>,
        guard_query_paint: bool,
        has_earlier_outputs: bool,
        (theme, locale): (Theme, Locale),
        choices: usize,
        cx: &mut Context<Studio>,
    ) -> Self {
        let title = locale.label(if has_earlier_outputs {
            Msg::Source("Filter Text sources", "Lọc nguồn Text")
        } else if target.is_workflow_input() {
            Msg::Source("Filter workflow inputs", "Lọc đầu vào quy trình")
        } else {
            DESTINATION_FILTER_LABEL
        });
        let input = cx.new(|cx| {
            let input = TextInput::single_line(theme, "", title, cx);
            if guard_query_paint {
                // Reuse the existing edit generation; no multiline caret UI.
                input.with_diagnostic_caret()
            } else {
                input
            }
        });
        let guarded_query_paint = input.read(cx).caret_epoch().map(|edit| {
            Box::new(FilterQueryPaint {
                edit,
                identity: cx.focus_handle(),
            })
        });
        let watch = cx.observe(&input, |this, observed, cx| {
            if let Some(Picker {
                phase: Phase::Bindings(form),
                ..
            }) = &mut this.picker
                && let Some(filter) = &mut form.destination_filter
                && filter.input == observed
            {
                if let Some(paint) = &mut filter.guarded_query_paint
                    && let Some(edit) = observed.read(cx).caret_epoch()
                    && !Rc::ptr_eq(&edit, &paint.edit)
                {
                    paint.edit = edit;
                    paint.identity = cx.focus_handle();
                }
                let query = observed.read(cx).value();
                if !query.trim().is_empty() {
                    filter.browse_all = false;
                }
                if query != filter.page_query {
                    filter.page_query = query.to_owned();
                    // A wheel scroll can put the whole search above the clip.
                    // Return to its measured content position before filtering
                    // changes the extent of the shared preview.
                    if let Some(layout) = filter.search_layout.get() {
                        let offset = form.scroll.offset();
                        let top = (px(4.) - layout.top).clamp(-form.scroll.max_offset().y, px(0.));
                        if offset.y < top {
                            form.scroll.set_offset(point(offset.x, top));
                        }
                    }
                    filter.reset_page(0, cx);
                }
                cx.notify();
            }
        });
        Self {
            target,
            has_earlier_outputs,
            lookup_incumbent: lookup_incumbent.map(Box::new),
            parse_source_ids: None,
            input,
            result_focus: (0..choices)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            guarded_query_paint,
            map_output_aliases: HashMap::new(),
            browse_all: false,
            page: 0,
            page_query: String::new(),
            search_layout: Rc::default(),
            page_controls: [cx.focus_handle(), cx.focus_handle()],
            browse_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }

    fn current_query_paint(&self, cx: &App) -> Option<&FocusHandle> {
        let paint = self.guarded_query_paint.as_ref()?;
        let edit = self.input.read(cx).caret_epoch()?;
        Rc::ptr_eq(&paint.edit, &edit).then_some(&paint.identity)
    }

    fn visible_for(&self, row: &Row) -> bool {
        if matches!(self.target, SavedFilterTarget::CsvReadOption(_)) {
            return row.selected().is_some();
        }
        !self.target.stages_text_reference()
            || row
                .text_modes
                .as_ref()
                .is_some_and(|mode| mode.mode == TextMode::Variable)
    }

    fn parse_source_current(&self, entry: &Entry, draft: &Draft, field: &Field) -> bool {
        self.target == SavedFilterTarget::ParseSource
            && self
                .parse_source_ids
                .as_deref()
                .is_some_and(|(original_input, original_output)| {
                    saved_parse_json_source::editable(draft).is_some_and(|(current, saved)| {
                        std::ptr::eq(current, entry)
                            && std::ptr::eq(saved.field, field)
                            && &saved.input.id == original_input
                            && &saved.output.id == original_output
                    })
                })
    }

    fn lookup_current(&self, entry: &Entry, draft: &Draft, field: &Field) -> bool {
        self.target
            .lookup_bound(entry, draft, field)
            .is_some_and(|bound| self.lookup_incumbent.as_deref() == Some(&bound.id))
    }

    fn indices(&self, row: &Row, cx: &App) -> Option<Vec<usize>> {
        destination_picker::matching_indices(self.input.read(cx).value(), &row.choices, Id::as_str)
    }

    fn supports_r4_browse(&self) -> bool {
        // Only saved Text source pickers with the explicit Browse affordance.
        matches!(
            self.target,
            SavedFilterTarget::TrimSource
                | SavedFilterTarget::ReplaceFind
                | SavedFilterTarget::ReplaceReplacement
        )
    }

    fn reset_page(&mut self, page: usize, cx: &mut Context<Studio>) {
        self.page = page;
        self.page_controls = [cx.focus_handle(), cx.focus_handle()];
        if let Some(paint) = &mut self.guarded_query_paint {
            paint.identity = cx.focus_handle();
        }
        self.scroll.set_offset(Default::default());
        self.scroll.scroll_to_item(0);
    }

    fn visible_indices(&self, row: &Row, cx: &App) -> Vec<usize> {
        if self.input.read(cx).value().trim().is_empty() && !self.browse_all {
            return Vec::new();
        }
        self.indices(row, cx)
            .unwrap_or_default()
            .into_iter()
            .skip(self.page * DESTINATION_FILTER_VISIBLE)
            .take(DESTINATION_FILTER_VISIBLE)
            .collect()
    }
}

fn searchable_saved_destination_field(entry: &Entry) -> Option<&'static Field> {
    saved_parse_json_destination::field_for_entry(entry)
        .or_else(|| saved_extract_json_destination::field_for_entry(entry))
        .or_else(|| saved_set_variable_destination::field_for_entry(entry))
}

pub(super) struct SinglePropertiesCaller {
    pin: DraftPin,
    target: BindingTarget,
}

impl SinglePropertiesCaller {
    pub(super) fn matches(&self, studio: &Studio) -> bool {
        self.pin.matches(studio)
            && studio
                .document
                .editable()
                .and_then(Draft::binding_target)
                .as_ref()
                == Some(&self.target)
    }
}

struct ControlRevealRequest {
    focus: FocusHandle,
    token: Rc<()>,
}

pub(super) struct BindingForm {
    batch: Option<Box<shared_field_edit::Batch>>,
    pub(super) entry: &'static Entry,
    edit: Option<BindingTarget>,
    saved_field_pin: Option<DraftPin>,
    pub(super) single_properties_caller: Option<Rc<SinglePropertiesCaller>>,
    inert_insert_pin: Option<Box<DraftPin>>,
    _parse_syntax_watch: Option<gpui::Subscription>,
    _browser_duration_watches: Vec<gpui::Subscription>,
    format_record_review: Option<FocusHandle>,
    wraps_required_output: bool,
    destination_filter: Option<Box<DestinationFilter>>,
    rows: Vec<Row>,
    path_browse: path_browse::PathBrowse,
    csv_check: Option<csv_check::Visit>,
    saved_values: Option<saved_values::SavedValues>,
    wait_display_units: Option<Box<wait_duration_units::Visit>>,
    inline_refusal: Option<Box<inline_configuration_refusal::InlineRefusal>>,
    pub(super) scroll: ScrollHandle,
    // A visit-local, exact focused child request. The enclosing row can be
    // taller than the sticky-footer aperture, so row scroll alone is insufficient.
    reveal_control: Rc<RefCell<Option<ControlRevealRequest>>>,
    saved_local: Option<saved_local_ui::SavedLocal>,
    /// Set while a Properties row, not the dialog, shows this form.
    inline: Option<Box<inline_edit::Visit>>,
}

#[cfg(test)]
impl BindingForm {
    pub(super) fn test_row_focus(&self, row: usize, variable: bool) -> Option<FocusHandle> {
        let row = self.rows.get(row)?;
        if variable {
            row.variable_focus().cloned()
        } else {
            Some(row.focus.clone())
        }
    }

    pub(super) fn test_choice(&self, row: usize) -> Option<String> {
        Some(self.rows.get(row)?.selected()?.1.clone())
    }

    pub(super) fn test_choice_id(&self, key: &str) -> Option<&str> {
        let row = self.rows.iter().find(|row| row.field.key == key)?;
        row.selected().map(|(id, _)| id.as_str())
    }

    pub(super) fn test_choices(&self, row: usize) -> Vec<String> {
        let row = self.rows.get(row);
        row.into_iter()
            .flat_map(|row| row.choices.iter().map(|(_, label)| label.clone()))
            .collect()
    }
}

impl BindingForm {
    pub(super) fn has_browser_picker_heading(&self) -> bool {
        matches!(
            (self.entry.id, self.entry.version),
            (
                crate::catalog::BROWSER_WAIT_ID
                    | crate::catalog::BROWSER_GET_TEXT_ID
                    | crate::catalog::BROWSER_EXTRACT_TABLE_ID,
                1
            )
        )
    }

    pub(super) fn browser_picker_step(&self, draft: &Draft, locale: Locale) -> Option<String> {
        if self.rows.len() <= 1 {
            return None;
        }
        let node = self.live_saved_step(draft)?;
        let row = prior_text_picker::position(draft, node.id())?;
        let step = locale.format(Pattern::StepPosition { row });
        let name = draft.localized_title(node, locale);
        if name == locale.label(self.entry.title) {
            Some(step)
        } else {
            Some(format!("{step} · {name}"))
        }
    }

    // An authored label is meaningful only for this exact live saved visit.
    fn live_saved_step<'a>(&self, draft: &'a Draft) -> Option<&'a Node> {
        let target = self.edit.as_ref()?;
        if draft.binding_target().as_ref() != Some(target) {
            return None;
        }
        let node = draft.selected_node()?;
        matches!(node, Node::Action { action, .. }
            if binding_entry(action).is_some_and(|entry| std::ptr::eq(entry, self.entry))
                || (self.saved_all()
                    && (action.id(), action.version()) == (self.entry.id, self.entry.version)))
        .then_some(node)
    }

    fn saved_text_destination(&self, row: &Row) -> Option<&Id> {
        (self.editing() && prior_text_picker::operand(self.entry, row.field))
            .then(|| prior_text_picker::staged_destination(self))
            .flatten()
    }

    fn read_text_other_choice(&self, index: usize) -> Option<&Id> {
        let field = self.rows.get(index)?.field;
        let counterpart = if prior_text_picker::read_text_path(self.entry, field) {
            read_text_destination_field
        } else if read_text_destination_field(self.entry, field) {
            prior_text_picker::read_text_path
        } else {
            return None;
        };
        let other = self
            .rows
            .iter()
            .find(|row| counterpart(self.entry, row.field))?;
        other.selected().map(|(id, _)| id)
    }

    fn exact_control_reveal(&self, focus: &FocusHandle) -> Option<AnyElement> {
        self.control_reveal(focus, None, px(0.))
    }

    fn control_reveal(
        &self,
        focus: &FocusHandle,
        search: Option<&DestinationFilter>,
        inset: Pixels,
    ) -> Option<AnyElement> {
        let pending = self.reveal_control.clone();
        let token = pending
            .borrow()
            .as_ref()
            .and_then(|request| (request.focus == *focus).then(|| request.token.clone()));
        let layout = search.map(|filter| filter.search_layout.clone());
        if token.is_none() && layout.is_none() {
            return None;
        }
        let focus = focus.clone();
        let scroll = self.scroll.clone();
        Some(
            canvas(
                move |bounds, window, _| {
                    if !focus.is_focused(window) {
                        return;
                    }
                    // The parent has resolved its scroll request before prepaint.
                    // Reveal search once on reflow. Wheel scrolling
                    // alone must still be able to move it outside the aperture.
                    let viewport = scroll.bounds();
                    let margin = if viewport.size.height >= bounds.size.height + inset * 2. {
                        inset
                    } else {
                        px(0.)
                    };
                    let resized = layout.is_some_and(|last| {
                        let current = SearchLayout {
                            viewport: viewport.size,
                            top: bounds.top() - viewport.top() - scroll.offset().y,
                        };
                        last.replace(Some(current)) != Some(current)
                    });
                    let token = match token {
                        Some(token) => token,
                        None if resized => {
                            let token = Rc::new(());
                            pending.replace(Some(ControlRevealRequest {
                                focus: focus.clone(),
                                token: token.clone(),
                            }));
                            token
                        }
                        None => return,
                    };
                    let delta = if bounds.top() < viewport.top() + margin {
                        viewport.top() + margin - bounds.top()
                    } else {
                        (viewport.bottom() - margin - bounds.bottom()).min(px(0.))
                    };
                    let before = scroll.offset();
                    window.on_next_frame(move |w, _| {
                        if !pending.borrow().as_ref().is_some_and(|request| {
                            request.focus == focus && Rc::ptr_eq(&request.token, &token)
                        }) {
                            return;
                        }
                        pending.borrow_mut().take();
                        if focus.is_focused(w)
                            && focus.is_rendered(w)
                            && scroll.offset() == before
                            && delta != px(0.)
                        {
                            let y = (before.y + delta).clamp(-scroll.max_offset().y, px(0.));
                            scroll.set_offset(point(before.x, y));
                            w.refresh();
                        }
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }

    // Search can stage only into an exact, already admitted saved Single form.
    fn destination_filter_current(&self, studio: &Studio) -> bool {
        let (Some(filter), Some(pin), Some(edit), [row], Some(draft)) = (
            &self.destination_filter,
            &self.saved_field_pin,
            &self.edit,
            self.rows.as_slice(),
            studio.document.editable(),
        ) else {
            return false;
        };
        if !pin.matches_draft(&studio.document_session, draft)
            || draft.binding_target().as_ref() != Some(edit)
        {
            return false;
        }
        if filter.target == SavedFilterTarget::ReplaceReplacement {
            return replacement_filter_current(self.entry, draft, row.field);
        }
        if filter.target == SavedFilterTarget::TrimSource {
            return trim_source_filter_current(self.entry, draft, row.field);
        }
        if filter.target == SavedFilterTarget::CsvReadTable {
            return saved_csv_read_table_filter_current(self.entry, draft, row.field);
        }
        if let SavedFilterTarget::CsvReadOption(option) = filter.target {
            return option.current(self.entry, draft, row.field);
        }
        if filter.target.directed_text_identity().is_some() {
            return filter
                .target
                .directed_text_current(self.entry, draft, row.field);
        }
        if filter.target == SavedFilterTarget::ParseSource {
            return filter.parse_source_current(self.entry, draft, row.field);
        }
        if filter.lookup_incumbent.is_some() {
            return filter.lookup_current(self.entry, draft, row.field);
        }
        let Some((field, target)) = SavedFilterTarget::field_for_entry(self.entry) else {
            return false;
        };
        if target != filter.target || !std::ptr::eq(row.field, field) {
            return false;
        }
        if target == SavedFilterTarget::SplitParts {
            return saved_split_parts_current(self.entry, draft, field);
        }
        let editable = if target.is_map_input() {
            MapInputRow::for_entry(self.entry).and_then(|input| input.editable(draft))
        } else if target == SavedFilterTarget::ExcelReadTable {
            saved_excel_read_destination::editable(draft)
        } else if target == SavedFilterTarget::ExcelReadWorksheet {
            saved_excel_read_destination::SavedInput::Worksheet.editable(draft)
        } else if target == SavedFilterTarget::MapDestination {
            saved_map_destination::current(draft)
        } else if target == SavedFilterTarget::FormatTemplate {
            saved_format_template::editable(draft)
        } else if target == SavedFilterTarget::FormatValues {
            saved_format_values::editable(draft)
        } else if target == SavedFilterTarget::FormatDestination {
            saved_format_destination::editable(draft)
        } else if let Some(input) = target.regex_input() {
            input.editable(draft)
        } else if target == SavedFilterTarget::RegexDestination {
            saved_regex_destination::editable(draft)
        } else if saved_parse_json_destination::field_for_entry(self.entry).is_some() {
            saved_parse_json_destination::editable(draft)
        } else if saved_extract_json_destination::field_for_entry(self.entry).is_some() {
            saved_extract_json_destination::editable(draft)
        } else {
            saved_set_variable_destination::editable(draft)
        };
        editable.is_some_and(|(entry, output)| {
            std::ptr::eq(entry, self.entry) && std::ptr::eq(output, field)
        })
    }

    fn direct_local_output_current(&self, studio: &Studio, index: usize) -> bool {
        let (Some(row), Some(draft)) = (self.rows.get(index), studio.document.editable()) else {
            return false;
        };
        !self.editing()
            && prior_text_picker::action(self.entry)
            && row.field.role == FieldRole::Output
            && row.field.key == "text"
            && row.field.ty == FieldType::Text
            && self
                .entry
                .fields()
                .any(|field| std::ptr::eq(field, row.field))
            && local_destination(self.entry, row.field, draft.document().variables())
                == Some(Scalar::Text)
            && row.new_local.as_ref().is_some_and(|local| {
                local.direct_focus.is_some()
                    && local.declaration.scope == Scope::Local
                    && local.declaration.ty == Scalar::Text
            })
            && self
                .inert_insert_pin
                .as_ref()
                .is_some_and(|pin| pin.matches_draft(&studio.document_session, draft))
    }

    fn direct_text_mode_current(&self, studio: &Studio, index: usize) -> bool {
        let (Some(row), Some(draft)) = (self.rows.get(index), studio.document.editable()) else {
            return false;
        };
        if row.field.role != FieldRole::Input || row.text_modes.is_none() || row.input.is_none() {
            return false;
        }
        if !self.editing() {
            return prior_text_picker::source(self.entry, row.field)
                && self
                    .inert_insert_pin
                    .as_ref()
                    .is_some_and(|pin| pin.matches_draft(&studio.document_session, draft));
        }
        let (Some(pin), Some(edit)) = (&self.saved_field_pin, &self.edit) else {
            return false;
        };
        if !pin.matches_draft(&studio.document_session, draft)
            || draft.binding_target().as_ref() != Some(edit)
        {
            return false;
        }
        if let Some(filter) = &self.destination_filter {
            return filter.target.stages_text_reference()
                && self.destination_filter_current(studio);
        }
        // Exact Range's approved optional Text editor already supports both
        // direct Value and Variable staging, but has no general search filter.
        saved_excel_read_destination::SavedInput::Range
            .editable(draft)
            .is_some_and(|(entry, field)| {
                std::ptr::eq(entry, self.entry) && std::ptr::eq(field, row.field)
            })
    }

    fn optional_range_clear_current(&self, studio: &Studio) -> bool {
        let ([row], Some(pin), Some(edit), Some(draft)) = (
            self.rows.as_slice(),
            self.saved_field_pin.as_ref(),
            self.edit.as_ref(),
            studio.document.editable(),
        ) else {
            return false;
        };
        !row.field.required
            && row.text_modes.as_ref().is_some_and(|mode| {
                mode.allow_unset && mode.mode != TextMode::Unset && mode.clear_focus.is_some()
            })
            && pin.matches_draft(&studio.document_session, draft)
            && draft.binding_target().as_ref() == Some(edit)
            && saved_excel_read_destination::SavedInput::Range
                .editable(draft)
                .is_some_and(|(entry, field)| {
                    std::ptr::eq(entry, self.entry) && std::ptr::eq(field, row.field)
                })
    }

    fn filter_candidate<'a>(
        &self,
        field: &Field,
        draft: &'a Draft,
        id: &Id,
    ) -> Option<&'a Variable> {
        let filter = self.destination_filter.as_ref()?;
        let variables = draft.document().variables();
        if matches!(
            filter.target,
            SavedFilterTarget::TrimSource | SavedFilterTarget::ReplaceSource
        ) {
            if self.rows.iter().any(|row| {
                std::ptr::eq(row.field, field) && row.choices.iter().any(|(choice, _)| choice == id)
            }) && let Some(output) = variables
                .iter()
                .find(|variable| &variable.id == id && variable.scope == Scope::Output)
            {
                // The pinned row already contains the Editor-proven intersection
                // for a batch. Apply still validates the change in the Editor.
                return Some(output);
            }
            if let Some(item) = prior_text_picker::saved_loop_items(draft, self.entry, field)
                .find(|item| &item.id == id)
            {
                return Some(item);
            }
        }
        if filter.target == SavedFilterTarget::ReplaceReplacement {
            return replacement_choice(field, variables, id);
        }
        if filter.target == SavedFilterTarget::TrimSource {
            return trim_source_projection(field)?.selected_workflow_input(field, variables, id);
        }
        if filter.target == SavedFilterTarget::CsvReadTable {
            return csv_read_table_presentation(field)?
                .selected_writable_destination(field, variables, id);
        }
        if let SavedFilterTarget::CsvReadOption(option) = filter.target {
            return option
                .presentation(field)?
                .selected_declared_reference(field, variables, id);
        }
        if filter.target.directed_text_identity().is_some() {
            return filter.target.directed_text_choice(field, variables, id);
        }
        if filter.target == SavedFilterTarget::ParseSource {
            return saved_parse_json_source::candidate(field, variables, id);
        }
        if filter.lookup_incumbent.is_some() {
            return filter.target.lookup_choice(field, variables, id);
        }
        let (canonical, target) = SavedFilterTarget::field_for_entry(self.entry)?;
        if filter.target != target || !std::ptr::eq(canonical, field) {
            return None;
        }
        if target == SavedFilterTarget::SplitParts {
            saved_split_parts(self.entry)?
                .1
                .selected_writable_destination(field, variables, id)
        } else if target.is_map_input() {
            saved_map_destination::workflow_input(field, variables, id)
        } else if target == SavedFilterTarget::ExcelReadTable {
            saved_excel_read_destination::writable_destination(field, variables, id)
        } else if target == SavedFilterTarget::ExcelReadWorksheet {
            saved_excel_read_destination::SavedInput::Worksheet.workflow_input(field, variables, id)
        } else if target == SavedFilterTarget::MapDestination {
            saved_map_destination::writable_destination(field, variables, id)
        } else if target == SavedFilterTarget::FormatTemplate {
            present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .ok()?
            .selected_workflow_input(field, variables, id)
        } else if target == SavedFilterTarget::FormatValues {
            saved_format_values::workflow_input(field, variables, id)
        } else if target == SavedFilterTarget::FormatDestination {
            saved_format_destination::writable_destination(field, variables, id)
        } else if target.regex_input().is_some() {
            present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .ok()?
            .selected_workflow_input(field, variables, id)
        } else if target == SavedFilterTarget::RegexDestination {
            saved_regex_destination::writable_destination(field, variables, id)
        } else if saved_parse_json_destination::field_for_entry(self.entry).is_some() {
            saved_parse_json_destination::writable_destination(field, variables, id)
        } else if saved_set_variable_destination::field_for_entry(self.entry).is_some() {
            saved_set_variable_destination::writable_destination(field, variables, id)
        } else {
            variables
                .iter()
                .find(|variable| &variable.id == id && variable.validate_reference(field).is_ok())
        }
    }

    pub(super) fn edit_title(&self, locale: Locale) -> String {
        if self.batch.is_some() {
            return locale.label(shared_field_edit::TITLE).into();
        }
        if self.rows.len() > 1 {
            return locale.label(Msg::FormEditAll).into();
        }
        format!(
            "{} · {}",
            locale.label(Msg::FormEditBinding),
            form_label(self.entry, self.rows[0].field, locale)
        )
    }

    #[cfg(all(test, debug_assertions, target_os = "linux"))]
    pub(super) fn action(&self) -> &'static Entry {
        self.entry
    }

    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Edit All, Batch, and Add forms with a Browser Target use the centered sheet.
    pub(super) fn edit_all_sheet_width(&self) -> Option<Pixels> {
        if self.batch.is_some() {
            return Some(px(520.));
        }
        if !self.editing() && self.has_browser_picker_heading() {
            return Some(px(640.));
        }
        (self.editing() && self.rows.len() > 1)
            .then(|| px(if self.rows.len() >= 5 { 640. } else { 520. }))
    }

    /// Guidance is local to a current Lookup v1 insertion. Never replace a
    /// validation error for an edit, stale insertion, or any other action.
    fn lookup_guidance_allowed(&self, draft: &Draft, target: &Target) -> bool {
        (self.entry.id, self.entry.version) == ("data.lookup", 1)
            && !self.editing()
            && &target.slot.workflow == draft.document().id()
            && target.slot.revision == draft.document().revision()
    }

    fn missing_lookup_input(row: &Row, locale: Locale) -> Option<&'static str> {
        if !row.field.required || row.has_choices() || row.input.is_some() {
            return None;
        }
        let guidance = match (&row.field.role, row.field.key, &row.field.ty) {
            (FieldRole::Input, "table", FieldType::DataTable) => Msg::Source(
                "Table: add a DataTable in Data → Workflow input (Esc to close).",
                "Bảng: thêm DataTable trong Dữ liệu → Đầu vào quy trình (Esc để đóng).",
            ),
            (FieldRole::Input, "key", FieldType::Record) => Msg::Source(
                "Key: add a Record in Data → Workflow input (Esc to close).",
                "Khóa: thêm Record trong Dữ liệu → Đầu vào quy trình (Esc để đóng).",
            ),
            _ => return None,
        };
        Some(locale.label(guidance))
    }
    fn format_record_row(&self) -> Option<&Row> {
        if self.editing() || self.format_record_review.is_none() {
            return None;
        }
        let id = ActionIdentity {
            id: FORMAT_ID,
            version: 1,
        };
        if (self.entry.id, self.entry.version) != (id.id, id.version) {
            return None;
        }
        let factory = present(id).ok()?;
        let fields = factory.format_insert_fields()?;
        let [_, values, _] = self.rows.as_slice() else {
            return None;
        };
        let exact = factory.field(crate::catalog::action_factory::FieldIdentity {
            action: id,
            role: &FieldRole::Input,
            key: "values",
        })?;
        if !self
            .rows
            .iter()
            .zip(fields)
            .all(|(row, field)| std::ptr::eq(row.field, field))
            || !std::ptr::eq(values.field, exact.descriptor)
        {
            return None;
        }
        Some(values)
    }

    fn staged_format_record(&self, draft: &Draft) -> Option<Id> {
        let row = self.format_record_row()?;
        let (selected, _) = row.selected()?;
        let factory = present(ActionIdentity {
            id: FORMAT_ID,
            version: 1,
        })
        .ok()?;
        let exact =
            factory.selected_workflow_input(row.field, draft.document().variables(), selected)?;
        Some(exact.id.clone())
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        if let Some(local) = self.saved_local.as_ref().filter(|local| local.active) {
            return local.name.read(cx).is_composing();
        }
        self.destination_filter.as_ref().is_some_and(|filter| {
            if let [row] = self.rows.as_slice() {
                filter.visible_for(row) && filter.input.read(cx).is_composing()
            } else {
                filter.input.read(cx).is_composing()
            }
        }) || self
            .rows
            .iter()
            .filter_map(|row| {
                row.literal()
                    .or_else(|| row.active_local().map(|local| &local.name))
            })
            .any(|input| input.read(cx).is_composing())
            || self
                .rows
                .iter()
                .filter_map(|row| row.browser_target.as_ref())
                .any(|target| target.composing(cx))
            || self
                .rows
                .iter()
                .filter_map(|row| row.projection.as_ref())
                .any(|form| form.composing(cx))
    }
    #[cfg(test)]
    pub(super) fn assert_saved_csv_table_choice(
        &self,
        cx: &App,
        candidates: [&str; 2],
        selected: &str,
    ) -> [FocusHandle; 2] {
        let [row] = self.rows.as_slice() else {
            panic!("expected the saved CSV Read Single field");
        };
        assert!(self.editing() && self.wraps_required_output);
        assert_eq!((self.entry.id, self.entry.version), ("csv.read", 1));
        assert!(csv_read_table_presentation(row.field).is_some());
        assert!(row.input.is_none() && row.new_local.is_none());
        let filter = self
            .destination_filter
            .as_ref()
            .expect("saved Table search");
        assert!(filter.target == SavedFilterTarget::CsvReadTable);
        assert!(filter.input.read(cx).value().is_empty());
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            candidates
        );
        assert_eq!(row.selected().map(|(id, _)| id.as_str()), Some(selected));
        [row.focus.clone(), filter.input.focus_handle(cx)]
    }

    #[cfg(test)]
    pub(super) fn assert_inert_file_read_path(
        &self,
        cx: &App,
        action: &str,
        saved: bool,
        value: &str,
    ) -> FocusHandle {
        assert_eq!((self.entry.id, self.entry.version), (action, 1));
        assert_eq!(self.editing(), saved);
        assert!(self.destination_filter.is_none());
        let row = self.rows.first().expect("canonical FilePath input");
        if saved {
            assert_eq!(self.rows.len(), 1, "saved Path Single only");
        }
        assert_eq!(
            (&row.field.role, row.field.key, &row.field.ty),
            (&FieldRole::Input, "path", &FieldType::FilePath)
        );
        assert!(row.selected().is_none() && row.new_local.is_none());
        let literal = row.literal().expect("inert authored FilePath editor");
        assert_eq!(literal.read(cx).value(), value);
        literal.focus_handle(cx)
    }

    #[cfg(test)]
    pub(super) fn assert_inert_file_read_insert_destination(
        &self,
        optional_inputs: &[&str],
        key: &str,
        ty: &FieldType,
        destination: &str,
        staged: bool,
    ) -> FocusHandle {
        assert!(!self.editing() && self.destination_filter.is_none());
        let [_, optional @ .., row] = self.rows.as_slice() else {
            panic!("expected the exact Insert input and destination rows");
        };
        assert!(
            optional
                .iter()
                .map(|input| input.field.key)
                .eq(optional_inputs.iter().copied())
        );
        for input in optional {
            assert_eq!(
                (&input.field.role, &input.field.ty),
                (&FieldRole::Input, &FieldType::Text)
            );
            assert!(!input.field.required && input.selected().is_none());
        }
        assert_eq!(
            (&row.field.role, row.field.key, &row.field.ty),
            (&FieldRole::Output, key, ty)
        );
        assert!(row.field.required && row.new_local.is_none() && row.input.is_none());
        let [(candidate, _)] = row.choices.as_slice() else {
            panic!("only the declared typed Local may be selected");
        };
        assert_eq!(candidate.as_str(), destination);
        assert_eq!(
            row.selected().map(|(id, _)| id.as_str()),
            staged.then_some(destination)
        );
        row.focus.clone()
    }

    pub(super) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        if let Some(local) = self.saved_local.as_ref().filter(|local| local.active) {
            return vec![local.toggle.clone(), local.name.focus_handle(cx)];
        }
        let mut controls = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            if let Some(web) = &row.web_connection {
                controls.extend(web.controls(row));
                continue;
            }
            if let Some(target) = &row.browser_target {
                controls.extend(target.controls(cx));
            }
            if let Some(projection) = &row.projection {
                controls.extend(projection.controls(cx));
            }
            if let Some(input) = row.literal() {
                controls.push(input.focus_handle(cx));
            }
            controls.extend(self.path_browse.focus(index, row).cloned());
            controls.extend(
                self.csv_check
                    .as_ref()
                    .and_then(|visit| visit.focus(index, row, cx))
                    .cloned(),
            );
            let excel = ExcelSessionRow::for_field(self.entry, row.field);
            if excel == Some(ExcelSessionRow::ClosePolicy)
                || (row.has_choices() && excel != Some(ExcelSessionRow::CreateLocal))
            {
                controls.push(row.focus.clone());
            }
            if let Some(focus) = row.variable_focus() {
                controls.push(focus.clone());
            }
            if let Some(local) = row.active_local() {
                controls.push(local.name.focus_handle(cx));
            }
            if let Some(focuses) = self
                .wait_display_units
                .as_ref()
                .and_then(|visit| visit.controls(row))
            {
                controls.extend(focuses.iter().cloned());
            }
        }
        if let Some(review) = &self.format_record_review
            && self
                .format_record_row()
                .is_some_and(|row| row.selected().is_some())
        {
            controls.push(review.clone());
        }
        if let (Some(filter), [row]) = (&self.destination_filter, self.rows.as_slice())
            && filter.visible_for(row)
        {
            controls.push(filter.input.focus_handle(cx));
            controls.extend(
                filter
                    .visible_indices(row, cx)
                    .into_iter()
                    .map(|index| filter.result_focus[index].clone()),
            );
        }
        if let Some(local) = &self.saved_local {
            controls.push(local.toggle.clone());
        }
        controls.extend(self.batch_action_focus(cx));
        controls
    }
    fn has_saved_role_groups(&self) -> bool {
        use properties_sections::Kind;
        self.editing()
            && self.rows.windows(2).any(|rows| {
                Kind::from_role(&rows[0].field.role) != Kind::from_role(&rows[1].field.role)
            })
    }

    fn row_has_focus(row: &Row, window: &Window, cx: &App) -> bool {
        row.focus.is_focused(window)
            || row
                .projection
                .as_ref()
                .is_some_and(|form| form.controls(cx).iter().any(|f| f.is_focused(window)))
            || row.browser_target.as_ref().is_some_and(|target| {
                target
                    .controls(cx)
                    .iter()
                    .any(|focus| focus.is_focused(window))
            })
            || row
                .variable_focus()
                .is_some_and(|focus| focus.is_focused(window))
            || row
                .active_local()
                .is_some_and(|local| local.name.focus_handle(cx).is_focused(window))
            || row
                .literal()
                .is_some_and(|input| input.focus_handle(cx).is_focused(window))
    }

    pub(super) fn reveal_focus(&self, window: &Window, cx: &App) {
        self.reveal_control
            .replace(window.focused(cx).map(|focus| ControlRevealRequest {
                focus,
                token: Rc::new(()),
            }));
        if self.saved_local.as_ref().is_some_and(|local| {
            local.toggle.is_focused(window)
                || (local.active && local.name.focus_handle(cx).is_focused(window))
        }) {
            self.reveal_row(0);
            return;
        }
        if self
            .format_record_review
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
        {
            self.reveal_row(1);
            return;
        }
        if let (Some(filter), [row]) = (&self.destination_filter, self.rows.as_slice())
            && filter.visible_for(row)
        {
            let shown = filter
                .visible_indices(row, cx)
                .into_iter()
                .position(|index| filter.result_focus[index].is_focused(window));
            if shown.is_some() || filter.input.focus_handle(cx).is_focused(window) {
                if self.batch.is_none() || !prior_text_picker::operand(self.entry, row.field) {
                    if let Some(index) = shown {
                        filter.scroll.scroll_to_item(index);
                    }
                    self.reveal_row(0);
                }
                // In the shared Text editor, search and results reveal their
                // exact control in the same scrollbar as the preview.
                return;
            }
        }
        if let Some((index, _)) = self.rows.iter().enumerate().find(|(index, row)| {
            Self::row_has_focus(row, window, cx)
                || self
                    .path_browse
                    .focus(*index, row)
                    .is_some_and(|focus| focus.is_focused(window))
                || self
                    .csv_check
                    .as_ref()
                    .and_then(|visit| visit.focus(*index, row, cx))
                    .is_some_and(|focus| focus.is_focused(window))
                || self
                    .wait_display_units
                    .as_ref()
                    .and_then(|visit| visit.controls(row))
                    .is_some_and(|focuses| focuses.iter().any(|focus| focus.is_focused(window)))
        }) {
            self.reveal_row(index);
        }
    }

    fn reveal_row(&self, index: usize) {
        // The title and capability notice precede one scroll item per field.
        self.scroll.scroll_to_item(index + 2);
    }

    /// Return a refused submission to the row's current interactive mode.
    /// Never focus a retired chooser when the Literal is the actual control.
    fn focus_refused_row(&self, index: usize, window: &mut Window, cx: &mut Context<Studio>) {
        let row = &self.rows[index];
        if let Some(target) = &row.browser_target {
            window.focus(&target.refused_focus(cx), cx);
        } else if let Some(projection) = &row.projection {
            window.focus(&projection.controls(cx)[0], cx);
        } else if let Some(input) = row.literal() {
            window.focus(&input.focus_handle(cx), cx);
        } else if row.has_choices() {
            window.focus(row.variable_focus().unwrap_or(&row.focus), cx);
        } else {
            // Reveal the explanation for an unavailable Output without
            // moving focus from the rendered control that invoked Apply.
            if row.field.role == FieldRole::Output || rename_source_field(row.field) {
                self.reveal_row(index);
            }
            return;
        }
        self.reveal_focus(window, cx);
    }

    fn checked_change(
        &self,
        index: usize,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<Change, &'static str> {
        self.rows[index].change(locale, cx).inspect_err(|&reason| {
            if let Some(inline) = &self.inline_refusal {
                inline.record(index, reason);
            }
            self.focus_refused_row(index, window, cx);
        })
    }

    pub(super) fn apply(
        &self,
        draft: &mut Draft,
        target: &Target,
        document_session: &Rc<()>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<bool, &'static str> {
        if let Some(batch) = &self.batch {
            return batch.apply(self, draft, document_session, locale, window, cx);
        }
        if let Some(inline) = &self.inline_refusal {
            inline.reset();
        }
        let stale = locale.label(Msg::FormStale);
        if self.entry.http_get() {
            return self.apply_http(draft, target, document_session, locale, window, cx);
        }
        if self.entry.typed_pure_form() {
            if self
                .inert_insert_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                || self
                    .edit
                    .as_ref()
                    .is_some_and(|edit| draft.binding_target().as_ref() != Some(edit))
            {
                return Err(stale);
            }
            for (index, row) in self.rows.iter().enumerate() {
                if let Some(reason) = self.pure_refusal(row, draft, locale, cx) {
                    if let Some(inline) = &self.inline_refusal {
                        inline.record(index, reason);
                    }
                    self.focus_refused_row(index, window, cx);
                    return Err(reason);
                }
            }
        }
        if let Some(local) = self.saved_local.as_ref().filter(|local| local.active) {
            let (Some(edit), [row]) = (&self.edit, self.rows.as_slice()) else {
                return Err(stale);
            };
            if !local.current(self.entry, row.field, edit, draft, document_session)
                || local.name.read(cx).is_composing()
            {
                return Err(stale);
            }
            let variable = Variable {
                name: local.name.read(cx).value().trim().to_owned(),
                ..local.declaration.clone()
            };
            return draft
                .set_saved_local_output(edit, self.entry, row.field, variable)
                .map_err(|error| {
                    window.focus(&local.name.focus_handle(cx), cx);
                    self.reveal_focus(window, cx);
                    if error
                        == lensweft_editor::workflow::DraftEditError::Edit(
                            EditError::InvalidVariableName,
                        )
                    {
                        locale.label(Msg::Source(
                            "Enter a unique local data item name without control characters.",
                            "Nhập tên mục dữ liệu cục bộ duy nhất và không chứa ký tự điều khiển.",
                        ))
                    } else {
                        locale.label(crate::model::bounded_authoring_error(error))
                    }
                });
        }
        if self.editing()
            && self.rows.len() > 1
            && saved_file_write_text_path::all_fields(self.entry).is_some()
        {
            return saved_file_write_text_path::prepare_all(
                self,
                draft,
                document_session,
                locale,
                window,
                cx,
            );
        }
        if self.editing() && self.entry.file_list_insert() {
            return saved_file_list::apply(self, draft, document_session, locale, window, cx);
        }
        if self.editing() && self.entry.file_transfer_insert() {
            return saved_file_transfer::apply(self, draft, document_session, locale, window, cx);
        }
        let replace = (self.entry.id, self.entry.version) == ("text.replace", 1);
        let trim_filter = self
            .destination_filter
            .as_ref()
            .is_some_and(|filter| filter.target == SavedFilterTarget::TrimSource);
        if trim_filter
            && (self
                .saved_field_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                || draft.binding_target().as_ref() != self.edit.as_ref()
                || !matches!(self.rows.as_slice(), [row] if trim_source_filter_current(self.entry, draft, row.field)))
        {
            return Err(stale);
        }
        if self
            .destination_filter
            .as_ref()
            .is_some_and(|filter| filter.target == SavedFilterTarget::ReplaceReplacement)
            && (self
                .saved_field_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                || draft.binding_target().as_ref() != self.edit.as_ref()
                || !matches!(self.rows.as_slice(), [row] if replacement_filter_current(self.entry, draft, row.field)))
        {
            return Err(stale);
        }
        if let Some(direct) = self
            .destination_filter
            .as_ref()
            .map(|filter| filter.target)
            .filter(|target| target.directed_text_identity().is_some())
            && (self
                .saved_field_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                || draft.binding_target().as_ref() != self.edit.as_ref()
                || !matches!(self.rows.as_slice(), [row] if direct.directed_text_current(self.entry, draft, row.field)))
        {
            return Err(stale);
        }
        if let Some(filter) = self
            .destination_filter
            .as_ref()
            .filter(|filter| filter.lookup_incumbent.is_some())
            && (self
                .saved_field_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                || draft.binding_target().as_ref() != self.edit.as_ref()
                || !matches!(self.rows.as_slice(), [row] if
                    filter.lookup_current(self.entry, draft, row.field)))
        {
            return Err(stale);
        }
        if self
            .destination_filter
            .as_ref()
            .is_some_and(|filter| filter.target == SavedFilterTarget::CsvReadTable)
            && (self
                .saved_field_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                || draft.binding_target().as_ref() != self.edit.as_ref()
                || !matches!(self.rows.as_slice(), [row] if
                    saved_csv_read_table_filter_current(self.entry, draft, row.field)))
        {
            return Err(stale);
        }
        if let Some(filter) = self.destination_filter.as_ref()
            && let SavedFilterTarget::CsvReadOption(option) = filter.target
            && (self
                .saved_field_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                || draft.binding_target().as_ref() != self.edit.as_ref()
                || !matches!(self.rows.as_slice(), [row] if
                    option.current(self.entry, draft, row.field)))
        {
            return Err(stale);
        }
        if let Some(field) = saved_file_write_text_path::encoding_field_for_entry(self.entry)
            && let [row] = self.rows.as_slice()
            && std::ptr::eq(row.field, field)
        {
            let (Some(edit), Some(pin)) = (&self.edit, &self.saved_field_pin) else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || saved_file_write_text_path::encoding_state(draft)
                    .is_none_or(|(current, _)| !std::ptr::eq(current, field))
            {
                return Err(stale);
            }
            let Change::Input { key, value } = self.checked_change(0, locale, window, cx)? else {
                return Err(stale);
            };
            if key != field.key {
                return Err(stale);
            }
            return draft.set_saved_file_write_text_encoding(edit, value).map_err(|error| match error {
                lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                    window.focus(&row.focus, cx);
                    self.reveal_focus(window, cx);
                    locale.label(Msg::Source(
                        "This edit would exceed the workflow size limit. Remove some content and try again.",
                        "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                    ))
                }
                lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
            });
        }
        if let Some(field) = saved_file_write_text_path::output_field_for_entry(self.entry)
            && let [row] = self.rows.as_slice()
            && std::ptr::eq(row.field, field)
        {
            let (Some(edit), Some(pin)) = (&self.edit, &self.saved_field_pin) else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || saved_file_write_text_path::editable_output(draft)
                    .is_none_or(|current| !std::ptr::eq(current, field))
            {
                return Err(stale);
            }
            let Change::Output {
                key,
                value: Some(id),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key || !saved_file_write_text_path::accepts_output(draft, field, &id) {
                return Err(locale.label(Msg::BindingUnavailable));
            }
            return draft
                .set_saved_file_write_text_output(edit, id)
                .map_err(|error| match error {
                    lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                        window.focus(&row.focus, cx);
                        self.reveal_focus(window, cx);
                        locale.label(Msg::Source(
                            "This edit would exceed the workflow size limit. Remove some content and try again.",
                            "Thao tác này sẽ vượt giới hạn dung lượng quy trình. Hãy bớt nội dung rồi thử lại.",
                        ))
                    }
                    lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
                });
        }
        if let Some(field) = saved_file_write_text_path::text_field_for_entry(self.entry)
            && let [row] = self.rows.as_slice()
            && std::ptr::eq(row.field, field)
        {
            let (Some(edit), Some(pin)) = (&self.edit, &self.saved_field_pin) else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || saved_file_write_text_path::editable_text(draft)
                    .is_none_or(|current| !std::ptr::eq(current, field))
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key || !saved_file_write_text_path::accepts_text(draft, field, &value) {
                return Err(locale.label(Msg::BindingUnavailable));
            }
            return draft
                .set_saved_file_write_text_operand(edit, value)
                .map_err(|error| match error {
                    lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                        let focus = row
                            .literal()
                            .map(|input| input.focus_handle(cx))
                            .or_else(|| row.variable_focus().cloned())
                            .unwrap_or_else(|| row.focus.clone());
                        window.focus(&focus, cx);
                        self.reveal_focus(window, cx);
                        locale.label(Msg::Source(
                            "This edit would exceed the workflow size limit. Remove some content and try again.",
                            "Thao tác này sẽ vượt giới hạn dung lượng quy trình. Hãy bớt nội dung rồi thử lại.",
                        ))
                    }
                    lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
                });
        }
        if let Some(field) = saved_file_write_text_path::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_file_write_text_path::editable(draft).is_none_or(|(entry, current)| {
                    !std::ptr::eq(entry, self.entry) || !std::ptr::eq(current, field)
                })
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::PathRequired));
            };
            if key != field.key || !saved_file_write_text_path::accepts(draft, field, &value) {
                return Err(locale.label(Msg::BindingUnavailable));
            }
            return draft
                .set_saved_file_write_text_path(edit, value)
                .map_err(|error| match error {
                    lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                        let focus = row
                            .literal()
                            .map(|input| input.focus_handle(cx))
                            .or_else(|| row.variable_focus().cloned())
                            .unwrap_or_else(|| row.focus.clone());
                        window.focus(&focus, cx);
                        self.reveal_focus(window, cx);
                        locale.label(Msg::Source(
                            "This edit would exceed the workflow size limit. Remove some content and try again.",
                            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                        ))
                    }
                    lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
                });
        }
        if let Some(field) = saved_set_variable_destination::literal_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_set_variable_destination::editable_literal(draft).is_none_or(
                    |(entry, input, _)| {
                        !std::ptr::eq(entry, self.entry) || !std::ptr::eq(input, field)
                    },
                )
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(Input::Text(value)),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(stale);
            };
            if key != field.key {
                return Err(stale);
            }
            return draft
                .set_saved_set_variable_text_literal(edit, value)
                .map_err(|error| {
                    self.focus_refused_row(0, window, cx);
                    locale.label(crate::model::bounded_authoring_error(error))
                });
        }
        if let Some(field) = saved_set_variable_destination::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_set_variable_destination::editable(draft).is_none_or(|(entry, output)| {
                    !std::ptr::eq(entry, self.entry) || !std::ptr::eq(output, field)
                })
            {
                return Err(stale);
            }
            let Change::Output {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            saved_set_variable_destination::writable_destination(
                field,
                draft.document().variables(),
                &value,
            )
            .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            return draft
                .set_saved_set_variable_text_destination(edit, value)
                .map_err(|msg| locale.label(msg));
        }
        if let Some(field) = saved_extract_json_destination::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_extract_json_destination::editable(draft).is_none_or(|(entry, output)| {
                    !std::ptr::eq(entry, self.entry) || !std::ptr::eq(output, field)
                })
            {
                return Err(stale);
            }
            let Change::Output {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            return draft
                .set_saved_extract_json_destination(edit, value)
                .map_err(|error| {
                    if matches!(
                        &error,
                        lensweft_editor::workflow::DraftEditError::WireTooLarge
                    ) {
                        window.focus(&row.focus, cx);
                        self.reveal_focus(window, cx);
                    }
                    locale.label(crate::model::bounded_authoring_error(error))
                });
        }
        if let Some(field) = saved_parse_json_source::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin), Some(filter)) = (
                self.rows.as_slice(),
                &self.edit,
                &self.saved_field_pin,
                &self.destination_filter,
            ) else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || !filter.parse_source_current(self.entry, draft, field)
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(Input::Variable(id)),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(stale);
            };
            if key != field.key
                || saved_parse_json_source::candidate(field, draft.document().variables(), &id)
                    .is_none()
            {
                return Err(stale);
            }
            return draft.set_saved_parse_json_source(edit, id).map_err(|msg| {
                window.focus(&row.focus, cx);
                self.reveal_focus(window, cx);
                locale.label(msg)
            });
        }
        if let Some(field) = saved_parse_json_destination::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_parse_json_destination::editable(draft).is_none_or(|(entry, field)| {
                    !std::ptr::eq(entry, self.entry) || !std::ptr::eq(row.field, field)
                })
            {
                return Err(stale);
            }
            let Change::Output {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            saved_parse_json_destination::writable_destination(
                field,
                draft.document().variables(),
                &value,
            )
            .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            return draft
                .set_saved_parse_json_destination(edit, value)
                .map_err(|error| match error {
                    lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                        window.focus(&row.focus, cx);
                        self.reveal_focus(window, cx);
                        locale.label(Msg::Source(
                            "This edit would exceed the workflow size limit. Remove some content and try again.",
                            "Thao tác này sẽ vượt giới hạn dung lượng quy trình. Hãy bớt nội dung rồi thử lại.",
                        ))
                    }
                    lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
                });
        }
        if let Some(input) = MapInputRow::for_entry(self.entry) {
            let field = input.canonical_field().ok_or(stale)?;
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || input.editable(draft).is_none_or(|(entry, canonical)| {
                    !std::ptr::eq(entry, self.entry) || !std::ptr::eq(field, canonical)
                })
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(Input::Variable(id)),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            saved_map_destination::workflow_input(field, draft.document().variables(), &id)
                .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            let result = match input {
                MapInputRow::Source => draft.set_saved_map_columns_source(edit, id),
                MapInputRow::Mapping => draft.set_saved_map_columns_mapping(edit, id),
            };
            return result.map_err(|msg| {
                window.focus(&row.focus, cx);
                self.reveal_focus(window, cx);
                locale.label(msg)
            });
        }
        let excel_input = saved_excel_read_destination::SavedInput::for_entry(self.entry);
        if let Some(field) = saved_excel_read_destination::field_for_entry(self.entry)
            .or_else(|| excel_input.and_then(|input| input.canonical()))
        {
            let route = if let Some(input) = excel_input {
                input.editable(draft)
            } else {
                saved_excel_read_destination::editable(draft)
            };
            let ([row], Some(edit), Some(pin), Some((entry, current))) = (
                self.rows.as_slice(),
                &self.edit,
                &self.saved_field_pin,
                route,
            ) else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(entry, self.entry)
                || !std::ptr::eq(current, field)
                || !std::ptr::eq(row.field, field)
            {
                return Err(stale);
            }
            let change = self.checked_change(0, locale, window, cx)?;
            match (excel_input, &change) {
                (Some(input), Change::Input { key, value }) if key == field.key => {
                    if let Some(reason) = input.population_refusal(field, draft, value.as_ref()) {
                        let focus = row
                            .literal()
                            .map(|literal| literal.focus_handle(cx))
                            .or_else(|| row.variable_focus().cloned())
                            .unwrap_or_else(|| row.focus.clone());
                        window.focus(&focus, cx);
                        self.reveal_focus(window, cx);
                        let reason = locale.label(reason);
                        if let Some(inline) = &self.inline_refusal {
                            inline.record(0, reason);
                        }
                        return Err(reason);
                    }
                    // update(None) refuses a missing key. An unchanged visible
                    // Unset/Empty/Value/Variable is deliberate no-op instead.
                    if input.current(draft).ok_or(stale)?.1 == value.as_ref() {
                        return Ok(false);
                    }
                }
                (
                    None,
                    Change::Output {
                        key,
                        value: Some(value),
                    },
                ) if key == field.key => {
                    saved_excel_read_destination::writable_destination(
                        field,
                        draft.document().variables(),
                        value,
                    )
                    .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
                }
                _ => return Err(stale),
            }
            return draft
                .set_saved_excel_read_binding(edit, change)
                .map_err(|error| {
                    let focus = row
                        .literal()
                        .map(|literal| literal.focus_handle(cx))
                        .or_else(|| row.variable_focus().cloned())
                        .unwrap_or_else(|| row.focus.clone());
                    window.focus(&focus, cx);
                    self.reveal_focus(window, cx);
                    match error {
                        lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                            locale.label(Msg::Source(
                                "The edit exceeds the saved workflow size limit.",
                                "Thay đổi vượt quá giới hạn dung lượng quy trình đã lưu.",
                            ))
                        }
                        lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
                    }
                });
        }
        if let Some(field) = saved_map_destination::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_map_destination::current(draft).is_none()
            {
                return Err(stale);
            }
            let Change::Output {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            saved_map_destination::writable_destination(
                field,
                draft.document().variables(),
                &value,
            )
            .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            return draft
                .set_saved_map_columns_destination(edit, value)
                .map_err(|msg| locale.label(msg));
        }
        if let Some(field) = saved_regex_destination::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin), Some((entry, current))) = (
                self.rows.as_slice(),
                &self.edit,
                &self.saved_field_pin,
                saved_regex_destination::editable(draft),
            ) else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(entry, self.entry)
                || !std::ptr::eq(current, field)
                || !std::ptr::eq(row.field, field)
            {
                return Err(stale);
            }
            let Change::Output {
                key,
                value: Some(id),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key
                || saved_regex_destination::writable_destination(
                    field,
                    draft.document().variables(),
                    &id,
                )
                .is_none()
            {
                return Err(stale);
            }
            return draft.set_saved_regex_destination(edit, id).map_err(|msg| {
                window.focus(&row.focus, cx);
                self.reveal_focus(window, cx);
                locale.label(msg)
            });
        }
        if let Some(input) = saved_regex_input::InputRow::for_entry(self.entry) {
            let ([row], Some(edit), Some(pin), Some((entry, field))) = (
                self.rows.as_slice(),
                &self.edit,
                &self.saved_field_pin,
                input.editable(draft),
            ) else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(entry, self.entry)
                || !std::ptr::eq(field, row.field)
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            if !input.accepts(field, draft.document().variables(), &value) {
                return Err(locale.label(Msg::BindingUnavailable));
            }
            return draft
                .set_saved_regex_input(edit, field.key, value)
                .map_err(|error| {
                    if let Some(input) = row.literal() {
                        window.focus(&input.focus_handle(cx), cx);
                    } else {
                        window.focus(row.variable_focus().unwrap_or(&row.focus), cx);
                    }
                    self.reveal_focus(window, cx);
                    locale.label(error)
                });
        }
        if let Some(field) = saved_format_values::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_format_values::editable(draft).is_none()
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(Input::Variable(id)),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            saved_format_values::workflow_input(field, draft.document().variables(), &id)
                .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            return draft.set_saved_format_values(edit, id).map_err(|msg| {
                window.focus(&row.focus, cx);
                self.reveal_focus(window, cx);
                locale.label(msg)
            });
        }
        if let Some(field) = saved_format_template::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_format_template::editable(draft).is_none()
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            if !saved_format_template::accepts(field, draft.document().variables(), &value) {
                return Err(locale.label(Msg::BindingUnavailable));
            }
            return draft
                .set_saved_format_template(edit, value)
                .map_err(|error| match error {
                    lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                        if let Some(input) = row.literal() {
                            window.focus(&input.focus_handle(cx), cx);
                        } else {
                            window.focus(row.variable_focus().unwrap_or(&row.focus), cx);
                        }
                        self.reveal_focus(window, cx);
                        locale.label(Msg::Source(
                            "This edit would exceed the workflow size limit. Remove some content and try again.",
                            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                        ))
                    }
                    lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
                });
        }
        if let Some(field) = saved_format_destination::field_for_entry(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || saved_format_destination::editable(draft).is_none()
            {
                return Err(stale);
            }
            let Change::Output {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            saved_format_destination::writable_destination(
                field,
                draft.document().variables(),
                &value,
            )
            .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            return draft
                .set_saved_format_destination(edit, value)
                .map_err(|error| match error {
                    lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                        window.focus(&row.focus, cx);
                        self.reveal_focus(window, cx);
                        locale.label(Msg::Source(
                            "This edit would exceed the workflow size limit. Remove some content and try again.",
                            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                        ))
                    }
                    lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
                });
        }
        if let Some(field) = saved_date_parse::saved_date_parse_destination_field(self.entry) {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !std::ptr::eq(row.field, field)
                || current_saved_date_parse_destination(draft).is_none()
            {
                return Err(stale);
            }
            let Change::Output {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            saved_date_parse::writable_destination(field, draft.document().variables(), &value)
                .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            return draft
                .set_saved_date_parse_destination(edit, value)
                .map_err(|msg| {
                    if msg == crate::model::SAVED_DATE_WIRE_TOO_LARGE {
                        window.focus(&row.focus, cx);
                        self.reveal_focus(window, cx);
                    }
                    locale.label(msg)
                });
        }
        if let Some((kind, field)) =
            crate::saved_date_parse::saved_date_parse_input_field(self.entry)
        {
            let [row] = self.rows.as_slice() else {
                return Err(stale);
            };
            let Some(edit) = &self.edit else {
                return Err(stale);
            };
            if self
                .saved_field_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                || draft.binding_target().as_ref() != Some(edit)
                || current_saved_date_parse_input(draft, self.entry)
                    .is_none_or(|current| !std::ptr::eq(current, field))
                || !std::ptr::eq(row.field, field)
            {
                return Err(stale);
            }
            let Change::Input {
                key,
                value: Some(value),
            } = self.checked_change(0, locale, window, cx)?
            else {
                return Err(locale.label(Msg::BindingUnavailable));
            };
            if key != field.key {
                return Err(stale);
            }
            return draft
                .set_saved_date_parse_input(edit, kind, value)
                .map_err(|msg| {
                    if matches!(kind, saved_date_parse::SavedDateParseInput::Format)
                        && msg == crate::model::SAVED_DATE_WIRE_TOO_LARGE
                        && let Some(focus) = row
                            .literal()
                            .map(|input| input.focus_handle(cx))
                            .or_else(|| row.variable_focus().cloned())
                    {
                        window.focus(&focus, cx);
                        self.reveal_focus(window, cx);
                    }
                    locale.label(msg)
                });
        }
        if let Some(edit) = self
            .edit
            .as_ref()
            .filter(|_| self.entry.request_input_insert())
        {
            let ([row], Some(pin)) = (self.rows.as_slice(), self.saved_field_pin.as_ref()) else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !saved_request_input::editable(draft, self.entry, row.field)
            {
                return Err(stale);
            }
            let change = self.checked_change(0, locale, window, cx)?;
            return draft
                .set_saved_request_input(edit, row.field, change)
                .map_err(|error| {
                    if let Some(literal) = row.literal() {
                        window.focus(&literal.focus_handle(cx), cx);
                    } else {
                        window.focus(&row.focus, cx);
                    }
                    self.reveal_focus(window, cx);
                    locale.label(error)
                });
        }
        let wait_insert = self.entry.wait_v2_insert();
        let browser_form = self.entry.browser_insert();
        let browser_insert = browser_form && !self.editing();
        if browser_form
            && let Some(edit) = &self.edit
            && (draft.binding_target().as_ref() != Some(edit)
                || self
                    .saved_field_pin
                    .as_ref()
                    .is_none_or(|pin| !pin.matches_draft(document_session, draft)))
        {
            return Err(stale);
        }
        let confirm_insert = self.entry.confirm_insert();
        let request_input_insert = self.entry.request_input_insert();
        if self.editing() && self.entry.rename_insert() {
            let ([row], Some(edit), Some(pin)) =
                (self.rows.as_slice(), &self.edit, &self.saved_field_pin)
            else {
                return Err(stale);
            };
            if !pin.matches_draft(document_session, draft)
                || draft.binding_target().as_ref() != Some(edit)
                || !saved_rename::editable(draft, self.entry, row.field)
            {
                return Err(stale);
            }
            let change = self.checked_change(0, locale, window, cx)?;
            let refocus = |window: &mut Window, cx: &mut Context<Studio>| {
                let focus = row
                    .literal()
                    .map(|input| input.focus_handle(cx))
                    .or_else(|| row.variable_focus().cloned())
                    .unwrap_or_else(|| row.focus.clone());
                window.focus(&focus, cx);
                self.reveal_focus(window, cx);
            };
            if let Err(error) = saved_rename::validate_change(draft, self.entry, row.field, &change)
            {
                refocus(window, cx);
                return Err(locale.label(error));
            }
            return draft
                .set_saved_rename_binding(edit, change)
                .map_err(|error| {
                    refocus(window, cx);
                    locale.label(error)
                });
        }
        let set_variable_insert = self.entry.set_variable_text_insert();
        let clipboard_read_insert = self.entry.clipboard_read_insert();
        let clipboard_write_insert = self.entry.clipboard_write_insert();
        let rename_insert = self.entry.rename_insert();
        let pdf_pages_insert = self.entry.pdf_pages_insert();
        let file_collection_insert = self.entry.file_collection_insert();
        let csv_write_insert = self.entry.csv_write_insert();
        let choose_folder_insert = self.entry.choose_folder_insert();
        let choose_file_insert = self.entry.choose_file_insert();
        let file_info_insert = self.entry.file_info_insert();
        let transfer_insert = self.entry.file_transfer_insert();
        let excel_session_insert = self.entry.excel_session_insert();
        let excel_read_insert = self.entry.excel_read_file_insert();
        let excel_create_file_insert = self.entry.excel_create_file_insert();
        let write_text_insert = self.entry.file_write_text_insert();
        let file_list_insert = self.entry.file_list_insert();
        let mkdir_insert = self.entry.file_mkdir_insert();
        let unzip_insert = self.entry.file_unzip_insert();
        let extract_insert = self.entry.extract_json_insert();
        let date_add_insert = self.entry.date_add_insert();
        let date_format_insert = self.entry.date_format_insert();
        let session_insert = self.entry.system_session_insert();
        if (date_add_insert
            || date_format_insert
            || wait_insert
            || confirm_insert
            || request_input_insert
            || set_variable_insert
            || clipboard_read_insert
            || clipboard_write_insert
            || rename_insert
            || pdf_pages_insert
            || file_collection_insert
            || csv_write_insert
            || excel_create_file_insert
            || excel_session_insert
            || excel_read_insert
            || extract_insert
            || write_text_insert
            || session_insert
            || file_info_insert
            || choose_file_insert
            || choose_folder_insert
            || transfer_insert
            || file_list_insert
            || unzip_insert
            || mkdir_insert
            || browser_insert
            || prior_text_picker::read_text(self.entry))
            && self
                .inert_insert_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
        {
            return Err(stale);
        }
        let insert_only = self.entry.factory_insert_only();
        let saved_all = self.saved_all();
        if insert_only
            && !saved_all
            && (self.editing()
                || &target.slot.workflow != draft.document().id()
                || target.slot.revision != draft.document().revision())
        {
            return Err(stale);
        }
        if excel_session_insert {
            return excel_session_insert::prepare(self, draft, target, locale, window, cx);
        }
        for (index, row) in self.rows.iter().enumerate() {
            if excel_read_insert
                && let Some([path, sheet, _, _]) = lensweft_editor::excel_read_file_v1_fields()
                && (std::ptr::eq(path, row.field) || std::ptr::eq(sheet, row.field))
                && let Some(input) = row.literal()
                && input.read(cx).value().trim().is_empty()
            {
                window.focus(&input.focus_handle(cx), cx);
                self.reveal_focus(window, cx);
                return Err(locale.label(if std::ptr::eq(path, row.field) {
                    Msg::PathRequired
                } else {
                    Msg::Source("Enter a worksheet.", "Nhập tên trang tính.")
                }));
            }
            if let Some(reason) = text_literal_refusal(self.entry, row, locale, cx) {
                if let Some(inline) = &self.inline_refusal {
                    inline.record(index, reason);
                }
                self.focus_refused_row(index, window, cx);
                return Err(reason);
            }
        }
        if let Some(edit) = &self.edit
            && self.rows.len() == 1
            && !saved_all
        {
            // Even an omitted optional field can only be a no-op on the
            // exact step and revision from which the form was opened.
            if draft.binding_target().as_ref() != Some(edit) {
                return Err(stale);
            }
            let row = &self.rows[0];
            if let Some(literal) = row.literal()
                && let Some(Node::Action { action, .. }) = draft.selected_node()
                && retains_legacy_file_path(self.entry, row.field, action, literal.read(cx).value())
            {
                return Ok(false);
            }
            let change = if self.entry.typed_pure_form() {
                self.pure_change(row, draft, locale, cx)?
            } else {
                self.checked_change(0, locale, window, cx)?
            };
            if trim_filter
                && !matches!(&change,
                Change::Input { key, value: Some(value) } if key == row.field.key
                    && match value {
                        Input::Text(_) => true,
                        Input::Variable(id) => self
                            .filter_candidate(row.field, draft, id)
                            .is_some(),
                        _ => false,
                    })
            {
                return Err(stale);
            }
            if self
                .destination_filter
                .as_ref()
                .is_some_and(|filter| filter.target == SavedFilterTarget::ReplaceReplacement)
                && !matches!(&change,
                Change::Input { key, value: Some(value) } if key == row.field.key
                    && match value {
                        Input::Text(_) => true,
                        Input::Variable(id) => replacement_choice(row.field, draft.document().variables(), id).is_some(),
                        _ => false,
                    })
            {
                return Err(stale);
            }
            if let Some(direct) = self
                .destination_filter
                .as_ref()
                .map(|filter| filter.target)
                .filter(|target| target.directed_text_identity().is_some())
            {
                let valid = match (direct, &change) {
                    (
                        SavedFilterTarget::ReplaceSource | SavedFilterTarget::ReplaceFind,
                        Change::Input {
                            key,
                            value: Some(Input::Text(_)),
                        },
                    ) => key == row.field.key,
                    (
                        SavedFilterTarget::ReplaceSource | SavedFilterTarget::ReplaceFind,
                        Change::Input {
                            key,
                            value: Some(Input::Variable(id)),
                        },
                    )
                    | (
                        SavedFilterTarget::ReplaceDestination | SavedFilterTarget::TrimDestination,
                        Change::Output {
                            key,
                            value: Some(id),
                        },
                    ) => {
                        key == row.field.key
                            && self.filter_candidate(row.field, draft, id).is_some()
                    }
                    _ => false,
                };
                if !valid {
                    return Err(stale);
                }
            }
            if let Some(filter) = self
                .destination_filter
                .as_ref()
                .filter(|filter| filter.lookup_incumbent.is_some())
            {
                let (key, id) = match (&row.field.role, &change) {
                    (
                        FieldRole::Input,
                        Change::Input {
                            key,
                            value: Some(Input::Variable(id)),
                        },
                    )
                    | (
                        FieldRole::Output,
                        Change::Output {
                            key,
                            value: Some(id),
                        },
                    ) => (key, id),
                    _ => return Err(stale),
                };
                if key != row.field.key
                    || filter
                        .target
                        .lookup_choice(row.field, draft.document().variables(), id)
                        .is_none()
                {
                    return Err(stale);
                }
            }
            if let Change::Input { key, value: None } = &change
                && let Some(Node::Action {
                    action: Action::Catalog(node),
                    ..
                }) = draft.selected_node()
                && !node.bindings().inputs.contains_key(key)
            {
                return Ok(false);
            }
            if self
                .destination_filter
                .as_ref()
                .is_some_and(|filter| filter.target == SavedFilterTarget::CsvReadTable)
                && !matches!(&change, Change::Output { key, value: Some(id) }
                    if key == row.field.key
                        && self.filter_candidate(row.field, draft, id).is_some())
            {
                return Err(stale);
            }
            if self
                .destination_filter
                .as_ref()
                .is_some_and(|filter| matches!(filter.target, SavedFilterTarget::CsvReadOption(_)))
                && let Change::Input {
                    key,
                    value: Some(Input::Variable(id)),
                } = &change
                && (key != row.field.key || self.filter_candidate(row.field, draft, id).is_none())
            {
                return Err(stale);
            }
            if self
                .destination_filter
                .as_ref()
                .is_some_and(|filter| filter.target == SavedFilterTarget::SplitParts)
                && (!saved_split_parts_current(self.entry, draft, row.field)
                    || self
                        .saved_field_pin
                        .as_ref()
                        .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                    || !matches!(&change, Change::Output { key, value: Some(id) }
                        if key == row.field.key
                            && self.filter_candidate(row.field, draft, id).is_some()))
            {
                return Err(stale);
            }
            let replacement_capacity = replacement_field(self.entry)
                .is_some_and(|canonical| std::ptr::eq(canonical, row.field))
                && matches!(&change,
                    Change::Input { key, value: Some(Input::Text(_) | Input::Variable(_)) }
                        if key == row.field.key);
            let sanitize_capacity = (self.entry.id, self.entry.version)
                == ("text.sanitize_filename", 1)
                && matches!(
                    (
                        &row.field.role,
                        row.field.key,
                        &row.field.ty,
                        row.field.required
                    ),
                    (FieldRole::Output, "name", FieldType::Text, true)
                )
                && row.field.choices == lensweft_catalog::Choices::Unspecified
                && self
                    .entry
                    .fields()
                    .any(|field| std::ptr::eq(field, row.field));
            let trim_capacity = self
                .destination_filter
                .as_ref()
                .is_some_and(|filter| filter.target == SavedFilterTarget::TrimDestination);
            let csv_capacity = csv_read_saved_capacity_field(self.entry, row.field);
            let file_result_capacity = saved_file_result_field(self.entry, row.field);
            let split_parts_capacity = saved_split_parts_capacity_field(self.entry, row.field);
            let legacy_path_capacity = saved_legacy_file_path_field(self.entry, row.field)
                && matches!(&change,
                    Change::Input { key, value: Some(Input::FilePath(_) | Input::Variable(_)) }
                        if key == row.field.key);
            if replacement_capacity
                || sanitize_capacity
                || trim_capacity
                || csv_capacity
                || file_result_capacity
                || split_parts_capacity
                || legacy_path_capacity
                || read_text_saved_encoding_field(self.entry, row.field)
                || read_text_destination_field(self.entry, row.field)
            {
                let result = if replacement_capacity {
                    draft.set_replace_binding_with_diagnostic(
                        edit,
                        Binding::Field {
                            action: self.entry.id.into(),
                            version: self.entry.version,
                            change,
                        },
                    )
                } else if sanitize_capacity {
                    let Change::Output {
                        key,
                        value: Some(destination),
                    } = change
                    else {
                        return Err(stale);
                    };
                    if key != row.field.key {
                        return Err(stale);
                    }
                    draft.set_saved_sanitize_name(edit, destination)
                } else if trim_capacity {
                    let Change::Output {
                        value: Some(destination),
                        ..
                    } = change
                    else {
                        return Err(stale);
                    };
                    draft.set_saved_trim_destination(edit, destination)
                } else if csv_capacity {
                    if let Some(visit) = &self.csv_check
                        && let Change::Input {
                            key,
                            value: Some(value),
                        } = &change
                        && key == "path"
                        && let Some(Node::Action {
                            action: Action::Catalog(node),
                            ..
                        }) = draft.selected_node()
                    {
                        let mut bindings = node.bindings().clone();
                        if visit.apply(&self.rows, &mut bindings, draft, document_session, cx) {
                            bindings.inputs.insert(key.clone(), value.clone());
                            let action =
                                Action::catalog(self.entry.id, self.entry.version, bindings)
                                    .map_err(|_| stale)?;
                            let Action::Catalog(node) = action else {
                                return Err(stale);
                            };
                            return draft
                                .set_saved_step(edit, Binding::Catalog(node))
                                .map_err(|msg| locale.label(msg));
                        }
                    }
                    // Keep an already imported empty Text literal when the
                    // exact saved CSV option still shows a blank literal.
                    // The ordinary parser otherwise maps a blank to omission.
                    // A missing, authored nonempty or referenced prior value
                    // keeps its existing clear behavior.
                    let change = if let Change::Input { key, value: None } = &change
                        && key == row.field.key
                        && CsvReadOption::for_field(row.field)
                            .is_some_and(|option| option.presentation(row.field).is_some())
                        && row
                            .literal()
                            .is_some_and(|literal| literal.read(cx).value().is_empty())
                        && let Some(Node::Action {
                            action: action @ Action::Catalog(node),
                            ..
                        }) = draft.selected_node()
                        && (action.id(), action.version()) == ("csv.read", 1)
                        && matches!(node.bindings().inputs.get(key),
                            Some(Input::Text(value)) if value.is_empty())
                    {
                        Change::Input {
                            key: key.clone(),
                            value: Some(Input::Text(String::new())),
                        }
                    } else {
                        change
                    };
                    draft.set_saved_csv_read_capacity_binding(edit, change)
                } else if file_result_capacity || split_parts_capacity {
                    let Change::Output {
                        key,
                        value: Some(destination),
                    } = change
                    else {
                        return Err(stale);
                    };
                    if key != row.field.key {
                        return Err(stale);
                    }
                    if split_parts_capacity {
                        draft.set_saved_split_parts(edit, destination)
                    } else {
                        draft.set_saved_file_result(edit, destination)
                    }
                } else if legacy_path_capacity {
                    let Change::Input {
                        value: Some(path), ..
                    } = change
                    else {
                        return Err(stale);
                    };
                    draft.set_saved_legacy_file_path(edit, path)
                } else {
                    draft.set_saved_read_text_binding(edit, change)
                };
                return result.map_err(|error| match error {
                        lensweft_editor::workflow::DraftEditError::WireTooLarge => {
                            let focus = row
                                .literal()
                                .map(|input| input.focus_handle(cx))
                                .or_else(|| row.variable_focus().cloned())
                                .unwrap_or_else(|| row.focus.clone());
                            window.focus(&focus, cx);
                            self.reveal_focus(window, cx);
                            locale.label(Msg::Source(
                                "This edit would exceed the workflow size limit. Remove some content and try again.",
                                "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                            ))
                        }
                        lensweft_editor::workflow::DraftEditError::Edit(_) => stale,
                    });
            }
            let binding = Binding::Field {
                action: self.entry.id.into(),
                version: self.entry.version,
                change,
            };
            return if replace {
                draft
                    .set_replace_binding(edit, binding)
                    .map_err(|msg| locale.label(msg))
            } else {
                draft.set_binding(edit, binding).map_err(|_| stale)
            };
        }
        let mut bindings = Bindings::default();
        let lookup_guidance = self.lookup_guidance_allowed(draft, target);
        let format_values = (insert_only && (self.entry.id, self.entry.version) == (FORMAT_ID, 1))
            .then(crate::catalog::format_v1_fields)
            .flatten()
            .map(|[_, values, _]| values);
        for (index, row) in self.rows.iter().enumerate() {
            if prior_text_picker::read_text_path(self.entry, row.field)
                && row
                    .selected()
                    .is_some_and(|(path, _)| self.read_text_other_choice(index) == Some(path))
            {
                self.focus_refused_row(index, window, cx);
                return Err(locale.label(Msg::Source(
                    "Choose different data items for the path and the destination.",
                    "Chọn mục dữ liệu khác nhau cho đường dẫn và đích.",
                )));
            }
            if let Some(destination) = self.saved_text_destination(row)
                && row
                    .selected()
                    .is_some_and(|(source, _)| source == destination)
            {
                self.focus_refused_row(index, window, cx);
                return Err(locale.label(prior_text_picker::CHANGED));
            }
            // Only add guidance to the refusal for the first failing field.
            // A compatible but unselected input keeps its choose-variable prompt.
            let change = if self.entry.typed_pure_form() {
                self.pure_change(row, draft, locale, cx)
            } else {
                self.checked_change(index, locale, window, cx)
            }
            .map_err(|error| {
                if lookup_guidance
                    && error == locale.label(Msg::BindingUnavailable)
                    && let Some(guidance) = Self::missing_lookup_input(row, locale)
                {
                    // An absent input renders explanatory text, not a
                    // focus target. Reveal that row without moving focus
                    // away from the real control that requested Apply.
                    self.reveal_row(index);
                    guidance
                } else if error == locale.label(Msg::BindingUnavailable)
                    && !row.has_choices()
                    && format_values.is_some_and(|values| std::ptr::eq(values, row.field))
                {
                    self.reveal_row(index);
                    locale.label(Msg::Source(
                        "Values: add a Record in Data → Workflow input (Esc to close).",
                        "Giá trị: thêm Record trong Dữ liệu → Đầu vào quy trình (Esc để đóng).",
                    ))
                } else {
                    error
                }
            })?;
            match change {
                Change::Input {
                    key,
                    value: Some(value),
                } => {
                    bindings.inputs.insert(key, value);
                }
                Change::Output {
                    key,
                    value: Some(value),
                } => {
                    bindings.outputs.insert(key, value);
                }
                _ => (),
            }
        }
        if let Some(visit) = &self.csv_check {
            visit.apply(&self.rows, &mut bindings, draft, document_session, cx);
        }
        if saved_all {
            return self.apply_saved_all(draft, bindings, document_session, locale, window, cx);
        }
        if clipboard_read_insert {
            let [output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_clipboard_read_insertion(
                    output.field,
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_clipboard_read(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if clipboard_write_insert {
            let [source] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_clipboard_write_insertion(
                    source.field,
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_clipboard_write(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if !self.editing()
            && prior_text_picker::action(self.entry)
            && let Some(Input::Variable(selected)) = bindings.inputs.get("text")
            && draft
                .document()
                .variables()
                .iter()
                .find(|variable| &variable.id == selected)
                .is_none_or(|variable| variable.scope != Scope::Input)
        {
            if self
                .inert_insert_pin
                .as_ref()
                .is_none_or(|pin| !pin.matches_draft(document_session, draft))
            {
                return Err(stale);
            }
            let Some((index, source)) = self
                .rows
                .iter()
                .enumerate()
                .find(|(_, row)| prior_text_picker::source(self.entry, row.field))
            else {
                return Err(stale);
            };
            let eligible = prior_text_picker::outputs(
                draft,
                target,
                self.entry,
                source.field,
                bindings.outputs.get("text"),
            )
            .map_err(|_| stale)?;
            if !eligible.contains(&selected) {
                self.focus_refused_row(index, window, cx);
                return Err(locale.label(prior_text_picker::CHANGED));
            }
        }
        if set_variable_insert {
            let [value, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_set_variable_text_insertion(
                    [value.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_set_variable_text(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if let Some(edit) = &self.edit
            && (self.entry.id, self.entry.version) == ("text.split", 1)
        {
            // Single was handled above. Keep the existing whole transaction
            // and surface the canonical encoder's typed refusal.
            return draft
                .set_saved_split_edit_all(edit, bindings)
                .map_err(|msg| locale.label(msg));
        }
        if choose_folder_insert {
            let [output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: crate::catalog::SYSTEM_CHOOSE_FOLDER_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_choose_folder_insert(output.field, bindings, draft.document().variables())
                .ok_or(stale)?;
            draft
                .insert_choose_folder(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if choose_file_insert {
            let [filter, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: crate::catalog::SYSTEM_CHOOSE_FILE_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_choose_file_insert(
                    [filter.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_choose_file(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if file_info_insert {
            let [path, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: FILE_INFO_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let variables = draft.document().variables();
            let earlier_paths = match bindings.inputs.get(path.field.key) {
                Some(Input::Variable(id))
                    if factory
                        .selected_workflow_input(path.field, variables, id)
                        .is_none() =>
                {
                    draft
                        .editor()
                        .prior_produced_text_sources(
                            lensweft_editor::PriorTextTarget::Insert(&target.slot),
                            FILE_INFO_ID,
                            1,
                            path.field,
                            None,
                        )
                        .map_err(|_| locale.label(Msg::BindingUnavailable))?
                }
                _ => Vec::new(),
            };
            let action = factory
                .prepare_file_info_insert(
                    path.field,
                    output.field,
                    bindings,
                    variables,
                    &earlier_paths,
                )
                .map_err(|error| {
                    locale.label(crate::model::bounded_authoring_error(
                        lensweft_editor::workflow::DraftEditError::Edit(error),
                    ))
                })?;
            draft
                .insert_file_info(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if session_insert {
            let [output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_system_session_insertion(
                    output.field,
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_system_session(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if extract_insert {
            let [value, path, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_extract_json_insertion(
                    [value.field, path.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_extract_json(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if excel_read_insert {
            let [path, sheet, range, table] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let variables = draft.document().variables();
            let earlier_paths = match bindings.inputs.get(path.field.key) {
                Some(Input::Variable(id))
                    if factory
                        .selected_declared_reference(path.field, variables, id)
                        .is_none() =>
                {
                    draft
                        .editor()
                        .prior_produced_text_sources(
                            lensweft_editor::PriorTextTarget::Insert(&target.slot),
                            self.entry.id,
                            self.entry.version,
                            path.field,
                            None,
                        )
                        .map_err(|_| locale.label(Msg::BindingUnavailable))?
                }
                _ => Vec::new(),
            };
            let action = factory
                .prepare_excel_read_file_insertion(
                    [path.field, sheet.field, range.field, table.field],
                    bindings,
                    variables,
                    &earlier_paths,
                )
                .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            draft
                .insert_excel_read_file(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if excel_create_file_insert {
            let [table, path, sheet, collision, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_excel_create_file_insertion(
                    [
                        table.field,
                        path.field,
                        sheet.field,
                        collision.field,
                        output.field,
                    ],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            draft
                .insert_excel_create_file(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if unzip_insert {
            let [source, destination, collision, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let action = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?
            .prepare_file_unzip_insertion(
                [
                    source.field,
                    destination.field,
                    collision.field,
                    output.field,
                ],
                bindings,
                draft.document().variables(),
            )
            .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            draft
                .insert_file_unzip(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if mkdir_insert {
            let [folder, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: crate::catalog::FILE_MKDIR_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_file_mkdir_insertion(
                    [folder.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            draft
                .insert_file_mkdir(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if file_list_insert {
            let [folder, pattern, files] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: FILE_LIST_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_file_list_insertion(
                    [folder.field, pattern.field, files.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            draft
                .insert_file_list(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if write_text_insert {
            let [path, text, collision, encoding, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_file_write_text_insertion(
                    [
                        path.field,
                        text.field,
                        collision.field,
                        encoding.field,
                        output.field,
                    ],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
            draft.insert_action(target, action)?;
            return Ok(true);
        }
        if transfer_insert {
            let [source, destination, collision, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            if bindings.inputs.get(source.field.key) == bindings.inputs.get(destination.field.key) {
                self.focus_refused_row(1, window, cx);
                return Err(locale.label(TRANSFER_DISTINCT_PATHS_REQUIRED));
            }
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_file_transfer_insertion(
                    [
                        source.field,
                        destination.field,
                        collision.field,
                        output.field,
                    ],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_file_transfer(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if csv_write_insert {
            let [table, path, collision, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_csv_write_insertion(
                    [table.field, path.field, collision.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft.insert_action(target, action)?;
            return Ok(true);
        }
        if browser_form {
            let fields = self.rows.iter().map(|row| row.field).collect::<Vec<_>>();
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let local = self
                .rows
                .iter()
                .find_map(Row::active_local)
                .map(|destination| Variable {
                    name: destination.name.read(cx).value().trim().to_owned(),
                    ..destination.declaration.clone()
                });
            let variables = draft.document().variables();
            let with_local;
            let variables = if let Some(local) = &local {
                with_local = [variables, std::slice::from_ref(local)].concat();
                &with_local
            } else {
                variables
            };
            let Some(Action::Catalog(node)) =
                factory.prepare_browser_insertion(&fields, bindings, variables)
            else {
                return Err(locale.label(Msg::Source(
                    "Check the required Browser fields and their supported values.",
                    "Kiểm tra các trường Browser bắt buộc và giá trị được hỗ trợ.",
                )));
            };
            if let Some(edit) = &self.edit {
                return draft
                    .set_saved_step(edit, Binding::Catalog(node))
                    .map_err(|msg| locale.label(msg));
            }
            let action = Action::Catalog(node);
            if let Some(variable) = local {
                draft
                    .insert_action_with_local(target, action, variable)
                    .map_err(|_| stale)?;
            } else {
                draft.insert_action(target, action).map_err(|_| stale)?;
            }
            return Ok(true);
        }
        if wait_insert {
            let [duration] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_wait_milliseconds_insertion([duration.field], bindings)
                .ok_or(stale)?;
            draft.insert_wait_v2(target, action).map_err(|error| {
                if matches!(
                    &error,
                    lensweft_editor::workflow::DraftEditError::WireTooLarge
                ) && let Some(input) = duration.literal()
                {
                    window.focus(&input.focus_handle(cx), cx);
                    self.reveal_focus(window, cx);
                }
                locale.label(crate::model::bounded_authoring_error(error))
            })?;
            return Ok(true);
        }
        if file_collection_insert {
            let [files, destination, collision, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_file_collection_insertion(
                    [
                        files.field,
                        destination.field,
                        collision.field,
                        output.field,
                    ],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| {
                    if let Some(input) = destination.literal() {
                        window.focus(&input.focus_handle(cx), cx);
                        self.reveal_focus(window, cx);
                    }
                    locale.label(FILE_COLLECTION_DESTINATION_REQUIRED)
                })?;
            draft.insert_action(target, action)?;
            return Ok(true);
        }
        if pdf_pages_insert {
            let [path, pages, destination, collision, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_pdf_pages_insertion(
                    [
                        path.field,
                        pages.field,
                        destination.field,
                        collision.field,
                        output.field,
                    ],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| {
                    locale.label(if self.entry.id == crate::catalog::PDF_SPLIT_ID {
                        PDF_SPLIT_PATHS_REQUIRED
                    } else {
                        PDF_DISTINCT_PATHS_REQUIRED
                    })
                })?;
            draft.insert_action(target, action)?;
            return Ok(true);
        }
        if rename_insert {
            let [source, name, collision, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_rename_insertion(
                    [source.field, name.field, collision.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| {
                    let msg = Msg::Source(
                        "Enter a file name of at most 255 bytes, without folders or control characters.",
                        "Nhập tên tệp tối đa 255 byte, không kèm thư mục hoặc ký tự điều khiển.",
                    );
                    if let Some(input) = name.literal() {
                        window.focus(&input.focus_handle(cx), cx);
                        self.reveal_focus(window, cx);
                    }
                    locale.label(msg)
                })?;
            draft.insert_action(target, action)?;
            return Ok(true);
        }
        if request_input_insert {
            let [schema, timeout, values] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_request_input_insertion(
                    [schema.field, timeout.field, values.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_request_input(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if confirm_insert {
            let [message, timeout, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_confirm_insertion(
                    [message.field, timeout.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| {
                    locale.label(Msg::Source(
                        "Use a nonblank message of up to 8,192 bytes or an existing Text workflow input.",
                        "Dùng nội dung không trống dài tối đa 8.192 byte hoặc đầu vào Text hiện có của quy trình.",
                    ))
                })?;
            draft.insert_action(target, action)?;
            return Ok(true);
        }
        if date_add_insert {
            let [value, amount, unit, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            if typed_editors::date_add_literal_range_invalid(
                bindings.inputs.get("value"),
                bindings.inputs.get("amount"),
            ) {
                return Err(locale.label(typed_editors::DATE_ADD_RANGE));
            }
            let factory = present(ActionIdentity {
                id: crate::catalog::DATE_ADD_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_date_add_insertion(
                    [value.field, amount.field, unit.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_date_add(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if date_format_insert {
            let [value, format, locale_option, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_date_format_insertion(
                    [value.field, format.field, locale_option.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_date_format(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if insert_only && (self.entry.id, self.entry.version) == ("date.parse", 1) {
            let [source, format, timezone, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_date_parse_insertion(
                    [source.field, format.field, timezone.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft.insert_action(target, action).map_err(|_| stale)?;
            return Ok(true);
        }
        if insert_only && (self.entry.id, self.entry.version) == ("data.map_columns", 1) {
            let [table, mapping, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_map_columns_insert(
                    [table.field, mapping.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_map_columns(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if insert_only && (self.entry.id, self.entry.version) == (BUSINESS_ID, 1) {
            let [code, message] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: BUSINESS_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_business_insert(
                    [code.field, message.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| {
                    locale.label(Msg::Source(
                        "Check the Business exception code and message bindings.",
                        "Kiểm tra liên kết mã và thông báo ngoại lệ nghiệp vụ.",
                    ))
                })?;
            draft.insert_action(target, action).map_err(|_| stale)?;
            return Ok(true);
        }
        if insert_only && (self.entry.id, self.entry.version) == (FORMAT_ID, 1) {
            let [template, values, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: FORMAT_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_format_insert(
                    [template.field, values.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_format(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if insert_only && (self.entry.id, self.entry.version) == (REGEX_ID, 1) {
            let [source, pattern, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: REGEX_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_regex_insert(
                    [source.field, pattern.field, output.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or(stale)?;
            draft
                .insert_regex(target, action)
                .map_err(|msg| locale.label(msg))?;
            return Ok(true);
        }
        if insert_only && (self.entry.id, self.entry.version) == (NOTIFY_ID, 1) {
            let [title, message] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: NOTIFY_ID,
                version: 1,
            })
            .map_err(|_| stale)?;
            let action = factory
                .prepare_notify_insertion(
                    [title.field, message.field],
                    bindings,
                    draft.document().variables(),
                )
                .ok_or_else(|| {
                    locale.label(Msg::Source(
                        "Check the notification title and message bindings.",
                        "Kiểm tra liên kết tiêu đề và nội dung thông báo.",
                    ))
                })?;
            draft.insert_opaque_system_text(target, action, locale)?;
            return Ok(true);
        }
        if insert_only {
            let [source, output] = self.rows.as_slice() else {
                return Err(stale);
            };
            let factory = present(ActionIdentity {
                id: self.entry.id,
                version: self.entry.version,
            })
            .map_err(|_| stale)?;
            let variables = draft.document().variables();
            let mut pending_local = None;
            let action = match (self.entry.id, self.entry.version) {
                (ENVIRONMENT_ID, 1) => factory
                    .prepare_environment_insertion(
                        [source.field, output.field],
                        bindings,
                        variables,
                    )
                    .ok_or(stale)?,
                ("data.parse_json", 1) => {
                    let Some(Input::Text(literal)) = bindings.inputs.get(source.field.key) else {
                        return Err(stale);
                    };
                    let selected = bindings.outputs.get(output.field.key).ok_or(stale)?;
                    if let Some(local) = output.active_local() {
                        if self
                            .inert_insert_pin
                            .as_ref()
                            .is_none_or(|pin| !pin.matches_draft(document_session, draft))
                            || &local.declaration.id != selected
                            || local.declaration.scope != Scope::Local
                            || local.declaration.ty != Scalar::Json
                            || !portable_json_draft::offers_factory_local_output(
                                output.field,
                                variables,
                            )
                        {
                            return Err(stale);
                        }
                        pending_local = Some(Variable {
                            name: local.name.read(cx).value().trim().to_owned(),
                            ..local.declaration.clone()
                        });
                    }
                    let destination = if let Some(declaration) = &pending_local {
                        declaration
                    } else {
                        factory
                            .selected_writable_destination(output.field, variables, selected)
                            .ok_or(stale)?
                    };
                    portable_json_draft::prepare_factory_literal(
                        &[source.field, output.field],
                        literal,
                        selected,
                        destination,
                    )
                    .map_err(|_| stale)?
                }
                _ => return Err(stale),
            };
            if (self.entry.id, self.entry.version) == ("data.parse_json", 1) {
                if let Err(message) = draft.insert_parse_json(target, action, pending_local) {
                    if let Some(local) = output.active_local() {
                        window.focus(&local.name.focus_handle(cx), cx);
                        self.reveal_focus(window, cx);
                    }
                    return Err(locale.label(message));
                }
            } else {
                draft.insert_opaque_system_text(target, action, locale)?;
            }
            return Ok(true);
        }
        let action =
            Action::catalog(self.entry.id, self.entry.version, bindings).map_err(|_| stale)?;
        if let Some(edit) = &self.edit {
            let Action::Catalog(node) = action else {
                return Err(stale);
            };
            let binding = Binding::Catalog(node);
            return if replace {
                draft
                    .set_replace_binding(edit, binding)
                    .map_err(|msg| locale.label(msg))
            } else {
                draft.set_binding(edit, binding).map_err(|_| stale)
            };
        }
        if let Some(destination) = self.rows.iter().find_map(Row::active_local) {
            let variable = Variable {
                name: destination.name.read(cx).value().trim().to_owned(),
                ..destination.declaration.clone()
            };
            draft
                .insert_action_with_local(target, action, variable)
                .map_err(|error| {
                    use lensweft_editor::workflow::DraftEditError;
                    if error == DraftEditError::Edit(EditError::InvalidVariableName) {
                        window.focus(&destination.name.focus_handle(cx), cx);
                        self.reveal_focus(window, cx);
                        match locale {
                            Locale::En => {
                                "Enter a unique local data item name without control characters."
                            }
                            Locale::Vi => {
                                "Nhập tên mục dữ liệu cục bộ duy nhất và không chứa ký tự điều khiển."
                            }
                        }
                    } else if error == DraftEditError::WireTooLarge
                        && matches!(
                            (self.entry.id, self.entry.version),
                            (
                                "text.replace"
                                    | "text.trim"
                                    | "text.split"
                                    | "text.sanitize_filename",
                                1
                            )
                        )
                    {
                        locale.label(crate::model::bounded_authoring_error(error))
                    } else {
                        stale
                    }
                })?;
        } else if matches!(
            (self.entry.id, self.entry.version),
            (
                "text.replace" | "text.trim" | "text.split" | "text.sanitize_filename",
                1
            )
        ) {
            draft
                .insert_existing_text_destination(target, action)
                .map_err(|msg| locale.label(msg))?;
        } else {
            draft.insert_action(target, action).map_err(|_| stale)?;
        }
        Ok(true)
    }
}

impl Studio {
    pub(super) fn configure_bindings(
        &mut self,
        entry: &'static Entry,
        mode: FormMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.http_get() {
            self.refresh_web_catalog(cx);
        }
        let theme = self.theme();
        if matches!(mode, FormMode::Insert) && (entry.id, entry.version) == ("csv.read", 1) {
            let mut picker = self.picker.iter();
            if picker.any(|p| p.searching() && !p.is_composing(cx)) {
                self.open_read_form(None, window, cx);
            }
            return;
        }
        if matches!(mode, FormMode::Insert) && entry.has_own_form() {
            let mut picker = self.picker.iter();
            if !picker.any(|p| p.searching() && !p.is_composing(cx)) {
                return;
            }
            if entry.has_script_form() {
                self.open_script_form(entry, None, window, cx);
            } else if entry.calculates_value() {
                self.open_formula_form(None, window, cx);
            } else {
                self.open_compose_form(None, window, cx);
            }
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|p| p.searching() && !p.is_composing(cx))
        else {
            return;
        };
        let locale = picker.filter.locale;
        let log_literal;
        let (edit, current) = if !matches!(mode, FormMode::Insert) {
            let Some(Node::Action { action, .. }) = draft.selected_node() else {
                return;
            };
            if (action.id(), action.version()) != (entry.id, entry.version) {
                return;
            }
            let bindings = match action {
                Action::Catalog(node) => node.bindings(),
                Action::Log { message } => {
                    log_literal = Bindings {
                        inputs: [("message".into(), Input::Text(message.clone()))].into(),
                        ..Bindings::default()
                    };
                    &log_literal
                }
            };
            (draft.binding_target(), Some(bindings))
        } else {
            (None, None)
        };
        let batch = matches!(mode, FormMode::Single(_)) && !draft.additional_steps.is_empty();
        let mixed_text_inputs = match mode {
            FormMode::Single(field) if batch && prior_text_picker::operand(entry, field) => {
                shared_field_edit::mixed_text_inputs(draft, entry, field)
            }
            _ => None,
        };
        let Some(fields) = saved_form_fields(entry, mode) else {
            picker.error = Some(locale.label(Msg::BindingUnavailable));
            cx.notify();
            return;
        };
        let request_saved = saved_request_input::selected_field(entry, mode);
        let lookup_filter = match (edit.is_some(), mode) {
            (true, FormMode::Single(field)) => {
                SavedFilterTarget::lookup_for_field(field).and_then(|target| {
                    let bound = target.lookup_bound(entry, draft, field)?;
                    let variables = draft.document().variables();
                    variables
                        .iter()
                        .any(|variable| {
                            variable.id != bound.id && variable.validate_reference(field).is_ok()
                        })
                        .then(|| (field, target, Some(bound.id.clone())))
                })
            }
            _ => None,
        };
        let replacement_filter = if let (Some(_), FormMode::Single(field)) = (&edit, mode)
            && replacement_filter_current(entry, draft, field)
            && draft
                .document()
                .variables()
                .iter()
                .filter(|variable| variable.validate_reference(field).is_ok())
                .take(2)
                .count()
                == 2
        {
            Some((field, SavedFilterTarget::ReplaceReplacement, None))
        } else {
            None
        };
        let directed_text_filter = if let (Some(_), FormMode::Single(field)) = (&edit, mode) {
            let target = match (entry.id, entry.version, &field.role, field.key) {
                ("text.replace", 1, FieldRole::Input, "text") => {
                    Some(SavedFilterTarget::ReplaceSource)
                }
                ("text.replace", 1, FieldRole::Input, "from") => {
                    Some(SavedFilterTarget::ReplaceFind)
                }
                ("text.replace", 1, FieldRole::Output, "text") => {
                    Some(SavedFilterTarget::ReplaceDestination)
                }
                ("text.trim", 1, FieldRole::Output, "text") => {
                    Some(SavedFilterTarget::TrimDestination)
                }
                _ => None,
            };
            target
                .filter(|target| target.directed_text_current(entry, draft, field))
                .filter(|target| {
                    let variables = draft.document().variables();
                    variables
                        .iter()
                        .filter(|variable| {
                            if *target == SavedFilterTarget::TrimDestination {
                                target
                                    .directed_text_choice(field, variables, &variable.id)
                                    .is_some()
                            } else {
                                variable.validate_reference(field).is_ok()
                            }
                        })
                        .chain(prior_text_picker::saved_loop_items(draft, entry, field))
                        .take(2)
                        .count()
                        == 2
                })
                .map(|target| (field, target, None))
        } else {
            None
        };
        let trim_source_filter = if let (Some(_), FormMode::Single(field)) = (&edit, mode)
            && trim_source_filter_current(entry, draft, field)
            && draft
                .document()
                .variables()
                .iter()
                .filter(|variable| variable.validate_reference(field).is_ok())
                .chain(prior_text_picker::saved_loop_items(draft, entry, field))
                .take(2)
                .count()
                == 2
        {
            Some((field, SavedFilterTarget::TrimSource, None))
        } else {
            None
        };
        let csv_read_filter = if let (Some(_), FormMode::Single(field)) = (&edit, mode)
            && saved_csv_read_table_filter_current(entry, draft, field)
        {
            Some((field, SavedFilterTarget::CsvReadTable, None))
        } else {
            None
        };
        let parse_source = if let Some(field) = saved_parse_json_source::field_for_entry(entry) {
            let Some((owner, saved)) = saved_parse_json_source::editable(draft) else {
                return;
            };
            if !std::ptr::eq(owner, entry)
                || !std::ptr::eq(saved.field, field)
                || edit.is_none()
                || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
            {
                return;
            }
            Some(saved)
        } else {
            None
        };
        let csv_option_filter = if let (Some(_), FormMode::Single(field)) = (&edit, mode)
            && let Some(option) = CsvReadOption::for_field(field)
            && option.current(entry, draft, field)
            && matches!(
                current.and_then(|bindings| bindings.inputs.get(field.key)),
                Some(Input::Variable(_))
            ) {
            Some((field, SavedFilterTarget::CsvReadOption(option), None))
        } else {
            None
        };
        let saved_rename = edit.is_some() && entry.rename_insert();
        let saved_field_pin = if edit.is_some() && entry.browser_insert() {
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = request_saved {
            if edit.is_none() || !saved_request_input::editable(draft, entry, field) {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if saved_rename {
            if !matches!(mode, FormMode::Single(field) if saved_rename::editable(draft, entry, field))
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if edit.is_some() && entry.file_list_insert() {
            if !matches!(mode, FormMode::Single(field) if saved_file_list::editable(draft, entry, field))
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if edit.is_some() && entry.file_transfer_insert() {
            if !matches!(mode, FormMode::Single(field) if saved_file_transfer::editable(draft, entry, field))
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if matches!(mode, FormMode::All)
            && saved_file_write_text_path::all_fields(entry).is_some()
        {
            if edit.is_none() || !saved_file_write_text_path::all_current(draft, entry) {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_file_write_text_path::encoding_field_for_entry(entry)
            && matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
        {
            if edit.is_none()
                || saved_file_write_text_path::encoding_state(draft)
                    .is_none_or(|(current, _)| !std::ptr::eq(current, field))
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_file_write_text_path::text_field_for_entry(entry)
            && matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
        {
            if edit.is_none()
                || saved_file_write_text_path::editable_text(draft)
                    .is_none_or(|current| !std::ptr::eq(current, field))
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_file_write_text_path::output_field_for_entry(entry)
            && matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
        {
            if edit.is_none()
                || saved_file_write_text_path::editable_output(draft)
                    .is_none_or(|current| !std::ptr::eq(current, field))
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_file_write_text_path::field_for_entry(entry) {
            if edit.is_none()
                || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
                || saved_file_write_text_path::editable(draft).is_none_or(|(current, canonical)| {
                    !std::ptr::eq(current, entry) || !std::ptr::eq(canonical, field)
                })
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let (Some(_), FormMode::Single(field)) = (&edit, mode)
            && saved_split_parts_current(entry, draft, field)
            && let Some((_, projection)) = saved_split_parts(entry)
            && {
                let variables = draft.document().variables();
                variables
                    .iter()
                    .filter(|variable| {
                        projection
                            .selected_writable_destination(field, variables, &variable.id)
                            .is_some()
                    })
                    .take(2)
                    .count()
                    == 2
            }
        {
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if lookup_filter.is_some()
            || replacement_filter.is_some()
            || directed_text_filter.is_some()
            || trim_source_filter.is_some()
            || csv_read_filter.is_some()
            || csv_option_filter.is_some()
            || parse_source.is_some()
        {
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some((_, field)) =
            crate::saved_date_parse::saved_date_parse_input_field(entry)
        {
            if edit.is_none()
                || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
                || current_saved_date_parse_input(draft, entry)
                    .is_none_or(|current| !std::ptr::eq(current, field))
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if saved_date_parse::saved_date_parse_destination_field(entry).is_some() {
            if edit.is_none() || current_saved_date_parse_destination(draft).is_none() {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_regex_destination::field_for_entry(entry) {
            if edit.is_none()
                || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
                || saved_regex_destination::editable(draft).is_none_or(|(current, output)| {
                    !std::ptr::eq(current, entry) || !std::ptr::eq(output, field)
                })
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(input) = saved_regex_input::InputRow::for_entry(entry) {
            if edit.is_none()
                || input.editable(draft).is_none_or(|(current, field)| {
                    !std::ptr::eq(current, entry)
                        || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
                })
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_format_values::field_for_entry(entry) {
            if edit.is_none()
                || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
                || saved_format_values::editable(draft).is_none()
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if saved_format_template::field_for_entry(entry).is_some() {
            if edit.is_none() || saved_format_template::editable(draft).is_none() {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if saved_format_destination::field_for_entry(entry).is_some() {
            if edit.is_none() || saved_format_destination::editable(draft).is_none() {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_parse_json_destination::field_for_entry(entry) {
            if edit.is_none()
                || saved_parse_json_destination::editable(draft).is_none_or(|(current, output)| {
                    !std::ptr::eq(current, entry) || !std::ptr::eq(output, field)
                })
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_extract_json_destination::field_for_entry(entry) {
            if edit.is_none()
                || saved_extract_json_destination::editable(draft).is_none_or(
                    |(current, output)| {
                        !std::ptr::eq(current, entry) || !std::ptr::eq(output, field)
                    },
                )
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(input) = MapInputRow::for_entry(entry) {
            if edit.is_none()
                || input.editable(draft).is_none_or(|(current, field)| {
                    !std::ptr::eq(current, entry)
                        || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
                })
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_set_variable_destination::literal_for_entry(entry) {
            if edit.is_none()
                || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
                || saved_set_variable_destination::editable_literal(draft).is_none_or(
                    |(current, input, _)| {
                        !std::ptr::eq(current, entry) || !std::ptr::eq(input, field)
                    },
                )
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_set_variable_destination::field_for_entry(entry) {
            if edit.is_none()
                || saved_set_variable_destination::editable(draft).is_none_or(
                    |(current, output)| {
                        !std::ptr::eq(current, entry) || !std::ptr::eq(output, field)
                    },
                )
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(input) = saved_excel_read_destination::SavedInput::for_entry(entry) {
            if edit.is_none() || input.editable(draft).is_none_or(|(current, field)| {
                !std::ptr::eq(current, entry)
                    || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
            }) {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if let Some(field) = saved_excel_read_destination::field_for_entry(entry) {
            if edit.is_none()
                || !matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, field))
                || saved_excel_read_destination::editable(draft).is_none_or(|(current, output)| {
                    !std::ptr::eq(current, entry) || !std::ptr::eq(output, field)
                })
            {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else if saved_map_destination::field_for_entry(entry).is_some() {
            if edit.is_none() || saved_map_destination::current(draft).is_none() {
                return;
            }
            Some(DraftPin::for_draft(&self.document_session, draft))
        } else {
            None
        };
        // Edit All of a listed Action lays out the insertion rows, then seeds them.
        let layout = saved_all::layout(entry, mode);
        let saved_all = edit.is_some() && saved_all::supported(entry);
        let request_fields = (matches!(layout, FormMode::Insert) && entry.request_input_insert())
            .then(crate::catalog::request_input_v2_fields)
            .flatten();
        let request_display_fields = request_fields
            .or_else(|| request_saved.and_then(|_| crate::catalog::request_input_v2_fields()));
        let clipboard_read_field = (matches!(layout, FormMode::Insert)
            && entry.clipboard_read_insert())
        .then(crate::catalog::clipboard_read_v1_field)
        .flatten();
        let clipboard_write_field = (matches!(layout, FormMode::Insert)
            && entry.clipboard_write_insert())
        .then(crate::catalog::clipboard_write_v1_field)
        .flatten();
        let set_variable_fields = (matches!(layout, FormMode::Insert)
            && entry.set_variable_text_insert())
        .then(lensweft_editor::set_variable_text_fields)
        .flatten();
        let wait_insert = matches!(layout, FormMode::Insert) && entry.wait_v2_insert();
        let confirm_fields = if matches!(layout, FormMode::Insert) && entry.confirm_insert() {
            crate::catalog::confirm_v2_fields()
        } else {
            None
        };
        let rename_fields = if matches!(layout, FormMode::Insert) && entry.rename_insert() {
            crate::catalog::rename_v2_fields()
        } else {
            None
        };
        let pdf_fields = if matches!(layout, FormMode::Insert) && entry.pdf_pages_insert() {
            crate::catalog::pdf_pages_v1_fields(entry.id)
        } else {
            None
        };
        let collection_fields =
            if matches!(layout, FormMode::Insert) && entry.file_collection_insert() {
                crate::catalog::file_collection_v1_fields(entry.id)
            } else {
                None
            };
        let choose_folder_field = (matches!(layout, FormMode::Insert)
            && entry.choose_folder_insert())
        .then(crate::catalog::system_choose_folder_authoring_field)
        .flatten();
        let choose_file_fields = (matches!(layout, FormMode::Insert) && entry.choose_file_insert())
            .then(crate::catalog::system_choose_file_authoring_fields)
            .flatten();
        let file_info_fields = (matches!(layout, FormMode::Insert) && entry.file_info_insert())
            .then(crate::catalog::file_info_v1_fields)
            .flatten();
        let transfer_fields = (matches!(layout, FormMode::Insert) && entry.file_transfer_insert())
            .then(|| file_transfer_authoring_fields(entry.id, entry.version))
            .flatten();
        let csv_write_fields = (matches!(layout, FormMode::Insert) && entry.csv_write_insert())
            .then(crate::catalog::csv_write_v1_fields)
            .flatten();
        let excel_session_staged =
            matches!(layout, FormMode::Insert) && entry.excel_session_insert();
        let excel_session_ids = if excel_session_staged {
            match excel_session_insert::choices(entry, draft, &picker.target) {
                Ok(ids) => ids,
                Err(message) => {
                    picker.error = Some(locale.label(message));
                    cx.notify();
                    return;
                }
            }
        } else {
            Vec::new()
        };
        let excel_read_fields = (matches!(layout, FormMode::Insert)
            && entry.excel_read_file_insert())
        .then(lensweft_editor::excel_read_file_v1_fields)
        .flatten();
        let excel_create_fields = (matches!(layout, FormMode::Insert)
            && entry.excel_create_file_insert())
        .then(crate::catalog::excel_create_file_v1_fields)
        .flatten();
        let unzip_fields = (matches!(layout, FormMode::Insert) && entry.file_unzip_insert())
            .then(file_unzip_authoring_fields)
            .flatten();
        let mkdir_fields = (matches!(layout, FormMode::Insert) && entry.file_mkdir_insert())
            .then(file_mkdir_authoring_fields)
            .flatten();
        let file_list_fields = (matches!(layout, FormMode::Insert) && entry.file_list_insert())
            .then(file_list_authoring_fields)
            .flatten();
        let write_text_fields = (matches!(layout, FormMode::Insert)
            && entry.file_write_text_insert())
        .then(crate::catalog::file_write_text_authoring_fields)
        .flatten();
        let extract_fields = (matches!(layout, FormMode::Insert) && entry.extract_json_insert())
            .then(crate::catalog::extract_json_v1_fields)
            .flatten();
        let parse_insert = matches!(layout, FormMode::Insert)
            .then(|| parse_json_insert_fields(entry))
            .flatten();
        let date_add_fields = (matches!(layout, FormMode::Insert) && entry.date_add_insert())
            .then(crate::catalog::date_add_v1_fields)
            .flatten();
        let date_format_fields = (matches!(layout, FormMode::Insert) && entry.date_format_insert())
            .then(crate::catalog::date_format_v1_fields)
            .flatten();
        let session_insert = matches!(layout, FormMode::Insert) && entry.system_session_insert();
        let browser_form = entry.browser_insert();
        let browser_insert = matches!(layout, FormMode::Insert) && browser_form;
        let prior_text_insert =
            matches!(layout, FormMode::Insert) && prior_text_picker::action(entry);
        let inert_insert_pin = (entry.http_get()
            || entry.typed_pure_form()
            || saved_all
            || prior_text_insert
            || prior_text_picker::read_text(entry)
            || date_add_fields.is_some()
            || date_format_fields.is_some()
            || parse_insert.is_some()
            || wait_insert
            || confirm_fields.is_some()
            || request_fields.is_some()
            || set_variable_fields.is_some()
            || clipboard_read_field.is_some()
            || clipboard_write_field.is_some()
            || rename_fields.is_some()
            || pdf_fields.is_some()
            || collection_fields.is_some()
            || csv_write_fields.is_some()
            || excel_create_fields.is_some()
            || excel_session_staged
            || excel_read_fields.is_some()
            || extract_fields.is_some()
            || write_text_fields.is_some()
            || session_insert
            || file_info_fields.is_some()
            || choose_folder_field.is_some()
            || choose_file_fields.is_some()
            || transfer_fields.is_some()
            || file_list_fields.is_some()
            || unzip_fields.is_some()
            || mkdir_fields.is_some()
            || browser_insert)
            .then(|| DraftPin::for_draft(&self.document_session, draft));
        let vars = draft.document().variables();
        if let Some([_, _, _, output]) = transfer_fields
            && !vars
                .iter()
                .any(|variable| variable.validate_reference(output).is_ok())
        {
            picker.error = Some(locale.label(NO_TRANSFER_DESTINATION));
            cx.notify();
            return;
        }
        if let Some([_, output]) = choose_file_fields
            && !vars
                .iter()
                .any(|variable| variable.validate_reference(output).is_ok())
        {
            picker.error = Some(locale.label(NO_TRANSFER_DESTINATION));
            cx.notify();
            return;
        }
        if let Some([_, output]) = file_info_fields
            && !vars
                .iter()
                .any(|variable| variable.validate_reference(output).is_ok())
        {
            picker.error = Some(locale.label(NO_SESSION_DESTINATION));
            cx.notify();
            return;
        }
        if session_insert
            && crate::catalog::system_session_v1_field().is_none_or(|output| {
                !vars
                    .iter()
                    .any(|variable| variable.validate_reference(output).is_ok())
            })
        {
            picker.error = Some(locale.label(NO_SESSION_DESTINATION));
            cx.notify();
            return;
        }
        if let Some([_, _, values]) = request_fields
            && !vars
                .iter()
                .any(|variable| variable.validate_reference(values).is_ok())
        {
            picker.error = Some(locale.label(REQUEST_INPUT_NO_RECORD));
            cx.notify();
            return;
        }
        let folder_product_destination = choose_folder_field
            .or_else(|| mkdir_fields.map(|[_, output]| output))
            .map(|field| (field, NO_WRITABLE_FOLDERPATH_DESTINATION))
            .or_else(|| {
                file_list_fields
                    .map(|[_, _, field]| field)
                    .or_else(|| unzip_fields.map(|[_, _, _, field]| field))
                    .map(|field| (field, Msg::NoList))
            });
        if let Some((output, missing)) = folder_product_destination
            && !present(ActionIdentity {
                id: entry.id,
                version: entry.version,
            })
            .is_ok_and(|factory| factory.has_required_insert_destination(output, vars))
        {
            picker.error = Some(locale.label(missing));
            cx.notify();
            return;
        }
        if let Some([_, _, _, _, output]) = write_text_fields
            && !vars
                .iter()
                .any(|variable| variable.validate_reference(output).is_ok())
        {
            picker.error = Some(locale.label(Msg::Source(
                "No writable FilePath data item",
                "Không có mục dữ liệu FilePath có thể ghi",
            )));
            cx.notify();
            return;
        }
        if let Some([_, _, _, output]) = excel_read_fields
            && !vars
                .iter()
                .any(|variable| variable.validate_reference(output).is_ok())
        {
            picker.error = Some(locale.label(Msg::Source(
                "No writable DataTable destination",
                "Không có mục dữ liệu DataTable đích có thể ghi",
            )));
            cx.notify();
            return;
        }
        let table_export = csv_write_fields
            .map(|[table, _, _, output]| (table, output))
            .or_else(|| excel_create_fields.map(|[table, _, _, _, output]| (table, output)));
        if let Some((table, output)) = table_export {
            let missing = if !vars.iter().any(|v| v.validate_reference(table).is_ok()) {
                Some(Msg::Source(
                    "No DataTable workflow input",
                    "Không có đầu vào quy trình DataTable",
                ))
            } else if !vars.iter().any(|v| v.validate_reference(output).is_ok()) {
                Some(Msg::Source(
                    "No writable FilePath destination",
                    "Không có mục dữ liệu FilePath đích có thể ghi",
                ))
            } else {
                None
            };
            if let Some(missing) = missing {
                picker.error = Some(locale.label(missing));
                cx.notify();
                return;
            }
        }
        let names = name_counts(vars);
        let business_insert = matches!(layout, FormMode::Insert)
            && entry.factory_insert_only()
            && (entry.id, entry.version) == (BUSINESS_ID, 1);
        let date_parse_fields = (matches!(layout, FormMode::Insert)
            && (entry.id, entry.version) == ("date.parse", 1)
            && entry.factory_insert_only())
        .then(crate::catalog::date_parse_v1_fields)
        .flatten();
        let Some(mut rows): Option<Vec<_>> = fields
            .into_iter()
            .map(|f| {
                if saved_set_variable_destination::field_for_entry(entry).is_some() {
                    return saved_set_variable_destination::row(f, draft, cx);
                }
                if saved_set_variable_destination::literal_for_entry(entry).is_some() {
                    let (_, input, value) = saved_set_variable_destination::editable_literal(draft)?;
                    if !std::ptr::eq(input, f) {
                        return None;
                    }
                    let mut row = Row::new(f, &[], &HashMap::new(), None, theme, locale, cx);
                    row.input = Some(LiteralEditor::new_set_variable_text_literal(f, value, theme, locale, cx)?);
                    return Some(row);
                }
                let confirm_timeout =
                    confirm_fields.is_some_and(|[_, timeout, _]| std::ptr::eq(f, timeout));
                let rename_literal = rename_fields.is_some_and(|[_, name, collision, _]| {
                    std::ptr::eq(f, name) || std::ptr::eq(f, collision)
                });
                let pdf_input =
                    pdf_fields.is_some_and(|[path, pages, destination, collision, _]| {
                        [path, pages, destination, collision]
                            .into_iter()
                            .any(|field| std::ptr::eq(f, field))
                    });
                let collection_input =
                    collection_fields.is_some_and(|[files, destination, collision, _]| {
                        [files, destination, collision]
                            .into_iter()
                            .any(|canonical| std::ptr::eq(f, canonical))
                    });
                let extract_literal = extract_fields.is_some_and(|[value, path, _]| {
                    std::ptr::eq(f, value) || std::ptr::eq(f, path)
                });
                let date_add_literal = date_add_fields.is_some_and(|[_, amount, unit, _]| {
                    std::ptr::eq(f, amount) || std::ptr::eq(f, unit)
                });
                let saved_date_format_value = matches!(mode, FormMode::Single(requested) if std::ptr::eq(f, requested))
                    && saved_date_parse::saved_date_parse_input_field(entry)
                        .is_some_and(|(kind, field)| {
                            matches!(kind, saved_date_parse::SavedDateParseInput::DateFormatValue)
                                && std::ptr::eq(f, field)
                        });
                let date_format_literal =
                    date_format_fields.is_some_and(|[value, _, _, _]| std::ptr::eq(f, value));
                let date_format_locale =
                    date_format_fields.is_some_and(|[_, _, locale, _]| std::ptr::eq(f, locale));
                let date_format_input =
                    date_format_fields.is_some_and(|[value, format, locale, _]| {
                        [value, format, locale]
                            .into_iter()
                            .any(|field| std::ptr::eq(f, field))
                    });
                let excel_create_sheet =
                    excel_create_fields.is_some_and(|[_, _, sheet, _, _]| std::ptr::eq(sheet, f));
                // These specific inputs are authored only as literals.
                let request_literal = request_display_fields.is_some_and(|[schema, timeout, _]| {
                    std::ptr::eq(f, schema) || std::ptr::eq(f, timeout)
                });
                let saved_rename_kind = saved_rename
                    .then(|| saved_rename::RowKind::for_field(entry, f))
                    .flatten();
                let transfer_collision =
                    transfer_fields.is_some_and(|[_, _, policy, _]| std::ptr::eq(f, policy));
                let unzip_policy =
                    unzip_fields.is_some_and(|[_, _, policy, _]| std::ptr::eq(f, policy));
                let collision = CollisionChoice::for_field(entry, layout, f);
                let excel_row = ExcelSessionRow::for_field(entry, f);
                let row_vars = if excel_row.is_some_and(|kind| kind != ExcelSessionRow::Table)
                    || (entry.http_get() && matches!(f.key, "host" | "connection" | "timeout"))
                    || saved_rename_kind == Some(saved_rename::RowKind::Name)
                    || transfer_collision
                    || unzip_policy
                    || collision == Some(CollisionChoice::FailIfExists)
                    || request_literal
                    || wait_insert
                    || confirm_timeout
                    || excel_create_sheet
                    || date_add_literal
                    || date_format_literal
                    || saved_date_format_value
                    || extract_literal
                    || rename_literal
                    || pdf_input
                    || collection_input
                    || (browser_form && f.role == FieldRole::Input)
                    || ((entry.id, entry.version) == ("data.parse_json", 1)
                        && entry.factory_insert_only()
                        && f.role == FieldRole::Input)
                {
                    &[]
                } else {
                    vars
                };
                let mut row = Row::new(f, row_vars, &names, current, theme, locale, cx);
                if entry.http_get() {
                    let settings = web::RowSettings {
                        draft,
                        slot: &picker.target.slot,
                        vars,
                        current,
                        entry,
                        theme,
                        locale,
                        can_manage: cfg!(windows),
                    };
                    web::configure(&mut row, settings, &self.web_catalog.entries, cx);
                }
                if browser_form
                    && let lensweft_catalog::Choices::Known(options) = f.choices
                {
                    row.options = options;
                    if let Some(Input::Text(value)) = current.and_then(|saved| saved.inputs.get(f.key)) {
                        row.index = options.iter().position(|choice| choice == value)? + 1;
                    }
                }
                if log_message_field(entry).is_some() {
                    let target = lensweft_editor::PriorTextTarget::Saved {
                        workflow: draft.document().id(),
                        revision: draft.document().revision(),
                        node: draft.selected.as_ref()?,
                    };
                    let earlier = draft.editor().prior_produced_text_sources(
                        target, entry.id, entry.version, f, None,
                    ).ok()?;
                    row.choices.extend(earlier.into_iter().filter_map(|id| {
                        let variable = vars.iter().find(|v| &v.id == id)?;
                        Some((id.clone(), variable_label(variable, &names)))
                    }));
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    if let Some(Input::Variable(id)) = current?.inputs.get(f.key) {
                        row.index = row.choices.iter().position(|(key, _)| key == id)? + 1;
                    }
                }
                if entry.typed_pure_form() {
                    let target = if current.is_some() {
                        lensweft_editor::PriorTextTarget::Saved {workflow:draft.document().id(),revision:draft.document().revision(),node:draft.selected.as_ref()?}
                    } else {lensweft_editor::PriorTextTarget::Insert(&picker.target.slot)};
                    row.configure_pure(draft,target,entry,current,(theme,locale),cx);
                }
                row.offer_computed_paths(draft, &picker.target.slot, entry, current, mode, locale);
                let earlier = if current.is_some() && prior_text_picker::source(entry, f) {
                    prior_text_picker::saved_outputs(draft, entry, f, batch).ok()
                } else if prior_text_insert && prior_text_picker::source(entry, f) {
                    prior_text_picker::outputs(draft, &picker.target, entry, f, None).ok()
                } else {
                    None
                };
                if let Some(earlier) = earlier {
                    row.choices.extend(earlier.into_iter().filter_map(|id| {
                        let declared=vars.iter().find(|variable| &variable.id==id)?;
                        let caption=variable_label(declared,&names);
                        Some((id.clone(),format!("{caption} · {}",locale.label(prior_text_picker::RESULT))))
                    }));
                }
                if current.is_some()
                    && !batch
                    && matches!(mode, FormMode::Single(requested) if std::ptr::eq(f, requested))
                {
                    for item in prior_text_picker::saved_loop_items(draft, entry, f) {
                        let caption = variable_label(item, &names);
                        let origin = locale.label(prior_text_picker::LOOP_ITEM);
                        row.choices.push((item.id.clone(), format!("{caption} · {origin}")));
                        if current.and_then(|bindings| bindings.inputs.get(f.key))
                            == Some(&Input::Variable(item.id.clone()))
                        {
                            row.index = row.options.len() + row.choices.len();
                        }
                    }
                }
                if prior_text_picker::operand(entry, f) && let Some(saved) = current {
                    let primary = saved.inputs.get(f.key);
                    let inputs = mixed_text_inputs.as_deref().unwrap_or(std::slice::from_ref(&primary));
                    let references = inputs.iter().filter_map(|input| match input {
                        Some(Input::Variable(id)) if !row.choices.iter().any(|(choice, _)| choice == id) => Some(id),
                        _ => None,
                    }).collect();
                    for variable in prior_text_picker::saved_incumbents(draft, entry, f, &references, batch) {
                        let caption = variable_label(variable, &names);
                        let origin = if prior_text_picker::loop_item(draft, &variable.id) {
                            prior_text_picker::LOOP_ITEM
                        } else {
                            prior_text_picker::RESULT
                        };
                        row.choices.push((variable.id.clone(), format!("{caption} · {}", locale.label(origin))));
                    }
                }
                if f.role == FieldRole::Output {
                    // A loop writes its own item, so no step may write there.
                    let chosen = row.selected().map(|(id, _)| id.clone());
                    row.choices.retain(|(id, _)| !prior_text_picker::loop_item(draft, id));
                    if let Some(at) =
                        chosen.and_then(|id| row.choices.iter().position(|(c, _)| c == &id))
                    {
                        row.index = row.options.len() + at + 1;
                    }
                }
                row.collision = collision;
                if matches!(
                    excel_row,
                    Some(ExcelSessionRow::ReadSession | ExcelSessionRow::CloseSession)
                ) {
                    row.choices = excel_session_ids
                        .iter()
                        .filter_map(|id| {
                            let variable = vars.iter().find(|variable| &variable.id == id)?;
                            Some((id.clone(), variable_label(variable, &names)))
                        })
                        .collect();
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if excel_row == Some(ExcelSessionRow::CreateLocal) {
                    row.index = 1;
                    row.new_local = Some(NewLocal {
                        declaration: draft.local_variable(
                            draft.document().revision(),
                            "",
                            Scalar::ExcelSession,
                        ),
                        name: cx.new(|cx| TextInput::single_line(theme, "", label(f, locale), cx)),
                        direct_focus: None,
                        previous_existing: None,
                    });
                }
                if transfer_fields.is_some() {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if request_literal {
                    let literal = LiteralEditor::new_request_input_literal(f, theme, locale, cx)?;
                    if request_saved.is_some() {
                        saved_request_input::seed_literal(
                            &literal,
                            f,
                            current.and_then(|bindings| bindings.inputs.get(f.key)),
                            window,
                            cx,
                        )?;
                    }
                    row.input = Some(literal);
                }
                if request_display_fields.is_some_and(|[_, _, values]| std::ptr::eq(f, values)) {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if let Some([source, folder, _, _]) = unzip_fields {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    if std::ptr::eq(f, source) || std::ptr::eq(f, folder) {
                        row.input = LiteralEditor::new_file_unzip_operand(f, theme, locale, cx);
                    }
                }
                if let Some([folder, _]) = mkdir_fields {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    if std::ptr::eq(f, folder) {
                        row.input = LiteralEditor::new_inert_folder_source(f, theme, locale, cx);
                    }
                }
                if choose_file_fields.is_some() || choose_folder_field.is_some() {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if let Some([path, _]) = file_info_fields {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    if std::ptr::eq(path, f) {
                        row.input = Some(LiteralEditor::new_opaque_file_path(
                            f, None, theme, locale, cx,
                        ));
                    }
                }
                if session_insert {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if edit.is_some() && saved_file_transfer::field(entry, f).is_some() {
                    let bindings = current?;
                    row.input = Some(LiteralEditor::new_opaque_file_path(
                        f, bindings.inputs.get(f.key), theme, locale, cx,
                    ));
                    row.choices.retain(|(id, _)| saved_file_transfer::choice_allowed(draft, entry, f, id));
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    row.index = match bindings.inputs.get(f.key) {
                        Some(Input::Variable(incumbent)) => row.choices.iter().position(|(id, _)| id == incumbent).map_or(0, |n| n+1),
                        _ => 0,
                    };
                }
                if let Some(kind) = saved_rename_kind {
                    let bindings = current?;
                    row.choices
                        .retain(|(id, _)| saved_rename::choice_allowed(draft, entry, f, id));
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    if kind == saved_rename::RowKind::Source {
                        row.input = LiteralEditor::new_saved_rename_source(
                            f,
                            bindings.inputs.get(f.key),
                            theme,
                            locale,
                            cx,
                        );
                    }
                    let incumbent = match kind {
                        saved_rename::RowKind::Source => match bindings.inputs.get(f.key) {
                            Some(Input::Variable(id)) => Some(id),
                            _ => None,
                        },
                        saved_rename::RowKind::Result => Some(bindings.outputs.get(f.key)?),
                        saved_rename::RowKind::Name => None,
                    };
                    row.index = incumbent
                        .and_then(|id| row.choices.iter().position(|(choice, _)| choice == id))
                        .map_or(0, |index| index + 1);
                }
                if saved_csv_read_path_field(entry, f) {
                    row.input = Some(LiteralEditor::new_csv_path(
                        f,
                        current.and_then(|bindings| bindings.inputs.get(f.key)),
                        theme,
                        locale,
                        window,
                        cx,
                    ));
                }
                if let Some(option) = CsvReadOption::exact(f)
                    && csv_option_filter.is_none()
                {
                    option.stage(&mut row, current.and_then(|bindings| bindings.inputs.get(f.key)));
                }
                if (matches!(mode, FormMode::All)
                    || matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, f)))
                    && saved_legacy_file_path_field(entry, f)
                    && let Some(bindings) = current
                {
                    // Reuse the opaque FilePath input; a single-line widget would
                    // normalize tabs and newlines before the unchanged validator.
                    row.input = Some(LiteralEditor::new_opaque_file_path(
                        f,
                        bindings.inputs.get(f.key),
                        theme,
                        locale,
                        cx,
                    ));
                }
                if excel_read_fields
                    .is_some_and(|rows| rows.into_iter().any(|field| std::ptr::eq(field, f)))
                {
                    let workbook_path = prior_text_picker::excel_read_path(entry, f);
                    for (id, label) in &mut row.choices {
                        if let Some(variable) = vars.iter().find(|variable| &variable.id == id)
                            && (!workbook_path || variable.validate_reference(f).is_ok())
                        {
                            *label = saved_parse_json_destination::caption(variable);
                        }
                    }
                }
                let excel_input = saved_excel_read_destination::SavedInput::for_entry(entry)
                    .filter(|input| {
                        input
                            .canonical()
                            .is_some_and(|field| std::ptr::eq(field, f))
                    });
                if let Some(input) = excel_input {
                    for (id, label) in &mut row.choices {
                        if let Some(eligible) = input.workflow_input(f, vars, id) {
                            *label = saved_parse_json_destination::caption(eligible);
                        }
                    }
                }
                if saved_excel_read_destination::field_for_entry(entry)
                    .is_some_and(|field| std::ptr::eq(f, field))
                {
                    for (id, label) in &mut row.choices {
                        if let Some(variable) =
                            saved_excel_read_destination::writable_destination(f, vars, id)
                        {
                            *label = saved_parse_json_destination::caption(variable);
                        }
                    }
                }
                if clipboard_read_field.is_some_and(|field| std::ptr::eq(f, field))
                    || clipboard_write_field.is_some_and(|field| std::ptr::eq(f, field))
                {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if let Some([input, output]) = set_variable_fields {
                    if std::ptr::eq(f, input) {
                        row.input = Some(LiteralEditor::new_set_variable_text_literal(
                            f, "", theme, locale, cx,
                        )?);
                    } else if std::ptr::eq(f, output) {
                        row.choices = vars
                            .iter()
                            .filter(|variable| {
                                variable
                                    .validate_set_variable_text_destination(output)
                                    .is_ok()
                            })
                            .map(|variable| (variable.id.clone(), variable_label(variable, &names)))
                            .collect();
                        ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    }
                }
                if date_add_literal {
                    row.input = Some(LiteralEditor::new_date_add_insert(f, theme, locale, cx)?);
                }
                if saved_date_format_value {
                    row.input = Some(LiteralEditor::new_saved_date_format_value(
                        f,
                        current.and_then(|bindings| bindings.inputs.get(f.key)),
                        theme,
                        locale,
                        cx,
                    )?);
                }
                if date_format_input {
                    row.input = Some(LiteralEditor::new_date_format_insert(f, theme, locale, cx)?);
                }
                if date_format_fields.is_some() {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if let Some([folder, ..]) = file_list_fields {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    if std::ptr::eq(f, folder) {
                        row.input = LiteralEditor::new_inert_folder_source(f, theme, locale, cx);
                    }
                }
                if let Some([value, _, _, output]) = date_add_fields
                    && (std::ptr::eq(f, value) || std::ptr::eq(f, output))
                {
                    if std::ptr::eq(f, value) {
                        row.choices = vars
                            .iter()
                            .filter(|variable| variable.validate_reference(f).is_ok())
                            .map(|variable| (variable.id.clone(), variable_label(variable, &names)))
                            .collect();
                    }
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                    row.date_destination_scopes = Some(
                        vars.iter()
                            .filter_map(|variable| {
                                binding_relationship(variable, f, locale)
                                    .map(|scope| (variable.id.clone(), scope))
                            })
                            .collect(),
                    );
                }
                if let Some(saved) = &parse_source
                    && std::ptr::eq(saved.field, f)
                {
                    row.input = None; // saved reference-only, never literal or inline Local
                    row.choices.retain_mut(|(id, caption)| {
                        let Some(variable) = saved_parse_json_source::candidate(f, vars, id) else {
                            return false;
                        };
                        *caption = saved_parse_json_destination::caption(variable);
                        true
                    });
                    row.index = row
                        .choices
                        .iter()
                        .position(|(id, _)| *id == saved.input.id)
                        .map_or(0, |index| index + 1);
                }
                if csv_read_filter.is_some()
                    && let Some(factory) = csv_read_table_presentation(f)
                {
                    for (id, caption) in &mut row.choices {
                        if let Some(declaration) =
                            factory.selected_writable_destination(f, vars, id)
                        {
                            *caption = saved_parse_json_destination::caption(declaration);
                        }
                    }
                }
                if let Some((_, SavedFilterTarget::CsvReadOption(option), _)) = &csv_option_filter
                    && let Some(factory) = option.presentation(f)
                {
                    for (id, caption) in &mut row.choices {
                        if let Some(declaration) = factory.selected_declared_reference(f, vars, id)
                        {
                            *caption = saved_parse_json_destination::caption(declaration);
                        }
                    }
                }
                if saved_regex_destination::field_for_entry(entry)
                    .is_some_and(|output| std::ptr::eq(output, f))
                {
                    for (id, caption) in &mut row.choices {
                        if let Some(destination) =
                            saved_regex_destination::writable_destination(f, vars, id)
                        {
                            *caption = saved_parse_json_destination::caption(destination);
                        }
                    }
                }
                let saved_write_path = saved_file_write_text_path::field_for_entry(entry)
                    .is_some_and(|path| std::ptr::eq(f, path));
                if saved_write_path {
                    row.input = LiteralEditor::new_saved_file_write_text_path(
                        f,
                        current.and_then(|bindings| bindings.inputs.get(f.key)),
                        theme,
                        locale,
                        cx,
                    );
                }
                // This changes only captions of existing saved Date output choices.
                if matches!(mode, FormMode::Single(requested) if std::ptr::eq(f, requested))
                    && saved_date_parse::saved_date_parse_destination_field(entry)
                        .is_some_and(|canonical| std::ptr::eq(f, canonical))
                {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if matches!(mode, FormMode::Single(requested) if std::ptr::eq(f, requested))
                    && saved_regex_input::field_for_entry(entry)
                        .is_some_and(|canonical| std::ptr::eq(f, canonical))
                {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if extract_fields.is_some_and(|[value, _, _]| std::ptr::eq(f, value)) {
                    row.input = LiteralEditor::new_extract_json(f, theme, locale, cx);
                }
                if saved_map_destination::input_field_for_entry(entry)
                    .is_some_and(|source| std::ptr::eq(source, f))
                {
                    for (id, label) in &mut row.choices {
                        if let Some(variable) = saved_map_destination::workflow_input(f, vars, id) {
                            *label = saved_parse_json_destination::caption(variable);
                        }
                    }
                }
                if saved_parse_json_destination::field_for_entry(entry)
                    .is_some_and(|output| std::ptr::eq(output, f))
                {
                    for (id, label) in &mut row.choices {
                        if let Some(variable) =
                            saved_parse_json_destination::writable_destination(f, vars, id)
                        {
                            *label = saved_parse_json_destination::caption(variable);
                        }
                    }
                }
                if saved_format_values::field_for_entry(entry)
                    .is_some_and(|values| std::ptr::eq(values, f))
                {
                    for (id, label) in &mut row.choices {
                        if let Some(variable) = vars.iter().find(|variable| &variable.id == id) {
                            *label = saved_parse_json_destination::caption(variable);
                        }
                    }
                }
                if saved_extract_json_destination::field_for_entry(entry)
                    .is_some_and(|output| std::ptr::eq(output, f))
                    || extract_fields.is_some_and(|[_, _, output]| std::ptr::eq(output, f))
                {
                    for (id, caption) in &mut row.choices {
                        if let Some(variable) = vars.iter().find(|variable| &variable.id == id) {
                            *caption = saved_parse_json_destination::caption(variable);
                        }
                    }
                }
                if wait_insert {
                    row.input = Some(LiteralEditor::new_insert_wait_milliseconds(
                        f, theme, locale, cx,
                    )?);
                } else if confirm_timeout {
                    row.input = Some(LiteralEditor::new_confirm_timeout(f, theme, locale, cx));
                } else if rename_fields.is_some_and(|[_, name, _, _]| std::ptr::eq(f, name)) {
                    row.input = Some(LiteralEditor::new_rename_basename(f, theme, locale, cx));
                }
                if let Some([path, pages, destination, _, _]) = pdf_fields {
                    if std::ptr::eq(f, pages) {
                        row.input = Some(LiteralEditor::new_pdf_pages(f, theme, locale, cx));
                    } else if std::ptr::eq(f, path) || std::ptr::eq(f, destination) {
                        row.input = Some(LiteralEditor::new_pdf_path(f, theme, locale, cx));
                    }
                }
                if let Some([files, destination, _, _]) = collection_fields {
                    if std::ptr::eq(f, files) {
                        row.input = Some(LiteralEditor::new_file_collection_paths(
                            f,
                            entry.id == crate::catalog::PDF_MERGE_ID,
                            theme,
                            locale,
                            cx,
                        ));
                    } else if std::ptr::eq(f, destination) {
                        row.input = Some(LiteralEditor::new_file_collection_destination(
                            f, theme, locale, cx,
                        ));
                    }
                }
                if rename_output_field(f) {
                    row.lookup_destination_scopes = Some(
                        vars.iter()
                            .filter_map(|variable| {
                                binding_relationship(variable, f, locale)
                                    .map(|scope| (variable.id.clone(), scope))
                            })
                            .collect(),
                    );
                }
                if lookup_record_destination_field(entry, mode, f) {
                    row.lookup_destination_scopes = Some(
                        vars.iter()
                            .filter_map(|variable| {
                                binding_relationship(variable, f, locale)
                                    .map(|scope| (variable.id.clone(), scope))
                            })
                            .collect(),
                    );
                }
                let business_message =
                    business_insert && f.role == FieldRole::Input && f.key == "message";
                let date_parse_timezone =
                    date_parse_fields.is_some_and(|[_, _, timezone, _]| std::ptr::eq(f, timezone));
                let date_parse_text = date_parse_fields.is_some_and(|[source, format, _, _]| {
                    std::ptr::eq(f, source) || std::ptr::eq(f, format) || date_parse_timezone
                });
                let excel_insert_input =
                    excel_read_fields.is_some_and(|[path, sheet, range, _]| {
                        [path, sheet, range]
                            .into_iter()
                            .any(|field| std::ptr::eq(field, f))
                    });
                let excel_insert_range =
                    excel_read_fields.is_some_and(|[_, _, range, _]| std::ptr::eq(range, f));
                let excel_optional = matches!(
                    excel_input,
                    Some(saved_excel_read_destination::SavedInput::Range)
                );
                let saved_list_field = edit.is_some() && saved_file_list::field(entry, f).is_some();
                let saved_list_folder = saved_list_field && f.key == "folder";
                let saved_list_pattern = saved_list_field && f.key == "pattern";
                if saved_list_folder {
                    row.input = LiteralEditor::new_saved_list_folder_source(
                        f, current.and_then(|bindings| bindings.inputs.get(f.key)), theme, locale, cx,
                    );
                }
                let file_list_pattern = saved_list_pattern ||
                    file_list_fields.is_some_and(|[_, pattern, _]| std::ptr::eq(f, pattern));
                if saved_list_field {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                let choose_file_filter =
                    choose_file_fields.is_some_and(|[filter, _]| std::ptr::eq(filter, f));
                let allow_unset = file_list_pattern
                    || business_message
                    || choose_file_filter
                    || date_parse_timezone
                    || date_format_locale
                    || excel_optional
                    || excel_insert_range;
                let file_write_opaque = write_text_fields.is_some_and(|[path, text, _, _, _]| {
                    if std::ptr::eq(path, f) {
                        row.input = LiteralEditor::new_saved_file_write_text_path(
                            f, None, theme, locale, cx,
                        );
                        true
                    } else {
                        std::ptr::eq(text, f)
                    }
                });
                if file_write_opaque && let Some(input) = &row.input {
                    input
                        .entity()
                        .update(cx, |input, _| input.enable_logical_line_navigation());
                }
                let csv_write_path =
                    csv_write_fields.is_some_and(|[_, path, _, _]| std::ptr::eq(f, path));
                let excel_create_path =
                    excel_create_fields.is_some_and(|[_, path, _, _, _]| std::ptr::eq(path, f));
                if (uses_text_mode_drafts(entry, layout, f)
                    || choose_file_filter
                    || business_insert
                    || date_parse_text
                    || file_list_pattern
                    || saved_list_folder
                    || (date_format_input && !date_format_literal)
                    || csv_write_path
                    || file_write_opaque
                    || excel_create_path
                    || excel_input.is_some()
                    || excel_insert_input
                    || saved_write_path
                    || (edit.is_some() && saved_file_transfer::field(entry, f).is_some())
                    || saved_rename_kind == Some(saved_rename::RowKind::Source))
                    && row.input.is_some()
                    && (allow_unset || !row.choices.is_empty() || mixed_text_inputs.is_some())
                {
                    let prior = current.and_then(|bindings| bindings.inputs.get(f.key));
                    let variable_id = match prior {
                        Some(Input::Variable(id)) => Some(id.clone()),
                        _ => None,
                    };
                    row.text_modes = Some(TextModeDraft {
                        mode: if allow_unset
                            && (prior.is_none() || (!saved_list_pattern && !excel_optional))
                        {
                            TextMode::Unset
                        } else if variable_id.is_some() {
                            TextMode::Variable
                        } else {
                            TextMode::Value
                        },
                        allow_unset,
                        // Mixed references start without a common selection.
                        // Changing to Value can then stage an explicit empty string.
                        variable_id: variable_id.filter(|_| mixed_text_inputs.is_none()),
                        variable_focus: cx.focus_handle().tab_stop(true),
                        clear_focus: excel_optional.then(|| cx.focus_handle()),
                    });
                }
                if current.is_some()
                    && matches!(mode, FormMode::Single(requested) if std::ptr::eq(f, requested))
                    && (saved_opaque_text_uses_logical_lines(entry, f)
                        || trim_source_filter_current(entry, draft, f))
                    && let Some(input) = &row.input
                {
                    input
                        .entity()
                        .update(cx, |input, _| input.enable_logical_line_navigation());
                }
                if matches!(mode, FormMode::Insert)
                    && !excel_session_staged
                    && write_text_fields.is_none()
                    && transfer_fields.is_none()
                    && request_fields.is_none()
                    && file_list_fields.is_none()
                    && unzip_fields.is_none()
                    && mkdir_fields.is_none()
                    && choose_folder_field.is_none()
                    && let Some(ty) = local_destination(entry, f, vars)
                {
                    row.new_local = Some(NewLocal {
                        declaration: draft.local_variable(draft.document().revision(), "", ty),
                        name: cx.new(|cx| {
                            TextInput::single_line(
                                theme,
                                "",
                                match locale {
                                    Locale::En => "Local data item name",
                                    Locale::Vi => "Tên mục dữ liệu cục bộ",
                                },
                                cx,
                            )
                        }),
                        direct_focus: prior_text_insert.then(|| cx.focus_handle()),
                        previous_existing: None,
                    });
                }
                if browser_form && matches!(f.role, FieldRole::VariableInput | FieldRole::Output) {
                    ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
                }
                if saved_all {
                    saved_all::seed(&mut row, current?, vars, window, cx);
                }
                Some(row)
            })
            .collect()
        else {
            return;
        };
        if rows.is_empty() {
            return;
        }
        let loses_text_reference = current.is_some_and(|saved| {
            rows.iter()
                .filter(|row| {
                    prior_text_picker::operand(entry, row.field)
                        || prior_text_picker::read_text_path(entry, row.field)
                        || (!batch && prior_text_picker::exists_or_info_path(entry, row.field))
                })
                .filter(|row| mixed_text_inputs.is_none() || row.text_modes.is_none())
                .any(|row| {
                    matches!(saved.inputs.get(row.field.key), Some(Input::Variable(id))
                        if row.selected().is_none_or(|(selected, _)| selected != id))
                })
        });
        if loses_text_reference
            || (saved_all
                && !current.is_some_and(|saved| saved_all::holds(&rows, saved, locale, cx)))
        {
            picker.error = Some(locale.label(Msg::BindingUnavailable));
            cx.notify();
            return;
        }
        // Saved Single only: keep these required destinations bound while cycling
        // between existing choices. Insert and Edit All retain their semantics.
        let wraps_required_output = matches!(mode, FormMode::Single(field)
        if edit.is_some()
            && field.required
            && field.choices == lensweft_catalog::Choices::Unspecified
            && entry.fields().any(|canonical| std::ptr::eq(canonical, field))
            && matches!(
                (entry.id, entry.version, &field.role, field.key, &field.ty),
                ("text.replace", 1, FieldRole::Output, "text", FieldType::Text)
                    | ("text.sanitize_filename", 1, FieldRole::Output, "name", FieldType::Text)
                    | ("csv.read", 1, FieldRole::Output, "table", FieldType::DataTable)
            ))
            || matches!(mode, FormMode::Single(field) if saved_rename
                && saved_rename::RowKind::for_field(entry, field) == Some(saved_rename::RowKind::Result))
            || request_saved.is_some_and(|field| field.role == FieldRole::Output);
        let destination_filter = lookup_filter
            .or(replacement_filter)
            .or(directed_text_filter)
            .or(trim_source_filter)
            .or(csv_read_filter)
            .or(csv_option_filter)
            .or_else(|| parse_source.as_ref().map(|saved| (saved.field, SavedFilterTarget::ParseSource, None)))
            .or_else(|| {
                SavedFilterTarget::field_for_entry(entry).map(|(field, target)| (field, target, None))
            })
            .filter(|(field, _, _)| {
                matches!(mode, FormMode::Single(requested) if std::ptr::eq(requested, *field))
            })
            .zip(saved_field_pin.as_ref())
            .and_then(|((field, target, lookup_incumbent), _)| match rows.as_slice() {
                [row]
                    if std::ptr::eq(row.field, field)
                        && row.choices.len() > 1
                        && (lookup_incumbent.is_none()
                            || (row.input.is_none()
                                && row.text_modes.is_none()
                                && row.new_local.is_none())) =>
                {
                    // Keep existing query-paint scopes. The exact saved Excel
                    // Table search also needs its own painted query generation.
                    let guarded_saved_destination = target == SavedFilterTarget::Destination
                        && searchable_saved_destination_field(entry)
                            .is_some_and(|canonical| std::ptr::eq(canonical, field));
                    let saved_map_mapping = target == SavedFilterTarget::MapWorkflowInput
                        && matches!(MapInputRow::for_entry(entry), Some(MapInputRow::Mapping));
                    let has_earlier_outputs = prior_text_picker::source(entry, field)
                        && vars.iter().any(|variable| {
                            variable.scope == Scope::Output
                                && row.choices.iter().any(|(id, _)| id == &variable.id)
                        });
                    let mut filter = DestinationFilter::new(
                        target,
                        lookup_incumbent,
                        guarded_saved_destination
                            || matches!(
                                target,
                                SavedFilterTarget::ParseSource
                                    | SavedFilterTarget::RegexSource
                                    | SavedFilterTarget::RegexPattern
                                    | SavedFilterTarget::RegexDestination
                                    | SavedFilterTarget::SplitParts
                                    | SavedFilterTarget::TrimSource
                                    | SavedFilterTarget::TrimDestination
                                    | SavedFilterTarget::ReplaceFind
                                    | SavedFilterTarget::ReplaceReplacement
                                    | SavedFilterTarget::FormatValues
                                    | SavedFilterTarget::MapDestination
                                    | SavedFilterTarget::CsvReadTable
                                    | SavedFilterTarget::ExcelReadTable
                                    | SavedFilterTarget::ExcelReadWorksheet
                            )
                            || saved_map_mapping,
                        has_earlier_outputs,
                        (theme, locale),
                        row.choices.len(),
                        cx,
                    );
                    if target == SavedFilterTarget::MapDestination {
                        filter.map_output_aliases = saved_map_destination::disambiguated_output_labels(
                            entry,
                            row.field,
                            &row.choices,
                            vars,
                        );
                    }
                    if target == SavedFilterTarget::ParseSource {
                        let saved = parse_source.as_ref()?;
                        filter.parse_source_ids = Some(Box::new((saved.input.id.clone(), saved.output.id.clone())));
                    }
                    Some(filter)
                }
                _ => None,
            });
        // Both saved editing modes are launched by a rendered Properties control.
        let single_properties_caller = if matches!(mode, FormMode::Single(_) | FormMode::All)
            && picker.restore_panel == Some(Panel::Properties)
        {
            edit.clone().map(|target| {
                Rc::new(SinglePropertiesCaller {
                    pin: DraftPin::for_draft(&self.document_session, draft),
                    target,
                })
            })
        } else {
            None
        };
        let inline_refusal = inline_configuration_refusal::InlineRefusal::for_form(
            entry,
            mode,
            &rows,
            &self.document_session,
            draft,
            picker,
            cx,
        );
        let parse_syntax_watch = parse_insert
            .and_then(|_| parse_json_insert_literal(entry, &rows))
            .map(|input| {
                cx.observe(input, |studio, changed, cx| {
                    if let Some(Picker {
                        phase: Phase::Bindings(form),
                        ..
                    }) = &studio.picker
                        && form.insertion_rows()
                        && parse_json_insert_literal(form.entry, &form.rows)
                            .is_some_and(|input| input == &changed)
                    {
                        cx.notify();
                    }
                })
            });
        let saved_local = match (&edit, mode, rows.as_slice()) {
            (Some(edit), FormMode::Single(field), [row])
                if std::ptr::eq(field, row.field)
                    && picker.restore_panel == Some(Panel::Properties) =>
            {
                saved_local_ui::SavedLocal::new(
                    entry,
                    field,
                    edit,
                    draft,
                    &self.document_session,
                    (theme, locale),
                    cx,
                )
            }
            _ => None,
        };
        let wait_display_units =
            wait_duration_units::Visit::new(entry, mode, &rows, cx).map(Box::new);
        let can_reuse_wait = !batch && browser_target::supports_wait_target_reuse(entry);
        for target in rows
            .iter_mut()
            .filter_map(|row| row.browser_target.as_mut())
        {
            if can_reuse_wait {
                target.enable_wait_reuse(edit.is_none().then(|| picker.target.slot.clone()), cx);
            }
            if matches!(mode, FormMode::All) {
                target.summarize_scope();
            }
        }
        let form = BindingForm {
            batch: None,
            entry,
            edit,
            saved_field_pin,
            single_properties_caller,
            inert_insert_pin: inert_insert_pin.map(Box::new),
            _parse_syntax_watch: parse_syntax_watch,
            _browser_duration_watches: rows
                .iter()
                .filter_map(Row::active_literal)
                .filter_map(|literal| literal.watch_browser_duration(cx))
                .collect(),
            saved_values: saved_values::SavedValues::new(
                mode,
                &rows,
                wait_display_units.is_some(),
                cx,
            ),
            wait_display_units,
            format_record_review: (matches!(mode, FormMode::Insert)
                && (entry.id, entry.version) == (FORMAT_ID, 1))
                .then(|| cx.focus_handle().tab_stop(true)),
            wraps_required_output,
            destination_filter: destination_filter.map(Box::new),
            path_browse: path_browse::PathBrowse::new(entry, &rows, cx),
            csv_check: csv_check::Visit::new(entry, &rows, cx),
            rows,
            inline_refusal,
            scroll: ScrollHandle::new(),
            reveal_control: Rc::default(),
            saved_local,
            inline: None,
        };
        if form.controls(cx).is_empty() {
            // Keep search focused when there is no usable form. Use the same
            // canonical field order as Apply when naming the first missing input.
            let advice = if form.lookup_guidance_allowed(draft, &picker.target) {
                form.rows
                    .iter()
                    .find_map(|row| BindingForm::missing_lookup_input(row, locale))
            } else {
                None
            };
            picker.error = Some(advice.unwrap_or_else(|| locale.label(Msg::BindingUnavailable)));
            cx.notify();
            return;
        }
        picker.phase = Phase::Bindings(Box::new(form));
        window.focus(&picker.phase.focus_handle(cx), cx);
        cx.notify();
    }

    fn stage_filtered_destination(
        &mut self,
        selected: &Id,
        painted: &FocusHandle,
        query_paint: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.as_ref().is_some_and(|picker| {
            matches!(&picker.phase, Phase::Bindings(form)
            if form.saved_local.as_ref().is_some_and(|local| local.active))
        }) {
            return;
        }

        if self.file_busy || !painted.is_rendered(window) {
            return;
        }
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &self.picker
        else {
            return;
        };
        if !form.destination_filter_current(self) || form.composing(cx) {
            return;
        }
        let (Some(filter), [row]) = (&form.destination_filter, form.rows.as_slice()) else {
            return;
        };
        if filter.guarded_query_paint.is_some()
            && (query_paint.is_none() || query_paint != filter.current_query_paint(cx))
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if !filter.visible_for(row) {
            return;
        }
        let staged_text = filter.target.stages_text_reference();
        let Some(index) = filter.visible_indices(row, cx).into_iter().find(|&index| {
            &row.choices[index].0 == selected
                && &filter.result_focus[index] == painted
                && form.filter_candidate(row.field, draft, selected).is_some()
        }) else {
            return;
        };
        let Some(Picker {
            phase: Phase::Bindings(form),
            error,
            ..
        }) = &mut self.picker
        else {
            return;
        };
        let row = &mut form.rows[0];
        if staged_text {
            let Some(mode) = row
                .text_modes
                .as_mut()
                .filter(|mode| mode.mode == TextMode::Variable)
            else {
                return;
            };
            mode.variable_id = Some(selected.clone());
        } else {
            row.index = index + 1;
        }
        *error = None;
        window.focus(painted, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    fn cycle_binding_choice(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stage_binding_choice(index, painted, BindingChoiceIntent::Cycle, window, cx);
    }

    fn stage_binding_choice(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        intent: BindingChoiceIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let requested_mode = match intent {
            BindingChoiceIntent::TextMode(mode) => Some(mode),
            _ => None,
        };
        let requested_local = match intent {
            BindingChoiceIntent::LocalDestination(local) => Some(local),
            _ => None,
        };
        if let Some(want_local) = requested_local
            && (self.file_busy || !window.is_window_active() || !painted.is_rendered(window)
                || !self.picker.as_ref().is_some_and(|picker| {
                    matches!(&picker.phase, Phase::Bindings(form)
                        if form.direct_local_output_current(self, index) && !form.composing(cx)
                            && form.rows.get(index).is_some_and(|row| {
                                row.active_local().is_none() == want_local
                                    && (want_local || !row.choices.is_empty())
                                    && (row.focus == *painted || row.new_local.as_ref().and_then(|l| l.direct_focus.as_ref()) == Some(painted))
                                    && row.focus.is_rendered(window)
                            }))
                }))
        {
            return;
        }
        if requested_mode.is_some()
            && (self.file_busy
                || !window.is_window_active()
                || !painted.is_rendered(window)
                || !painted.is_focused(window)
                || !self.picker.as_ref().is_some_and(|picker| {
                    matches!(&picker.phase, Phase::Bindings(form)
                        if form.direct_text_mode_current(self, index)
                            && !form.composing(cx)
                            && form.rows.get(index).is_some_and(|row| row.focus == *painted))
                }))
        {
            return;
        }
        if self.picker.as_ref().is_some_and(|picker| {
            matches!(&picker.phase, Phase::Bindings(form) if
                form.destination_filter.is_some() &&
                (self.file_busy || !form.destination_filter_current(self)))
        }) {
            return;
        }
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        if form.saved_local.as_ref().is_some_and(|local| local.active) {
            return;
        }
        if form.saved_field_pin.as_ref().is_some_and(|pin| {
            !painted.is_rendered(window)
                || self.document.editable().is_none_or(|draft| {
                    !pin.matches_draft(&self.document_session, draft)
                        || draft.binding_target().as_ref() != form.edit.as_ref()
                })
        }) {
            return;
        }
        let transfer_insert = form.entry.file_transfer_insert() && !form.editing();
        let file_list_insert = form.entry.file_list_insert() && !form.editing();
        let choose_folder_insert = form.entry.choose_folder_insert() && !form.editing();
        let choose_file_insert = form.entry.choose_file_insert() && !form.editing();
        let unzip_insert = form.entry.file_unzip_insert() && !form.editing();
        let mkdir_insert = form.entry.file_mkdir_insert() && !form.editing();
        let prior_text_mode = !form.editing()
            && form
                .rows
                .get(index)
                .is_some_and(|row| prior_text_picker::source(form.entry, row.field));
        if prior_text_mode && !window.is_window_active() {
            return;
        }
        let saved_parse_json_all =
            form.saved_all() && parse_json_insert_fields(form.entry).is_some();
        let pinned_insert_choice = form.entry.http_get()
            || saved_parse_json_all
            || form.entry.typed_pure_form()
            || prior_text_mode
            || prior_text_picker::read_text(form.entry)
            || transfer_insert
            || mkdir_insert
            || (form.entry.file_info_insert() && form.insertion_rows())
            || file_list_insert
            || choose_file_insert
            || unzip_insert
            || choose_folder_insert
            || form.entry.file_write_text_insert()
            || (form.entry.request_input_insert() && !form.editing())
            || form.entry.excel_session_insert()
            || form.entry.extract_json_insert()
            || form.entry.date_add_insert()
            || form.entry.date_format_insert()
            || form.entry.excel_create_file_insert()
            || form.entry.excel_read_file_insert()
            || (form.entry.set_variable_text_insert() && form.insertion_rows())
            || form.entry.clipboard_read_insert()
            || form.entry.clipboard_write_insert()
            || form.entry.system_session_insert()
            || (form.entry.browser_insert() && !form.editing());
        if pinned_insert_choice
            && (self.file_busy
                || !painted.is_rendered(window)
                || form.inert_insert_pin.as_ref().is_none_or(|pin| {
                    self.document
                        .editable()
                        .is_none_or(|draft| !pin.matches_draft(&self.document_session, draft))
                }))
        {
            return;
        }
        if form.editing()
            && (form.entry.file_transfer_insert() || form.entry.file_list_insert())
            && !window.is_window_active()
        {
            return;
        }
        if form.composing(cx) {
            return;
        }
        if let (Some(filter), [row]) = (&form.destination_filter, form.rows.as_mut_slice())
            && !filter.target.stages_text_reference()
            // Both optional CSV inputs retain the original literal/empty position.
            && !matches!(filter.target, SavedFilterTarget::CsvReadOption(_))
            && ((filter.lookup_incumbent.is_none()
                && !matches!(
                    filter.target,
                    SavedFilterTarget::CsvReadTable | SavedFilterTarget::ExcelReadTable
                ))
                || !filter.input.read(cx).value().trim().is_empty())
        {
            if index != 0 || &row.focus != painted {
                return;
            }
            let current = row.index.checked_sub(1);
            let Some(next) = filter
                .indices(row, cx)
                .and_then(|matches| destination_picker::next_match(&matches, current))
            else {
                return;
            };
            row.index = next + 1;
            picker.error = None;
            window.focus(&row.focus, cx);
            form.reveal_focus(window, cx);
            cx.notify();
            return;
        }
        let saved_month_boundary =
            form.edit.is_some() && (form.entry.id, form.entry.version) == ("date.boundary", 1);
        let prior_available = if prior_text_mode {
            let Some(draft) = self.document.editable() else {
                return;
            };
            let Ok(choices) =
                prior_text_picker::eligible_indices(draft, &picker.target, form, index)
            else {
                return;
            };
            Some(!choices.is_empty())
        } else {
            None
        };
        let saved_destination = form
            .rows
            .get(index)
            .and_then(|row| form.saved_text_destination(row))
            .cloned();
        let other_read_text_choice = form.read_text_other_choice(index).cloned();
        let Some(row) = form.rows.get_mut(index) else {
            return;
        };
        if (form.saved_field_pin.is_some() || pinned_insert_choice) && &row.focus != painted {
            return;
        }
        if let Some(want_local) = requested_local {
            let chosen = row.selected().map(|(id, _)| id.clone());
            let local = row.new_local.as_mut().unwrap();
            if want_local {
                local.previous_existing = chosen;
                row.index = row.choices.len() + 1;
            } else {
                row.index = local
                    .previous_existing
                    .as_ref()
                    .and_then(|id| {
                        row.choices
                            .iter()
                            .position(|(candidate, _)| candidate == id)
                    })
                    .map_or(0, |index| index + 1);
            }
            picker.error = None;
            let focus = row
                .active_local()
                .map_or_else(|| row.focus.clone(), |local| local.name.focus_handle(cx));
            window.focus(&focus, cx);
            form.reveal_focus(window, cx);
            cx.notify();
            return;
        }
        if let Some(mode) = &mut row.text_modes {
            let has_variables = prior_available.unwrap_or_else(|| {
                row.choices
                    .iter()
                    .any(|(id, _)| Some(id) != saved_destination.as_ref())
            });
            if let Some(requested) = requested_mode {
                if !mode.choose_mode(requested, has_variables) {
                    return;
                }
            } else {
                mode.cycle_mode(has_variables);
            }
            picker.error = None;
            window.focus(&row.focus, cx);
            form.reveal_focus(window, cx);
            cx.notify();
            return;
        }
        let selected_before_cycle = row.selected().map(|(id, _)| id.clone());
        let extra = usize::from(row.new_local.is_some());
        let choices = if !row.options.is_empty() {
            row.choices.len() + row.options.len()
        } else if ExcelSessionRow::for_field(form.entry, row.field)
            == Some(ExcelSessionRow::ClosePolicy)
        {
            1
        } else if month_boundary_field(row.field) {
            MONTH_BOUNDARIES.len()
        } else if row.collision.is_some()
            || saved_file_write_text_path::is_encoding_field(row.field)
        {
            1
        } else {
            row.choices.len()
        };
        row.index = if let Some(other) = other_read_text_choice.as_ref() {
            // Keep the unfiltered indices stable while the other row changes.
            let first = usize::from(row.field.role == FieldRole::Output);
            (row.index + 1..=choices)
                .chain(first..=row.index)
                .find(|&i| i == 0 || &row.choices[i - 1].0 != other)
                .unwrap_or(row.index)
        } else if !row.options.is_empty()
            && let Some(option) = CsvReadOption::exact(row.field)
        {
            if let Some(visit) = &mut form.csv_check {
                visit.override_choice(option);
            }
            if row.index >= choices {
                0
            } else {
                row.index + 1
            }
        } else if browser_wait_condition(row.field) {
            (row.index + 1) % (choices + 1)
        } else if !row.options.is_empty() {
            // A required token starts unset, then cycles only through valid choices.
            row.index % choices + 1
        } else if file_list_insert && file_list_output_field(row.field) {
            if row.choices.is_empty() {
                return;
            }
            row.index % row.choices.len() + 1
        } else if saved_month_boundary && month_boundary_field(row.field) {
            // Existing required enum edits cannot clear the typed choice.
            // Insert still starts unset and requires explicit selection.
            row.index % MONTH_BOUNDARIES.len() + 1
        } else if (transfer_insert && file_transfer_output_field(row.field))
            || (choose_file_insert && choose_file_destination(form.entry, row.field))
            || (unzip_insert && unzip_output_field(row.field))
            || (mkdir_insert && mkdir_output_field(row.field))
            || (choose_folder_insert && choose_folder_output_field(row.field))
        {
            if row.choices.is_empty() {
                return;
            }
            row.index % row.choices.len() + 1
        } else if saved_parse_json_all
            || form.wraps_required_output
            || saved_excel_read_destination::field_for_entry(form.entry).is_some()
            || saved_map_destination::field_for_entry(form.entry).is_some()
            || saved_map_destination::input_field_for_entry(form.entry).is_some()
            || saved_date_parse::saved_date_parse_destination_field(form.entry).is_some()
            || saved_format_destination::field_for_entry(form.entry).is_some()
            || saved_file_write_text_path::output_field_for_entry(form.entry)
                .is_some_and(|output| std::ptr::eq(row.field, output))
            || saved_regex_destination::field_for_entry(form.entry)
                .is_some_and(|field| std::ptr::eq(field, row.field))
            || saved_format_values::field_for_entry(form.entry)
                .is_some_and(|field| std::ptr::eq(field, row.field))
            || saved_parse_json_destination::field_for_entry(form.entry).is_some()
            || saved_extract_json_destination::field_for_entry(form.entry).is_some()
            || saved_set_variable_destination::field_for_entry(form.entry).is_some()
        {
            if row.choices.len() < 2 {
                return;
            }
            row.index % row.choices.len() + 1
        } else {
            (row.index + 1) % (choices + 1 + extra)
        };
        if row.index > row.choices.len()
            && let Some(local) = &mut row.new_local
            && local.direct_focus.is_some()
        {
            local.previous_existing = selected_before_cycle;
        }
        picker.error = None;
        let focus = row
            .active_local()
            .map_or_else(|| row.focus.clone(), |local| local.name.focus_handle(cx));
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    fn cycle_text_variable(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        if form.saved_field_pin.as_ref().is_some_and(|pin| {
            !painted.is_rendered(window)
                || self.document.editable().is_none_or(|draft| {
                    !pin.matches_draft(&self.document_session, draft)
                        || draft.binding_target().as_ref() != form.edit.as_ref()
                })
        }) {
            return;
        }
        let prior_text = !form.editing()
            && form
                .rows
                .get(index)
                .is_some_and(|row| prior_text_picker::source(form.entry, row.field));
        if (prior_text
            || (form.editing()
                && (form.entry.file_transfer_insert() || form.entry.file_list_insert())))
            && !window.is_window_active()
        {
            return;
        }
        let pinned_insert_variable = prior_text
            || (form.entry.file_list_insert() && !form.editing())
            || form.entry.excel_create_file_insert()
            || form.entry.date_format_insert()
            || form.entry.excel_read_file_insert()
            || form.entry.clipboard_write_insert()
            || (form.entry.choose_file_insert() && !form.editing());
        if pinned_insert_variable
            && (self.file_busy
                || !painted.is_rendered(window)
                || form.inert_insert_pin.as_ref().is_none_or(|pin| {
                    self.document
                        .editable()
                        .is_none_or(|draft| !pin.matches_draft(&self.document_session, draft))
                }))
        {
            return;
        }
        if form.composing(cx) {
            return;
        }
        let current_choices = if prior_text {
            let Some(draft) = self.document.editable() else {
                return;
            };
            let Ok(eligible) =
                prior_text_picker::eligible_indices(draft, &picker.target, form, index)
            else {
                return;
            };
            Some(eligible)
        } else {
            form.rows.get(index).and_then(|row| {
                let destination = form.saved_text_destination(row)?;
                Some(
                    row.choices
                        .iter()
                        .enumerate()
                        .filter_map(|(i, (id, _))| (id != destination).then_some(i))
                        .collect(),
                )
            })
        };
        let Some(row) = form.rows.get_mut(index) else {
            return;
        };
        let Some(mode) = row
            .text_modes
            .as_mut()
            .filter(|mode| mode.mode == TextMode::Variable)
        else {
            return;
        };
        if (form.saved_field_pin.is_some() || pinned_insert_variable)
            && &mode.variable_focus != painted
        {
            return;
        }
        if let Some(choices) = current_choices {
            let current = mode.variable_id.as_ref().and_then(|id| {
                row.choices
                    .iter()
                    .position(|(candidate, _)| candidate == id)
            });
            let Some(next) = destination_picker::next_match(&choices, current) else {
                return;
            };
            mode.variable_id = Some(row.choices[next].0.clone());
        } else {
            mode.next_choice(&row.choices);
        }
        picker.error = None;
        window.focus(&mode.variable_focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    fn clear_saved_optional_range(
        &mut self,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || !window.is_window_active() || !painted.is_rendered(window)
            || !self.picker.as_ref().is_some_and(|picker| {
                matches!(&picker.phase, Phase::Bindings(form)
                    if form.optional_range_clear_current(self) && !form.composing(cx)
                    && form.rows[0].text_modes.as_ref().and_then(|mode| mode.clear_focus.as_ref()) == Some(painted))
            })
        {
            return;
        }
        let Some(Picker {
            phase: Phase::Bindings(form),
            error,
            ..
        }) = &mut self.picker
        else {
            return;
        };
        let row = &mut form.rows[0];
        // Stage absence without erasing the dormant literal or exact variable
        // draft. Only incumbent Apply writes the editor command.
        row.text_modes.as_mut().unwrap().mode = TextMode::Unset;
        *error = None;
        if let Some(inline) = &form.inline_refusal {
            inline.reset();
        }
        window.focus(&row.focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    fn toggle_r4_input_browse(
        &mut self,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active()
            || self.file_busy
            || !painted.is_rendered(window)
            || !self.picker.as_ref().is_some_and(|picker| {
                matches!(&picker.phase, Phase::Bindings(form)
                    if form.destination_filter_current(self) && !form.composing(cx)
                    && matches!((&form.destination_filter, form.rows.as_slice()),
                        (Some(filter), [row]) if filter.supports_r4_browse()
                            && filter.visible_for(row)
                            && filter.browse_focus == *painted
                            && filter.input.read(cx).value().trim().is_empty()
                            && filter.guarded_query_paint.is_some()))
            })
        {
            return;
        }
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &mut self.picker
        else {
            return;
        };
        let filter = form.destination_filter.as_mut().unwrap();
        filter.browse_all = !filter.browse_all;
        // Retire old painted result callbacks even though the query text
        // didn't change. Stage still revalidates the canonical result.
        filter.reset_page(0, cx);
        let query_focus = filter.input.focus_handle(cx);
        let reveal = filter
            .browse_all
            .then(|| filter.current_query_paint(cx).cloned())
            .flatten();
        window.focus(&query_focus, cx);
        form.reveal_focus(window, cx);
        if form.batch.is_none()
            && let Some(paint) = reveal
        {
            cx.on_next_frame(window, move |_, w, c| {
                c.on_next_frame(w, move |this, w, c| {
                    if !w.is_window_active() || !query_focus.is_focused(w) || this.file_busy {
                        return;
                    }
                    if let Some(Picker {
                        phase: Phase::Bindings(form),
                        ..
                    }) = &this.picker
                        && form.destination_filter_current(this)
                        && !form.composing(c)
                        && form.destination_filter.as_ref().is_some_and(|filter| {
                            filter.browse_all
                                && filter.input.focus_handle(c) == query_focus
                                && filter.current_query_paint(c) == Some(&paint)
                                && filter.input.read(c).value().trim().is_empty()
                        })
                    {
                        // Reveal the result-end inside the constrained outer
                        // scroll aperture only on the explicit Browse visit.
                        let mut offset = form.scroll.offset();
                        offset.y = -form.scroll.max_offset().y;
                        form.scroll.set_offset(offset);
                        c.notify();
                    }
                });
            });
        }
        cx.notify();
    }

    fn turn_variable_page(
        &mut self,
        forward: bool,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &self.picker
        else {
            return;
        };
        if self.file_busy
            || !w.is_window_active()
            || !painted.is_rendered(w)
            || !form.destination_filter_current(self)
            || form.composing(cx)
        {
            return;
        }
        let (Some(filter), [row]) = (&form.destination_filter, form.rows.as_slice()) else {
            return;
        };
        if &filter.page_controls[usize::from(forward)] != painted
            || !filter.visible_for(row)
            || filter.input.read(cx).value() != filter.page_query
            || (filter.page_query.trim().is_empty() && !filter.browse_all)
        {
            return;
        }
        let Some(next) = filter.page.checked_add_signed(if forward { 1 } else { -1 }) else {
            return;
        };
        if !filter
            .indices(row, cx)
            .is_some_and(|hits| next * DESTINATION_FILTER_VISIBLE < hits.len())
        {
            return;
        }
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &mut self.picker
        else {
            return;
        };
        let filter = form.destination_filter.as_mut().unwrap();
        filter.reset_page(next, cx);
        w.focus(&filter.input.focus_handle(cx), cx);
        form.reveal_focus(w, cx);
        cx.notify();
    }

    fn destination_filter_field(
        &self,
        form: &BindingForm,
        filter: &DestinationFilter,
        row: &Row,
        locale: Locale,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let input_focus = filter.input.focus_handle(cx);
        let batch_text = form.batch.is_some() && prior_text_picker::operand(form.entry, row.field);
        let keyboard_input = input_focus.clone();
        let browse_focus = filter.browse_focus.clone();
        let keyboard_browse = browse_focus.clone();
        let query = filter.input.read(cx).value();
        let browse_offer = filter.supports_r4_browse()
            && query.trim().is_empty()
            && form.destination_filter_current(self)
            && !form.composing(cx);
        let workflow_input = filter.target.is_workflow_input();
        let prefix = if workflow_input {
            "binding-source"
        } else {
            "binding-destination"
        };
        let mut view = div()
            .debug_selector(move || format!("{prefix}-filter"))
            .on_action(cx.listener(move |_, _: &Submit, w, c| {
                // The shared PickerInput Enter normally commits a form.
                // Search has no default result and never owns Apply.
                if input_focus.is_focused(w) {
                    c.stop_propagation();
                }
            }))
            .when(browse_offer, |view| {
                view.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, w, c| {
                    if event.keystroke.key == "down"
                        && event.keystroke.modifiers == gpui::Modifiers::alt()
                        && keyboard_input.is_focused(w)
                        && keyboard_browse.is_rendered(w)
                    {
                        w.prevent_default();
                        c.stop_propagation();
                        if !event.is_held {
                            this.toggle_r4_input_browse(&keyboard_browse, w, c);
                        }
                    }
                }))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .when(batch_text, |input| {
                                input
                                    .debug_selector(|| "shared-text-search".into())
                                    .children(form.control_reveal(
                                        &filter.input.focus_handle(cx),
                                        Some(filter),
                                        px(4.),
                                    ))
                            })
                            .child(filter.input.clone()),
                    )
                    .when(browse_offer, |view| {
                        let label =
                            locale.label(if filter.has_earlier_outputs && filter.browse_all {
                                Msg::Source(
                                    "Hide eligible sources · Alt+↓",
                                    "Ẩn nguồn phù hợp · Alt+↓",
                                )
                            } else if filter.has_earlier_outputs {
                                Msg::Source(
                                    "Browse eligible sources · Alt+↓",
                                    "Duyệt nguồn phù hợp · Alt+↓",
                                )
                            } else if filter.browse_all {
                                Msg::Source(
                                    "Hide eligible inputs · Alt+↓",
                                    "Ẩn đầu vào phù hợp · Alt+↓",
                                )
                            } else {
                                Msg::Source(
                                    "Browse eligible inputs · Alt+↓",
                                    "Duyệt đầu vào phù hợp · Alt+↓",
                                )
                            });
                        let caption = locale.label(if filter.browse_all {
                            Msg::Source("Hide", "Ẩn")
                        } else {
                            Msg::Source("Browse", "Duyệt")
                        });
                        view.child(
                            button(theme, &filter.browse_focus)
                                .debug_selector(|| "r4-variable-picker-browse".into())
                                .track_focus(&filter.browse_focus)
                                .tab_stop(false)
                                .aria_label(label)
                                .aria_keyshortcuts("Alt+ArrowDown")
                                .aria_toggled(toggled(filter.browse_all))
                                .tooltip(super::commands::tip(theme, label))
                                .h(px(32.))
                                .min_w_0()
                                .px_2()
                                .text_size(px(metrics::CAPTION))
                                .child(caption)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.toggle_r4_input_browse(&browse_focus, w, c);
                                })),
                        )
                    }),
            )
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0();
        let indices = filter.indices(row, cx);
        if indices.is_some() && query.trim().is_empty() && !filter.browse_all {
            return view.into_any_element();
        }
        let total_count = indices.as_ref().map(Vec::len).unwrap_or(0);
        let matches = if total_count == 1 { "match" } else { "matches" };
        let status = match (indices.is_none(), locale) {
            (true, Locale::En) => "Filter must be at most 256 UTF-8 bytes.".to_owned(),
            (true, Locale::Vi) => "Bộ lọc tối đa 256 byte UTF-8.".to_owned(),
            (false, Locale::En) if total_count == 0 && filter.has_earlier_outputs => {
                "No matching Text source.".to_owned()
            }
            (false, Locale::Vi) if total_count == 0 && filter.has_earlier_outputs => {
                "Không có nguồn Text phù hợp.".to_owned()
            }
            (false, Locale::En) if total_count == 0 && workflow_input => {
                "No matching workflow input.".to_owned()
            }
            (false, Locale::Vi) if total_count == 0 && workflow_input => {
                "Không có đầu vào quy trình phù hợp.".to_owned()
            }
            (false, Locale::En) if total_count == 0 => "No matching data item.".to_owned(),
            (false, Locale::Vi) if total_count == 0 => {
                "Không có mục dữ liệu đích phù hợp.".to_owned()
            }
            (false, _) if total_count > DESTINATION_FILTER_VISIBLE => {
                let page = locale.label(Msg::Source("Page", "Trang"));
                format!(
                    "{page} {}/{} · Alt+PgUp/PgDn",
                    filter.page + 1,
                    total_count.div_ceil(DESTINATION_FILTER_VISIBLE)
                )
            }
            (_, Locale::En) if filter.has_earlier_outputs => {
                format!("{total_count} {matches}. Select a Text source to stage it.")
            }
            (_, Locale::Vi) if filter.has_earlier_outputs => {
                format!("{total_count} kết quả. Chọn nguồn Text trước khi áp dụng.")
            }
            (_, Locale::En) if workflow_input => {
                format!("{total_count} {matches}. Select a workflow input to stage it.")
            }
            (_, Locale::Vi) if workflow_input => {
                format!("{total_count} kết quả. Chọn đầu vào quy trình trước khi áp dụng.")
            }
            (_, Locale::En) => {
                format!("{total_count} {matches}. Select a destination to stage it.")
            }
            (_, Locale::Vi) => {
                format!("{total_count} kết quả. Chọn mục dữ liệu đích trước khi áp dụng.")
            }
        };
        let mut status_line = div().flex().min_w_0().items_center().gap_1().child(
            div()
                .debug_selector(move || {
                    let state = if total_count == 0 { "empty" } else { "results" };
                    format!("{prefix}-filter-{state}")
                })
                .id("variable-picker-status")
                .role(Role::Status)
                .aria_label(status.clone())
                .flex_1()
                .min_w_0()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(status),
        );
        if total_count > DESTINATION_FILTER_VISIBLE {
            let keys = filter.page_controls.clone();
            view = view.capture_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, c| {
                if e.keystroke.modifiers == gpui::Modifiers::alt()
                    && matches!(e.keystroke.key.as_str(), "pageup" | "pagedown")
                {
                    w.prevent_default();
                    c.stop_propagation();
                    let forward = e.keystroke.key == "pagedown";
                    if !e.is_held {
                        s.turn_variable_page(forward, &keys[usize::from(forward)], w, c);
                    }
                }
            }));
            for (forward, available, selector, caption, shortcut) in [
                (
                    false,
                    filter.page > 0,
                    "variable-picker-previous",
                    Msg::Source("Previous", "Trước"),
                    "Alt+PageUp",
                ),
                (
                    true,
                    (filter.page + 1) * DESTINATION_FILTER_VISIBLE < total_count,
                    "variable-picker-next",
                    Msg::Source("Next", "Sau"),
                    "Alt+PageDown",
                ),
            ] {
                if available {
                    let painted = filter.page_controls[usize::from(forward)].clone();
                    let name = locale.label(caption);
                    status_line = status_line.child(
                        button(theme, &painted)
                            .debug_selector(move || selector.into())
                            .track_focus(&painted)
                            .tab_stop(false)
                            .aria_label(name)
                            .aria_keyshortcuts(shortcut)
                            .h(px(26.))
                            .px_2()
                            .child(name)
                            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.turn_variable_page(forward, &painted, w, c)
                            })),
                    );
                }
            }
        }
        view = view.child(status_line);
        if total_count == 0 {
            return view.into_any_element();
        }
        if filter.supports_r4_browse()
            && form.destination_filter_current(self)
            && !(batch_text && filter.has_earlier_outputs)
        {
            let (heading, reason) = if filter.has_earlier_outputs {
                (
                    Msg::Source("Text sources", "Nguồn Text"),
                    Msg::Source(
                        "Text sources available for this edit.",
                        "Các nguồn Text dùng được cho thay đổi này.",
                    ),
                )
            } else {
                (
                    Msg::Source("Workflow inputs", "Đầu vào quy trình"),
                    Msg::Source(
                        "This saved field offers workflow inputs only. Other data items or earlier-step results are not offered here.",
                        "Trường đã lưu này chỉ nhận đầu vào quy trình. Ở đây không thể chọn mục dữ liệu khác hoặc kết quả bước trước.",
                    ),
                )
            };
            let heading = locale.label(heading);
            let reason = locale.label(reason);
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .id("r4-variable-picker-input-group")
                            .debug_selector(|| "r4-variable-picker-input-group".into())
                            .role(Role::Heading)
                            .aria_level(2)
                            .aria_label(heading)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(metrics::CAPTION))
                            .flex_none()
                            .child(heading),
                    )
                    .child(
                        div()
                            .id("r4-variable-picker-scope-reason")
                            .debug_selector(|| "r4-variable-picker-scope-reason".into())
                            .role(Role::Label)
                            .aria_label(reason)
                            .text_color(rgb(theme.muted))
                            .text_size(px(metrics::CAPTION))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .tooltip(super::commands::tip(theme, reason))
                            .child(reason),
                    ),
            );
        }
        let mut results = div()
            .id(if workflow_input {
                "binding-source-matches"
            } else {
                "binding-destination-matches"
            })
            .role(Role::List)
            .debug_selector(|| "r4-variable-picker-list".into())
            .when(!batch_text, |list| {
                list.track_scroll(&filter.scroll)
                    .max_h(px(96.))
                    .overflow_y_scroll()
            })
            .flex()
            .flex_col()
            .gap_1();
        let current_draft = self
            .document
            .editable()
            .filter(|_| form.destination_filter_current(self));
        for index in filter.visible_indices(row, cx) {
            let (id, caption) = &row.choices[index];
            let focus = &filter.result_focus[index];
            let painted = focus.clone();
            let target = id.clone();
            let selector = format!("{prefix}-match-{}", id.as_str());
            let query_paint = filter.current_query_paint(cx).cloned();
            let element = if filter.guarded_query_paint.is_some() {
                let Some(query_paint) = &query_paint else {
                    continue;
                };
                ElementId::from((ElementId::from(query_paint), selector.clone()))
            } else {
                ElementId::from((ElementId::from(focus), "destination-match"))
            };
            let candidate =
                current_draft.and_then(|draft| form.filter_candidate(row.field, draft, id));
            let caption = if filter.lookup_incumbent.is_some()
                || matches!(
                    filter.target,
                    SavedFilterTarget::ReplaceDestination
                        | SavedFilterTarget::TrimDestination
                        | SavedFilterTarget::FormatDestination
                ) {
                candidate
                    .map(saved_parse_json_destination::caption)
                    .unwrap_or_else(|| caption.clone())
            } else {
                caption.clone()
            };
            let scope = candidate.and_then(|variable| {
                if saved_set_variable_destination::field_for_entry(form.entry).is_some() {
                    // The exact saved Text projection was already checked above.
                    // The canonical Any descriptor has no generic scope caption.
                    match variable.scope {
                        Scope::Local => Some(locale.label(Msg::BindingLocal)),
                        Scope::Output => Some(locale.label(Msg::BindingOutput)),
                        Scope::Input => None,
                    }
                } else {
                    binding_relationship(variable, row.field, locale)
                }
            });
            let alias = (filter.target == SavedFilterTarget::MapDestination && candidate.is_some())
                .then(|| filter.map_output_aliases.get(id))
                .flatten();
            let caption = alias.cloned().unwrap_or(caption);
            let batch_content = batch_text.then(|| {
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(caption.clone()))
                    .when_some(scope, |row, scope| {
                        row.child(
                            div()
                                .flex_none()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(scope),
                        )
                    })
                    .into_any_element()
            });
            let caption = match scope {
                Some(scope) => format!("{caption} · {scope}"),
                None => caption,
            };
            let content = if let Some(content) = batch_content {
                content
            } else if alias.is_some() {
                saved_map_destination::with_stable_id(
                    caption.clone(),
                    id,
                    format!("map-destination-filter-stable-id-{}", id.as_str()),
                )
                .into_any_element()
            } else {
                div()
                    .min_w_0()
                    .truncate()
                    .child(caption.clone())
                    .into_any_element()
            };
            let json_output_enter = filter.target == SavedFilterTarget::Destination
                && saved_parse_json_destination::field_for_entry(form.entry)
                    .or_else(|| saved_extract_json_destination::field_for_entry(form.entry))
                    .is_some_and(|field| std::ptr::eq(field, row.field));
            let worksheet_enter = filter.target == SavedFilterTarget::ExcelReadWorksheet
                && matches!(
                    SavedFilterTarget::field_for_entry(form.entry),
                    Some((field, SavedFilterTarget::ExcelReadWorksheet))
                        if std::ptr::eq(field, row.field)
                );
            let format_values_enter = filter.target == SavedFilterTarget::FormatValues
                && saved_format_values::field_for_entry(form.entry)
                    .is_some_and(|field| std::ptr::eq(field, row.field));
            let browse_keys = filter.supports_r4_browse();
            let exact_result_enter = json_output_enter
                || worksheet_enter
                || format_values_enter
                || browse_keys
                || filter.target.stages_text_reference();
            let keyboard_target = target.clone();
            let keyboard_focus = focus.clone();
            let keyboard_query_paint = query_paint.clone();
            let selected = if filter.target.stages_text_reference() {
                row.selected().is_some_and(|(selected, _)| selected == id)
            } else {
                row.index == index + 1
            };
            let result = button(theme, element)
                    .debug_selector(move || selector.clone())
                    .track_focus(focus)
                    .aria_label(caption.clone())
                    .aria_toggled(toggled(selected))
                    .when(batch_text, |button| {
                        button.tooltip(super::commands::tip(theme, &caption))
                            .when(selected, |button| button.bg(rgb(theme.selection)))
                    })
                    .min_w_0()
                    .px_2()
                    .when(alias.is_some(), |button| {
                        button.h_auto().min_h(px(metrics::BUTTON)).py_1()
                    })
                    .child(content)
                    .when(exact_result_enter, |button| {
                        button.aria_keyshortcuts(if browse_keys { "Enter Space" } else { "Enter" }).on_key_down(cx.listener(
                            move |this, event: &gpui::KeyDownEvent, w, c| {
                                if (event.keystroke.key != "enter" && !(browse_keys && event.keystroke.key == "space"))
                                    || event.keystroke.modifiers != gpui::Modifiers::default()
                                    || !keyboard_focus.is_focused(w)
                                {
                                    return;
                                }
                                // Browse keys only stage this binding. Apply is separate.
                                w.prevent_default();
                                c.stop_propagation();
                                if !event.is_held && w.is_window_active() {
                                    this.stage_filtered_destination(
                                        &keyboard_target,
                                        &keyboard_focus,
                                        keyboard_query_paint.as_ref(),
                                        w,
                                        c,
                                    );
                                }
                            },
                        ))
                    })
                    .on_click(cx.listener(move |this, click, w, c| {
                        // The scoped KeyDown handler owns Enter. A native click
                        // synthesized on release cannot promote a held Down.
                        if format_values_enter
                            && matches!(click, gpui::ClickEvent::Keyboard(key) if key.button == gpui::KeyboardButton::Enter)
                        {
                            return;
                        }
                        this.stage_filtered_destination(
                            &target,
                            &painted,
                            query_paint.as_ref(),
                            w,
                            c,
                        );
                    }));
            results = if batch_text {
                // The wrapper measures the full result, including the button border.
                results.child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(result)
                        .children(form.control_reveal(focus, None, px(4.))),
                )
            } else {
                results.child(result)
            };
        }
        view.child(results).into_any_element()
    }

    pub(super) fn staged_picker_record(picker: &Picker, draft: &Draft) -> Option<Id> {
        let Phase::Bindings(form) = &picker.phase else {
            return None;
        };
        if &picker.target.slot.workflow != draft.document().id()
            || picker.target.slot.revision != draft.document().revision()
        {
            return None;
        }
        form.staged_format_record(draft)
    }

    fn open_staged_format_record(
        &mut self,
        painted_pin: &DraftPin,
        painted_focus: &FocusHandle,
        painted_record: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.file_busy
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || !painted_pin.matches(self)
            || !painted_focus.is_rendered(w)
        {
            return;
        }
        let Some(picker) = &self.picker else { return };
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Phase::Bindings(form) = &picker.phase else {
            return;
        };
        if form.composing(c)
            || form.format_record_review.as_ref() != Some(painted_focus)
            || Self::staged_picker_record(picker, draft).as_ref() != Some(painted_record)
        {
            return;
        }
        self.open_format_record_review(painted_focus.clone(), painted_record.clone(), w, c);
    }

    fn navigate_saved_binding_section(
        &self,
        event: &KeyDownEvent,
        pin: &DraftPin,
        visit: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use properties_sections::Kind;
        if event.keystroke.modifiers != gpui::Modifiers::alt()
            || !window.is_window_active()
            || self.file_busy
            || !pin.matches(self)
            || !visit.is_rendered(window)
        {
            return;
        }
        let forward = match event.keystroke.key.as_str() {
            "pagedown" => true,
            "pageup" => false,
            _ => return,
        };
        let Some(picker) = &self.picker else {
            return;
        };
        let Phase::Bindings(form) = &picker.phase else {
            return;
        };
        if &picker.cancel != visit
            || !form.has_saved_role_groups()
            || form.composing(cx)
            || self
                .document
                .editable()
                .and_then(Draft::binding_target)
                .as_ref()
                != form.edit.as_ref()
        {
            return;
        }
        let Some(index) = form
            .rows
            .iter()
            .position(|row| BindingForm::row_has_focus(row, window, cx))
        else {
            return;
        };
        let roles = || form.rows.iter().map(|row| &row.field.role);
        let Some(first) = properties_sections::adjacent(roles, index, forward) else {
            return;
        };
        let kind = Kind::from_role(&form.rows[first].field.role);
        let target = form.rows[first..]
            .iter()
            .take_while(|row| Kind::from_role(&row.field.role) == kind)
            .find_map(|row| {
                [
                    row.literal().map(|input| input.focus_handle(cx)),
                    row.has_choices().then(|| row.focus.clone()),
                    row.variable_focus().cloned(),
                    row.active_local().map(|local| local.name.focus_handle(cx)),
                ]
                .into_iter()
                .flatten()
                .find(|focus| focus.is_rendered(window))
            });
        let Some(target) = target else {
            return;
        };
        window.prevent_default();
        cx.stop_propagation();
        if !event.is_held {
            window.focus(&target, cx);
            form.reveal_focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn binding_fields(
        &self,
        form: &BindingForm,
        field_cap: Pixels,
        locale: Locale,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let transfer_prefix = if form.entry.id == crate::catalog::FILE_MOVE_ID {
            "file-move"
        } else {
            "file-copy"
        };
        let grouped = form.has_saved_role_groups();
        let batch = form.batch.is_some();
        let field_cap = if batch { px(440.) } else { field_cap };
        let compact = grouped && field_cap < px(320.);
        let compact_parse_reference = compact
            && form.saved_all()
            && parse_json_insert_fields(form.entry).is_some()
            && parse_json_insert_literal(form.entry, &form.rows).is_none();
        let compact_read_text = compact && prior_text_picker::read_text(form.entry);
        let compact_file_path = field_cap < px(320.)
            && matches!(
                (form.entry.id, form.entry.version),
                ("file.exists" | "file.info", 1)
            );
        // Leave room for the Path and Encoding editors above the result.
        // The dialog still caps the scroll viewport on shorter windows.
        let field_cap = if compact_read_text {
            px(336.)
        } else {
            field_cap
        };
        let show_role_headings = grouped && !compact_parse_reference && !compact_read_text;
        let authored = self.document.editable().and_then(|draft| {
            form.live_saved_step(draft)
                .map(|node| draft.localized_title(node, locale))
        });
        let section_visit = self
            .picker
            .as_ref()
            .and_then(|picker| grouped.then_some((&picker.cancel, DraftPin::current(self)?)));
        let mut body = div()
            .id("file-fields")
            .debug_selector(|| "r4-config-fields-aperture".into())
            .when_some(section_visit, |body, (visit, pin)| {
                let visit = visit.clone();
                body.role(Role::Group)
                    .aria_label(locale.label(form.entry.title))
                    .aria_keyshortcuts("Alt+PageUp Alt+PageDown")
                    .aria_description(locale.label(Msg::Source(
                        "Alt+Page Up or Down: Move between inputs and outputs",
                        "Alt+Page Up hoặc Down: Chuyển giữa đầu vào và đầu ra",
                    )))
                    .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                        s.navigate_saved_binding_section(event, &pin, &visit, w, c)
                    }))
            })
            .track_scroll(&form.scroll)
            .min_h_0()
            .max_h(field_cap)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .when(compact && !compact_read_text, |body| body.py_1())
            .when(!compact || compact_read_text, |body| body.py_2())
            .when(batch, |body| body.px_4().py_3().gap_2())
            .child(if form.has_browser_picker_heading() {
                // Retain the first scroll item so row reveal keeps the same index.
                div().into_any_element()
            } else if let [row] = form.rows.as_slice()
                && form.editing()
            {
                // The saved modal title already names the exact field;
                // use its existing action-title row for typed metadata.
                field_anatomy::heading(
                    0,
                    row.field,
                    form_label(form.entry, row.field, locale),
                    if batch {
                        field_anatomy::caption(
                            row.field,
                            form_label(form.entry, row.field, locale),
                            locale,
                        )
                    } else {
                        locale.label(form.entry.title)
                    },
                    locale,
                    theme,
                )
                .into_any_element()
            } else {
                configuration_header::Header {
                    step_below: false,
                    entry: form.entry,
                    authored,
                    locale,
                    theme,
                    surface: "r4-config",
                    compact,
                    step: authored
                        .and_then(|_| self.document.editable())
                        .and_then(|d| prior_text_picker::position(d, d.selected.as_ref()?)),
                    identity: ElementId::Name(
                        format!(
                            "configuration-action-header-{:p}-{}-{}-{}",
                            Rc::as_ptr(&self.document_session),
                            form.entry.id,
                            form.entry.version,
                            locale.name()
                        )
                        .into(),
                    ),
                    show_tip: true,
                }
                .render()
                .into_any_element()
            })
            .child(
                div()
                    .id("configuration-support-notice")
                    .debug_selector(|| "r4-config-support-notice".into())
                    .role(Role::Label)
                    .aria_label(notice(form.entry, locale))
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .when(
                        form.entry.choose_file_insert() || form.entry.choose_folder_insert(),
                        |notice| notice.debug_selector(|| "resource-choice-authoring-only".into()),
                    )
                    .when(form.entry.file_info_insert(), |notice| {
                        notice.debug_selector(|| "file-info-insert-authoring-only".into())
                    })
                    .when(form.entry.file_transfer_insert(), |notice| {
                        notice.debug_selector(move || format!("{transfer_prefix}-authoring-only"))
                    })
                    .when(form.entry.file_unzip_insert(), |notice| {
                        notice.debug_selector(|| "file-unzip-authoring-only".into())
                    })
                    .when(form.entry.file_mkdir_insert(), |notice| {
                        notice.debug_selector(|| "file-mkdir-authoring-only".into())
                    })
                    .when(form.entry.file_list_insert(), |notice| {
                        notice.debug_selector(|| "file-list-authoring-only".into())
                    })
                    .when(form.entry.wait_v2_insert(), |notice| {
                        notice.debug_selector(|| "wait-v2-authoring-only".into())
                    })
                    .when(form.entry.file_write_text_insert(), |notice| {
                        notice.debug_selector(|| "file-write-text-authoring-only".into())
                    })
                    .when(form.entry.csv_write_insert(), |notice| {
                        notice.debug_selector(|| "csv-write-authoring-only".into())
                    })
                    .when(form.entry.excel_session_insert(), |notice| {
                        notice.debug_selector(|| "excel-session-authoring-only".into())
                    })
                    .when(form.entry.excel_create_file_insert(), |notice| {
                        notice.debug_selector(|| "excel-create-file-authoring-only".into())
                    })
                    .when(form.entry.excel_read_file_insert(), |notice| {
                        notice.debug_selector(|| "excel-read-file-authoring-only".into())
                    })
                    .when(form.entry.request_input_insert(), |notice| {
                        notice.debug_selector(|| "request-input-v2-authoring-only".into())
                    })
                    .when(form.entry.system_session_insert(), |notice| {
                        notice.debug_selector(|| "system-session-authoring-only".into())
                    })
                    .when(form.entry.clipboard_read_insert(), |notice| {
                        notice.debug_selector(|| "clipboard-read-authoring-only".into())
                    })
                    .when(form.entry.clipboard_write_insert(), |notice| {
                        notice.debug_selector(|| "clipboard-write-authoring-only".into())
                    })
                    .child(if batch {
                        format!(
                            "{} · {}",
                            locale.label(form.entry.title),
                            notice(form.entry, locale)
                        )
                    } else {
                        notice(form.entry, locale).to_owned()
                    }),
            );
        // A syntax status is presentation only, never a validation or Insert gate.
        let parse_syntax = if self.file_busy
            || !form.insertion_rows()
            || self.document.editable().is_none_or(|draft| {
                form.inert_insert_pin
                    .as_ref()
                    .is_none_or(|pin| !pin.matches_draft(&self.document_session, draft))
            }) {
            None
        } else {
            parse_json_insert_literal(form.entry, &form.rows).and_then(|input| {
                let input = input.read(cx);
                let raw = input.value();
                (!raw.is_empty() && !input.is_composing())
                    .then(|| locale.label(portable_json_draft::assess_literal(raw).message()))
            })
        };
        let parse_local_commit = locale.label(Msg::Source(
            "The data item is created only when you add this action.",
            "Mục dữ liệu chỉ được tạo khi bạn thêm hành động này.",
        ));
        let refusal = form
            .inline_refusal
            .as_ref()
            .and_then(|inline| inline.visible(self, form, locale, cx));
        let prior_source_index = (!form.editing())
            .then(|| {
                form.rows
                    .iter()
                    .position(|row| prior_text_picker::source(form.entry, row.field))
            })
            .flatten();
        let prior_eligible = prior_source_index.and_then(|index| {
            let draft = self.document.editable()?;
            let picker = self.picker.as_ref()?;
            if self.file_busy
                || form
                    .inert_insert_pin
                    .as_ref()
                    .is_none_or(|pin| !pin.matches_draft(&self.document_session, draft))
            {
                return None;
            }
            prior_text_picker::eligible_indices(draft, &picker.target, form, index).ok()
        });
        let prior_warning = prior_eligible.as_ref().is_some_and(|eligible| {
            let Some(row) = prior_source_index.and_then(|index| form.rows.get(index)) else {
                return false;
            };
            row.selected().is_some_and(|(selected, _)| {
                !eligible
                    .iter()
                    .any(|&index| &row.choices[index].0 == selected)
            })
        }) || form.rows.iter().any(|row| {
            row.selected()
                .is_some_and(|(id, _)| form.saved_text_destination(row) == Some(id))
        });
        let prior_warning = prior_warning.then_some(locale.label(Msg::Source(
            "The staged source is no longer eligible for this destination. Choose a different source or destination, or use Value. Nothing has been applied.",
            "Nguồn đã chọn không còn phù hợp với mục dữ liệu đích này. Chọn nguồn hoặc mục dữ liệu đích khác, hoặc dùng Giá trị. Chưa áp dụng thay đổi.",
        )));
        for (i, row) in form.rows.iter().enumerate() {
            if let Some(connection) = &row.web_connection {
                body = body.child(self.web_connection_field(i, row, connection, theme, cx));
                continue;
            }
            let excel_row = ExcelSessionRow::for_field(form.entry, row.field);
            let parse_first_local = !form.editing()
                && (form.entry.id, form.entry.version) == ("data.parse_json", 1)
                && form.entry.factory_insert_only()
                && row
                    .new_local
                    .as_ref()
                    .is_some_and(|local| local.declaration.ty == Scalar::Json)
                && portable_json_draft::parse_json_fields()
                    .is_some_and(|(_, output)| std::ptr::eq(output, row.field));
            let name = form
                .wait_display_units
                .as_ref()
                .and_then(|visit| visit.field_label(row, locale))
                .unwrap_or_else(|| form_label(form.entry, row.field, locale));
            let direct_mode =
                !self.file_busy && !form.composing(cx) && form.direct_text_mode_current(self, i);
            let mode_has_variables = if prior_source_index == Some(i) {
                prior_eligible
                    .as_ref()
                    .is_some_and(|eligible| !eligible.is_empty())
            } else {
                let destination = form.saved_text_destination(row);
                row.choices.iter().any(|(id, _)| Some(id) != destination)
            };
            let file_list_insert = form.entry.file_list_insert() && !form.editing();
            let file_list_output = file_list_insert && file_list_output_field(row.field);
            let unzip_insert = form.entry.file_unzip_insert() && !form.editing();
            let unzip_output = unzip_insert && unzip_output_field(row.field);
            let mkdir_insert = form.entry.file_mkdir_insert() && !form.editing();
            let mkdir_output = mkdir_insert && mkdir_output_field(row.field);
            let extract_insert = form.entry.extract_json_insert() && form.insertion_rows();
            let date_format_insert = form.entry.date_format_insert() && form.insertion_rows();
            let transfer_insert = form.entry.file_transfer_insert() && !form.editing();
            let transfer_output = transfer_insert && file_transfer_output_field(row.field);
            let csv_write = form.entry.csv_write_insert() && !form.editing();
            let csv_write_output = csv_write && csv_write_output_field(row.field);
            let excel_read_insert = form.entry.excel_read_file_insert();
            let excel_read_fields = excel_read_insert
                .then(lensweft_editor::excel_read_file_v1_fields)
                .flatten();
            let excel_read_output =
                excel_read_fields.is_some_and(|[_, _, _, output]| std::ptr::eq(output, row.field));
            let excel_create = form.entry.excel_create_file_insert();
            let excel_create_output = excel_create && excel_create_file_output_field(row.field);
            let request_output = form.entry.request_input_insert()
                && crate::catalog::request_input_v2_fields()
                    .is_some_and(|[_, _, values]| std::ptr::eq(row.field, values));
            let file_info_choice = (form.entry.file_info_insert() && form.insertion_rows())
                .then(crate::catalog::file_info_v1_fields)
                .flatten()
                .and_then(|[path, output]| {
                    if std::ptr::eq(row.field, path) {
                        Some("file-info-insert-path")
                    } else if std::ptr::eq(row.field, output) {
                        Some("file-info-insert-destination")
                    } else {
                        None
                    }
                });
            let choose_folder_output = form.entry.choose_folder_insert()
                && !form.editing()
                && choose_folder_output_field(row.field);
            let choose_file_output =
                !form.editing() && choose_file_destination(form.entry, row.field);
            let file_destination_release = choose_file_output
                || (file_info_choice.is_some() && row.field.role == FieldRole::Output);
            let session_destination = form.entry.system_session_insert()
                && !form.editing()
                && crate::catalog::system_session_v1_field()
                    .is_some_and(|field| std::ptr::eq(field, row.field));
            let set_variable_output = form.entry.set_variable_text_insert()
                && lensweft_editor::set_variable_text_fields()
                    .is_some_and(|[_, output]| std::ptr::eq(output, row.field));
            let clipboard_read = form.entry.clipboard_read_insert()
                && crate::catalog::clipboard_read_v1_field()
                    .is_some_and(|field| std::ptr::eq(field, row.field));
            let clipboard_write = form.entry.clipboard_write_insert()
                && crate::catalog::clipboard_write_v1_field()
                    .is_some_and(|field| std::ptr::eq(field, row.field));
            let saved_write_encoding =
                saved_file_write_text_path::encoding_field_for_entry(form.entry)
                    .is_some_and(|field| std::ptr::eq(field, row.field));
            let saved_excel_read = saved_excel_read_destination::field_for_entry(form.entry)
                .is_some_and(|field| std::ptr::eq(field, row.field));
            let saved_rename = form.editing() && form.entry.rename_insert();
            let saved_map = saved_map_destination::field_for_entry(form.entry).is_some();
            let saved_map_input = MapInputRow::for_entry(form.entry).filter(|input| {
                input
                    .canonical_field()
                    .is_some_and(|field| std::ptr::eq(row.field, field))
            });
            let saved_date =
                saved_date_parse::saved_date_parse_destination_field(form.entry).is_some();
            let date_add_choice = (form.insertion_rows() && form.entry.date_add_insert())
                .then(crate::catalog::date_add_v1_fields)
                .flatten()
                .and_then(|[value, _, _, output]| {
                    if std::ptr::eq(row.field, value) {
                        Some("date-add-source-mode")
                    } else if std::ptr::eq(row.field, output) {
                        Some("date-add-destination")
                    } else {
                        None
                    }
                });
            let saved_native_text_mode = row.text_modes.is_some()
                && (saved_date_parse::saved_date_parse_input_field(form.entry)
                    .map(|(_, field)| field)
                    .or_else(|| saved_excel_read_destination::input_field_for_entry(form.entry))
                    .or_else(|| saved_file_write_text_path::text_field_for_entry(form.entry))
                    .or_else(|| {
                        form.editing()
                            .then(|| saved_file_transfer::field(form.entry, row.field))
                            .flatten()
                    })
                    .or_else(|| {
                        form.editing()
                            .then(|| saved_file_list::field(form.entry, row.field))
                            .flatten()
                    })
                    .is_some_and(|canonical| std::ptr::eq(canonical, row.field)));
            let saved_format = saved_format_destination::field_for_entry(form.entry).is_some();
            let saved_file_write_output =
                saved_file_write_text_path::output_field_for_entry(form.entry)
                    .is_some_and(|output| std::ptr::eq(row.field, output));
            let saved_regex_destination = saved_regex_destination::field_for_entry(form.entry)
                .is_some_and(|field| std::ptr::eq(field, row.field));
            let saved_format_values = saved_format_values::field_for_entry(form.entry)
                .is_some_and(|field| std::ptr::eq(field, row.field));
            let saved_parse_json =
                saved_parse_json_destination::field_for_entry(form.entry).is_some();
            let saved_parse_source = saved_parse_json_source::field_for_entry(form.entry)
                .is_some_and(|field| std::ptr::eq(row.field, field));
            let current_refusal = refusal.filter(|&(index, _)| index == i);
            let direct_output =
                !self.file_busy && !form.composing(cx) && form.direct_local_output_current(self, i);
            let local_switch = direct_output
                .then(|| row.new_local.as_ref()?.direct_focus.clone())
                .flatten()
                .filter(|_| row.active_local().is_none() || !row.choices.is_empty());
            let want_local = row.active_local().is_none();
            let local_mode_focus = row.focus.clone();
            let local_keyboard = local_switch.clone();
            let clear_range =
                (i == 0 && !form.composing(cx) && form.optional_range_clear_current(self))
                    .then(|| row.text_modes.as_ref()?.clear_focus.clone())
                    .flatten();
            let clear_keyboard = clear_range.clone();
            let mode_focus = row.focus.clone();
            let display_name = if !direct_output
                && form
                    .rows
                    .iter()
                    .filter(|r| r.field.role == FieldRole::Output)
                    .count()
                    == 1
            {
                field_anatomy::caption(row.field, name, locale)
            } else {
                name
            };
            let mut line = field_anatomy::row()
                .debug_selector(move || format!("r4-config-field-row-{i}"))
                .when_some(clear_keyboard, |line, painted| {
                    line.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, w, c| {
                        if event.keystroke.key == "delete"
                            && event.keystroke.modifiers == gpui::Modifiers::alt()
                            && mode_focus.is_focused(w)
                            && painted.is_rendered(w)
                        {
                            w.prevent_default();
                            c.stop_propagation();
                            if !event.is_held {
                                this.clear_saved_optional_range(&painted, w, c);
                            }
                        }
                    }))
                })
                .when_some(local_keyboard, |line, painted| {
                    line.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, w, c| {
                        let key = if want_local { "n" } else { "e" };
                        if event.keystroke.key != key || event.keystroke.modifiers != gpui::Modifiers::alt()
                            || !local_mode_focus.is_focused(w) || !painted.is_rendered(w)
                        { return; }
                        w.prevent_default();
                        c.stop_propagation();
                        if !event.is_held {
                            this.stage_binding_choice(i, &local_mode_focus, BindingChoiceIntent::LocalDestination(want_local), w, c);
                        }
                    }))
                })
                .when(direct_output, |line| {
                    let title = locale.label(Msg::Source("Result", "Kết quả"));
                    let description = locale.label(if row.choices.is_empty() {
                        Msg::Source("No writable Text data item exists. Create one when adding this action. Workflow inputs never receive results.",
                            "Chưa có mục dữ liệu Text có thể ghi. Tạo mục cục bộ khi thêm hành động. Đầu vào quy trình không nhận kết quả.")
                    } else {
                        Msg::Source("Choose an existing writable Text data item or create one when adding this action. Workflow inputs never receive results.",
                            "Chọn mục dữ liệu Text có thể ghi hoặc tạo mục cục bộ khi thêm hành động. Đầu vào quy trình không nhận kết quả.")
                    });
                    line.child(div().id("r4-save-result-to").debug_selector(|| "r4-save-result-to".into())
                        .role(Role::Heading).aria_level(2).aria_label(title).aria_description(description)
                        .tooltip(super::commands::tip(theme, description))
                        .text_size(px(metrics::CAPTION)).text_color(rgb(theme.muted))
                        .font_weight(FontWeight::SEMIBOLD).child(title))
                })
                .when(show_role_headings, |line| {
                    use properties_sections::Kind;
                    let kind = Kind::from_role(&row.field.role);
                    if i != 0 && Kind::from_role(&form.rows[i - 1].field.role) == kind {
                        return line;
                    }
                    let title = kind.label(locale);
                    line.child(
                        div()
                            .id(("configuration-role-heading", i))
                            .debug_selector(move || format!("configuration-role-heading-{i}"))
                            .role(Role::Heading)
                            .aria_level(2)
                            .aria_label(title)
                            .when(i > 0, |header| {
                                header.border_t_1().border_color(rgb(theme.border)).pt_1()
                            })
                            .text_size(px(metrics::CAPTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.muted))
                            .child(title),
                    )
                })
                .when(!form.editing() || form.rows.len() > 1, |line| {
                    let heading = if browser_target::supports_wait_target_reuse(form.entry) {
                        field_anatomy::property_heading(
                            i, row.field, name, display_name != name, locale, theme,
                            ("r4-field-heading", i).into(), true,
                        )
                        .debug_selector(move || format!("r4-field-heading-{i}"))
                        .when(row.field.required, |heading| {
                            heading.child(
                                div()
                                    .debug_selector(move || format!("r4-field-required-{i}"))
                                    .flex_none()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.danger))
                                    .child("*"),
                            )
                        })
                    } else {
                        field_anatomy::heading(i, row.field, name, display_name, locale, theme)
                    };
                    self.reset_by_key(form, i, line, cx)
                        .child(self.changed_heading(form, i, heading, theme, cx))
                })
                ;
            if let Some(local) = form.saved_local.as_ref().filter(|local| local.active) {
                body = body.child(
                    line.child(self.saved_local_toggle(local, theme, locale, cx))
                        .child(
                            div()
                                .debug_selector(|| "saved-local-name".into())
                                .child(local.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(locale.label(Msg::Source(
                                    "The data item and this output change together when you apply.",
                                    "Mục dữ liệu mới và đầu ra này cùng thay đổi khi bạn áp dụng.",
                                ))),
                        ),
                );
                continue;
            }
            if excel_row == Some(ExcelSessionRow::ClosePolicy)
                || (row.has_choices() && excel_row != Some(ExcelSessionRow::CreateLocal))
            {
                let selected_alias = row.selected().and_then(|(id, _)| {
                    let filter = form.destination_filter.as_deref()?;
                    filter.map_output_aliases.get(id).map(|label| (id, label))
                });
                let choice = row
                    .selected()
                    .map(|(_, name)| {
                        let label = selected_alias.map_or(name, |(_, label)| label);
                        format!("{{{label}}}")
                    })
                    .unwrap_or_else(|| {
                        if row.input.is_some() {
                            locale.label(Msg::FormValue).into()
                        } else {
                            locale.label(Msg::FormVariable).into()
                        }
                    });
                let choice = if excel_row == Some(ExcelSessionRow::ClosePolicy) {
                    locale
                        .label(if row.index == 1 {
                            excel_session_insert::CLOSE_WITHOUT_SAVING
                        } else {
                            Msg::NotSet
                        })
                        .into()
                } else if parse_first_local {
                    locale
                        .label(Msg::Source(
                            "Name a new local JSON data item",
                            "Đặt tên mục dữ liệu JSON cục bộ mới",
                        ))
                        .into()
                } else if let Some(mode) = &row.text_modes {
                    locale
                        .label(match mode.mode {
                            TextMode::Unset => Msg::NotSet,
                            TextMode::Variable => Msg::EaModeVariable,
                            TextMode::Value => Msg::EaModeValue,
                        })
                        .into()
                } else if let Some(local) = row.active_local() {
                    match (local.declaration.ty, locale) {
                        (Scalar::Integer | Scalar::Boolean | Scalar::Json, _) => format!(
                            "{} · {:?}",
                            locale.label(Msg::BindingLocal),
                            local.declaration.ty
                        ),
                        (Scalar::Record, _) => {
                            format!("{} · Record", locale.label(Msg::BindingLocal))
                        }
                        (Scalar::DataTable, _) => {
                            format!("{} · DataTable", locale.label(Msg::BindingLocal))
                        }
                        (Scalar::List, _) => locale.label(Msg::CreateLocalList).into(),
                        (Scalar::BrowserSession, _) => locale
                            .label(Msg::Source(
                                "Create a local BrowserSession",
                                "Tạo BrowserSession cục bộ",
                            ))
                            .into(),
                        (Scalar::Date, _) => locale
                            .label(Msg::Source(
                                "Create local Date data item",
                                "Tạo mục dữ liệu Date cục bộ",
                            ))
                            .into(),
                        (_, Locale::En) => "Create local Text data item".into(),
                        (_, Locale::Vi) => "Tạo mục dữ liệu Text cục bộ".into(),
                    }
                } else if saved_write_encoding
                    || (form.entry.file_write_text_insert()
                        && saved_file_write_text_path::is_encoding_field(row.field))
                {
                    locale
                        .label(saved_file_write_text_path::encoding_label(row.index == 1))
                        .into()
                } else if let Some(option) =
                    CsvReadOption::exact(row.field).filter(|_| !row.options.is_empty())
                {
                    let shown = form
                        .csv_check
                        .as_ref()
                        .and_then(|visit| visit.shown_choice(&form.rows, option, cx))
                        .unwrap_or(row.index);
                    option.choice_label(shown, locale).into()
                } else if let Some(value) =
                    row.option().filter(|_| browser_wait_condition(row.field))
                {
                    browser_condition_title(value, locale).into()
                } else if let Some(value) = row.option() {
                    pure::choice_title(value, locale).into()
                } else if !row.options.is_empty() && row.index == 0 {
                    locale.label(Msg::NotSet).into()
                } else if let Some(collision) = row.collision {
                    locale.label(collision.label(row.index)).into()
                } else if month_boundary_field(row.field) {
                    row.month_boundary()
                        .map(|mode| locale.label(month_boundary_label(mode)))
                        .unwrap_or_else(|| locale.label(Msg::NotSet))
                        .into()
                } else if row.choices.is_empty() {
                    match locale {
                        Locale::En => "No destination · activate to create one",
                        Locale::Vi => "Chưa có mục dữ liệu đích · chọn để tạo mục dữ liệu",
                    }
                    .into()
                } else {
                    choice
                };
                let rename_output = rename_output_field(row.field);
                let pdf_output = pdf_extract_output_field(row.field);
                let collection_output = file_collection_field_action(row.field, 3);
                let zip_output = collection_output == Some(crate::catalog::ZIP_ID);
                let merge_output = collection_output == Some(crate::catalog::PDF_MERGE_ID);
                let filepath_output = rename_output
                    || pdf_output
                    || collection_output.is_some()
                    || csv_write_output
                    || excel_create_output
                    || saved_file_write_output
                    || transfer_output;
                let lookup = row.lookup_destination_scopes.is_some() && !filepath_output;
                let destination_scope = row
                    .selected_date_scope()
                    .or_else(|| row.selected_lookup_scope())
                    .or_else(|| {
                        if !saved_map
                            && !excel_read_output
                            && !saved_excel_read
                            && saved_map_input.is_none()
                            && !saved_date
                            && !saved_format
                            && !saved_format_values
                            && !saved_regex_destination
                            && !saved_parse_json
                            && !saved_parse_source
                            && !session_destination
                            && !choose_folder_output
                            && !choose_file_output
                            && !filepath_output
                            && !file_list_output
                            && !mkdir_output
                            && !unzip_output
                        {
                            return None;
                        }
                        let (id, _) = row.selected()?;
                        let draft = self.document.editable()?;
                        let variables = draft.document().variables();
                        let variable = if file_list_output
                            || unzip_output
                            || mkdir_output
                            || choose_folder_output
                        {
                            present(ActionIdentity {
                                id: form.entry.id,
                                version: form.entry.version,
                            })
                            .ok()?
                            .selected_writable_destination(row.field, variables, id)
                        } else if filepath_output || session_destination || choose_file_output {
                            variables.iter().find(|variable| &variable.id == id)
                        } else if saved_excel_read || excel_read_output {
                            saved_excel_read_destination::writable_destination(
                                row.field, variables, id,
                            )
                        } else if saved_map_input.is_some() {
                            saved_map_destination::workflow_input(row.field, variables, id)
                        } else if saved_parse_source {
                            saved_parse_json_source::candidate(row.field, variables, id)
                        } else if saved_date {
                            saved_date_parse::writable_destination(row.field, variables, id)
                        } else if saved_format_values {
                            saved_format_values::workflow_input(row.field, variables, id)
                        } else if saved_format {
                            saved_format_destination::writable_destination(row.field, variables, id)
                        } else if saved_regex_destination {
                            saved_regex_destination::writable_destination(row.field, variables, id)
                        } else if saved_parse_json {
                            saved_parse_json_destination::writable_destination(
                                row.field, variables, id,
                            )
                        } else {
                            saved_map_destination::writable_destination(row.field, variables, id)
                        }?;
                        binding_relationship(variable, row.field, locale)
                    });
                let saved_scope = (grouped
                    && row.field.role == FieldRole::Output
                    && destination_scope.is_none())
                .then(|| {
                    let (id, _) = row.selected()?;
                    let draft = self.document.editable()?;
                    if form.edit != draft.binding_target() {
                        return None;
                    }
                    let variable = draft.document().variables().iter().find(|v| &v.id == id)?;
                    binding_relationship(variable, row.field, locale)?;
                    if variable.scope == Scope::Local && form.entry.id == "csv.read" {
                        Some(locale.label(Msg::Source("This workflow", "Quy trình này")))
                    } else {
                        field_anatomy::scope_label(variable.scope, locale)
                    }
                })
                .flatten();
                let indeterminate = form.indeterminate_mode(locale, cx);
                let choice = if indeterminate {
                    locale.label(shared_field_edit::MIXED).to_owned()
                } else {
                    choice
                };
                let choice_label =
                    binding_choice_label(name, &choice, destination_scope.or(saved_scope));
                let choice_content = if indeterminate {
                    div()
                        .flex_1()
                        .truncate()
                        .debug_selector(|| "shared-mixed-mode".into())
                        .child(choice)
                } else if let Some(mode) = &row.text_modes {
                    mode_presentation::content(
                        i,
                        locale,
                        mode,
                        mode_has_variables,
                        direct_mode,
                        theme,
                    )
                } else if let Some((id, _)) = selected_alias {
                    saved_map_destination::with_stable_id(
                        choice,
                        id,
                        "map-destination-choice-stable-id".into(),
                    )
                } else {
                    div().flex_1().truncate().child(choice)
                };
                let painted = row.focus.clone();
                let activate = painted.clone();
                let native_month_gesture = (form.entry.id, form.entry.version)
                    == ("date.boundary", 1)
                    && month_boundary_field(row.field)
                    && form
                        .entry
                        .fields()
                        .any(|field| std::ptr::eq(field, row.field));
                let choice_id: ElementId = if saved_rename
                    || transfer_insert
                    || native_month_gesture
                    || excel_row.is_some()
                    || file_info_choice.is_some()
                    || choose_folder_output
                    || form.entry.choose_file_insert()
                    || saved_map_input.is_some()
                    || saved_excel_read
                    || excel_read_insert
                    || extract_insert
                    || file_list_insert
                    || unzip_insert
                    || mkdir_insert
                    || excel_create
                    || saved_regex_destination
                    || saved_file_write_output
                    || saved_write_encoding
                    || saved_parse_source
                    || saved_native_text_mode
                    || date_add_choice.is_some()
                    || date_format_insert
                    || set_variable_output
                    || clipboard_read
                    || clipboard_write
                    || request_output
                    || session_destination
                {
                    (&row.focus).into()
                } else {
                    ("file-choice", i).into()
                };
                let read_text_destination = read_text_destination_field(form.entry, row.field);
                let reveal_choice_ring = compact_file_path
                    || (compact_read_text && read_text_destination)
                    || excel_read_fields
                        .is_some_and(|[_, _, range, _]| std::ptr::eq(range, row.field));
                line = line.child(
                    button(theme, choice_id)
                        .when(log_message_field(form.entry).is_some(), |button| {
                            button.debug_selector(|| "log-message-choice".into())
                        })
                        .when(prior_text_picker::read_text_path(form.entry, row.field), |button| {
                            button.debug_selector(|| "read-text-path-choice".into())
                        })
                        .when(read_text_destination, |button| {
                            button.debug_selector(|| "read-text-destination-choice".into())
                        })
                        .when(form.entry.typed_pure_form(), |b| b.debug_selector(move || format!("pure-choice-{i}")))
                        .relative()
                        .when(!reveal_choice_ring, |button| {
                            button.children(form.exact_control_reveal(&row.focus))
                        })
                        .when(transfer_insert, |button| {
                            button.debug_selector(move || {
                                let row = match i {
                                    0 => "source-choice",
                                    1 => "target-choice",
                                    2 => "collision",
                                    3 => "result",
                                    _ => unreachable!("exact File Transfer rows"),
                                };
                                format!("{transfer_prefix}-{row}")
                            })
                        })
                        .when_some(file_info_choice, |button, selector| {
                            button.debug_selector(move || selector.into())
                        })
                        .when(request_output, |button| {
                            button.debug_selector(|| "request-input-v2-values-destination".into())
                        })
                        .when(clipboard_read, |button| {
                            button.debug_selector(|| "clipboard-read-destination".into())
                        })
                        .when(unzip_insert, |button| {
                            button.debug_selector(move || {
                                match i {
                                    0 => "file-unzip-source-choice",
                                    1 => "file-unzip-folder-choice",
                                    2 => "file-unzip-collision",
                                    3 => "file-unzip-list-destination",
                                    _ => unreachable!("exact Extract Archive rows"),
                                }
                                .into()
                            })
                        })
                        .when(mkdir_insert, |button| {
                            button.debug_selector(move || {
                                if mkdir_output {
                                    "file-mkdir-destination".into()
                                } else {
                                    "file-mkdir-source".into()
                                }
                            })
                        })
                        .when(file_list_insert && i != 1, |button| {
                            button.debug_selector(move || {
                                if i == 0 {
                                    "file-list-folder-choice"
                                } else {
                                    "file-list-files-choice"
                                }
                                .into()
                            })
                        })
                        .when(saved_write_encoding, |button| {
                            button.debug_selector(|| "file-write-text-encoding".into())
                        })
                        .when(saved_parse_source, |button| {
                            button.debug_selector(|| "parse-json-source-choice".into())
                        })
                        .when(excel_read_output, |button| {
                            button.debug_selector(|| "excel-read-file-insert-destination".into())
                        })
                        .when(excel_create && row.field.key == "table", |button| {
                            button.debug_selector(|| "excel-create-file-table".into())
                        })
                        .when(excel_create_output, |button| {
                            button.debug_selector(|| "excel-create-file-destination".into())
                        })
                        .when(csv_write && row.field.key == "table", |button| {
                            button.debug_selector(|| "csv-write-table".into())
                        })
                        .when(csv_write_output, |button| {
                            button.debug_selector(|| "csv-write-destination".into())
                        })
                        .when(row.text_modes.is_some(), |d| {
                            d.debug_selector(move || format!("ea-text-mode-{i}"))
                        })
                        .when(month_boundary_field(row.field), |d| {
                            d.debug_selector(|| "date-boundary-choice".into())
                        })
                        .when(!saved_rename && rename_source_field(row.field), |d| {
                            d.debug_selector(|| "rename-source-input".into())
                        })
                        .when_some(
                            row.collision.and(match form.entry.id {
                                lensweft_catalog::FILE_RENAME_ID => Some("rename-collision-policy"),
                                crate::catalog::PDF_SPLIT_ID => Some("pdf-split-collision-policy"),
                                crate::catalog::PDF_EXTRACT_ID => {
                                    Some("pdf-extract-collision-policy")
                                }
                                crate::catalog::PDF_MERGE_ID => Some("pdf-merge-collision-policy"),
                                crate::catalog::ZIP_ID => Some("zip-collision-policy"),
                                _ => None,
                            }),
                            |d, selector| d.debug_selector(move || selector.into()),
                        )
                        .when(zip_output, |d| {
                            d.debug_selector(|| "zip-file-destination".into())
                        })
                        .when(merge_output, |d| {
                            d.debug_selector(|| "pdf-merge-file-destination".into())
                        })
                        .when(pdf_output, |d| {
                            d.debug_selector(|| "pdf-extract-file-destination".into())
                        })
                        .when(
                            pdf_insert_field_action(row.field, 4)
                                == Some(crate::catalog::PDF_SPLIT_ID),
                            |d| d.debug_selector(|| "pdf-split-list-destination".into()),
                        )
                        .when(rename_output, |d| {
                            d.debug_selector(|| "rename-file-destination".into())
                        })
                        .when(
                            form.entry.confirm_insert() && row.field.role == FieldRole::Output,
                            |d| d.debug_selector(|| "confirm-approval-destination".into()),
                        )
                        .when(set_variable_output, |button| {
                            button.debug_selector(|| "set-variable-text-destination".into())
                        })
                        .when(
                            ((form.entry.id, form.entry.version) == ("data.parse_json", 1)
                                && form.entry.factory_insert_only()
                                && row.field.role == FieldRole::Output)
                                || saved_parse_json_destination::field_for_entry(form.entry)
                                    .is_some_and(|output| std::ptr::eq(output, row.field)),
                            |d| d.debug_selector(|| "parse-json-destination".into()),
                        )
                        .when(choose_file_output || choose_folder_output, |button| {
                            button.debug_selector(|| "resource-choice-destination".into())
                        })
                        .when(session_destination, |button| {
                            button.debug_selector(|| "system-session-destination".into())
                        })
                        .when(
                            extract_insert && row.field.role == FieldRole::Output,
                            |button| {
                                button.debug_selector(|| "extract-json-insert-destination".into())
                            },
                        )
                        .when(
                            saved_extract_json_destination::field_for_entry(form.entry)
                                .is_some_and(|field| std::ptr::eq(field, row.field)),
                            |d| d.debug_selector(|| "extract-json-destination-choice".into()),
                        )
                        .when(
                            saved_set_variable_destination::field_for_entry(form.entry)
                                .is_some_and(|field| std::ptr::eq(field, row.field)),
                            |d| d.debug_selector(|| "saved-set-variable-destination-choice".into()),
                        )
                        .when(
                            (form.entry.id, form.entry.version) == (FORMAT_ID, 1)
                                && form.entry.factory_insert_only()
                                && row.field.role == FieldRole::Input
                                && row.field.key == "values",
                            |d| d.debug_selector(|| "format-values-input".into()),
                        )
                        .when(
                            (form.entry.id, form.entry.version) == (FORMAT_ID, 1)
                                && form.entry.factory_insert_only()
                                && row.field.role == FieldRole::Output,
                            |d| d.debug_selector(|| "format-text-destination".into()),
                        )
                        .when(
                            (form.entry.id, form.entry.version) == (REGEX_ID, 1)
                                && form.entry.factory_insert_only()
                                && row.field.role == FieldRole::Output
                                && row.field.key == "matches",
                            |d| d.debug_selector(|| "regex-insert-matches".into()),
                        )
                        .when(
                            row.date_destination_scopes.is_some() && date_add_choice.is_none(),
                            |d| d.debug_selector(|| "date-boundary-destination".into()),
                        )
                        .when_some(date_add_choice, |button, selector| {
                            button.debug_selector(move || selector.into())
                        })
                        .when(
                            date_format_insert && row.field.role == FieldRole::Output,
                            |button| button.debug_selector(|| "date-format-destination".into()),
                        )
                        .when(lookup, |d| {
                            d.debug_selector(|| "lookup-record-destination".into())
                        })
                        .when(saved_map, |d| {
                            d.debug_selector(|| "map-saved-table-destination".into())
                        })
                        .when(saved_excel_read, |d| {
                            d.debug_selector(|| "excel-read-saved-table-choice".into())
                        })
                        .when_some(saved_map_input.map(MapInputRow::chooser), |d, selector| {
                            d.debug_selector(move || selector.into())
                        })
                        .when(saved_date, |d| {
                            d.debug_selector(|| "date-parse-saved-destination".into())
                        })
                        .when_some(
                            excel_row.map(ExcelSessionRow::selector),
                            |button, selector| button.debug_selector(move || selector.into()),
                        )
                        .when(saved_file_write_output, |button| {
                            button.debug_selector(|| "file-write-saved-destination-choice".into())
                        })
                        .when(saved_format, |d| {
                            d.debug_selector(|| "format-text-destination-choice".into())
                        })
                        .when(saved_format_values, |d| {
                            d.debug_selector(|| "format-record-input-choice".into())
                        })
                        .when(saved_regex_destination, |d| {
                            d.debug_selector(|| "regex-list-destination-choice".into())
                        })
                        .when(
                            (form.entry.id, form.entry.version) == ("data.map_columns", 1)
                                && form.entry.factory_insert_only(),
                            |d| {
                                let field = row.field;
                                d.debug_selector(move || match (&field.role, field.key) {
                                    (FieldRole::Input, "table") => "map-insert-table-input".into(),
                                    (FieldRole::Input, "mapping") => {
                                        "map-insert-mapping-input".into()
                                    }
                                    (FieldRole::Output, "table") => {
                                        "map-insert-table-destination".into()
                                    }
                                    _ => "map-insert-unexpected-row".into(),
                                })
                            },
                        )
                        .w_full()
                        .min_w_0()
                        .px_2()
                        .track_focus(&row.focus)
                        .aria_label(choice_label)
                        .when_some(row.text_modes.as_ref(), |button, mode| {
                            let base = mode_presentation::description(locale, mode, mode_has_variables);
                            let reason = if direct_mode {
                                format!("{base} {}", locale.label(if mode_has_variables {
                                    Msg::Source("Alt+V chooses Value; Alt+B chooses Data.", "Alt+V chọn Giá trị; Alt+B chọn Dữ liệu.")
                                } else {
                                    Msg::Source("Alt+V chooses Value. Alt+B is unavailable until a candidate exists.", "Alt+V chọn Giá trị. Alt+B chưa khả dụng khi không có mục dữ liệu phù hợp.")
                                }))
                            } else {
                                base.to_owned()
                            };
                            button.aria_description(reason.clone())
                                .tooltip(super::commands::tip(theme, &reason))
                                .when(direct_mode, |button| {
                                    let mode_focus = row.focus.clone();
                                    button.aria_keyshortcuts(if mode_has_variables { "Alt+V Alt+B" } else { "Alt+V" })
                                        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, w, c| {
                                            if event.keystroke.modifiers != gpui::Modifiers::alt() || !mode_focus.is_focused(w) {
                                                return;
                                            }
                                            let requested = match event.keystroke.key.as_str() {
                                                "v" => TextMode::Value,
                                                "b" => TextMode::Variable,
                                                _ => return,
                                            };
                                            w.prevent_default();
                                            c.stop_propagation();
                                            if !event.is_held {
                                                this.stage_binding_choice(i, &mode_focus, BindingChoiceIntent::TextMode(requested), w, c);
                                            }
                                        }))
                                })
                        })
                        .when(parse_first_local, |button| {
                            button.aria_description(parse_local_commit)
                        })
                        .when(selected_alias.is_some(), |button| {
                            button.h_auto().min_h(px(metrics::BUTTON)).py_1()
                        })
                        .when(saved_scope.is_some(), |button| button.bg(rgb(theme.selection))
                            .child(Icon::Variable.glyph(theme.accent).flex_none()))
                        .child(choice_content)
                        .when_some(saved_scope, |button, scope| {
                            button
                                .child(div().debug_selector(move || format!("r4-saved-scope-{i}"))
                                    .flex_none().text_size(px(metrics::CAPTION)).child(scope))
                        })
                        .child(field_anatomy::value_mark(true, theme))
                        // These exact choices stage on button release, not repeat.
                        .when(
                            !saved_date
                                && excel_row.is_none()
                                && !saved_excel_read
                                && !saved_rename
                                && !native_month_gesture
                                && date_add_choice.is_none()
                                && !date_format_insert
                                && !saved_native_text_mode
                                && !transfer_insert
                                && !csv_write
                                && !excel_create
                                && !excel_read_insert
                                && saved_map_input.is_none()
                                && !saved_parse_source
                                && !extract_insert
                                && !set_variable_output
                                && !clipboard_read
                                && !clipboard_write
                                && !request_output
                                && !session_destination
                                && !file_list_insert
                                && !choose_folder_output
                                && !file_destination_release
                                && !mkdir_insert
                                && !unzip_insert
                                && !saved_file_write_output
                                && !saved_write_encoding
                                && !saved_regex_destination,
                            |button| {
                                button.key_context("ActivateChoice").on_action(cx.listener(
                                    move |this, _: &ActivateChoice, w, cx| {
                                        this.cycle_binding_choice(i, &activate, w, cx)
                                    },
                                ))
                            },
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.cycle_binding_choice(i, &painted, w, cx)
                        }))
                        .map(|button| {
                            if reveal_choice_ring {
                                // Measure the whole button, including the border inside the ring.
                                div()
                                    .relative()
                                    .flex_none()
                                    .child(button)
                                    .children(form.control_reveal(
                                        &row.focus,
                                        None,
                                        px(metrics::FOCUS * 2.),
                                    ))
                                    .into_any_element()
                            } else {
                                button.into_any_element()
                            }
                        }),
                );
                if let Some(scope) = destination_scope {
                    line = line.child(
                        div()
                            .debug_selector(move || {
                                if transfer_output {
                                    return format!("{transfer_prefix}-result-scope");
                                }
                                if choose_file_output || choose_folder_output {
                                    "resource-choice-destination-scope"
                                } else if file_list_output {
                                    "file-list-files-scope"
                                } else if unzip_output {
                                    "file-unzip-list-destination-scope"
                                } else if mkdir_output {
                                    "file-mkdir-destination-scope"
                                } else if session_destination {
                                    "system-session-destination-scope"
                                } else if excel_create_output {
                                    "excel-create-file-destination-scope"
                                } else if rename_output {
                                    "rename-file-destination-scope"
                                } else if pdf_output {
                                    "pdf-extract-file-destination-scope"
                                } else if zip_output {
                                    "zip-file-destination-scope"
                                } else if merge_output {
                                    "pdf-merge-file-destination-scope"
                                } else if lookup {
                                    "lookup-record-destination-scope"
                                } else if let Some(input) = saved_map_input {
                                    input.scope()
                                } else if excel_read_output {
                                    "excel-read-insert-table-scope"
                                } else if saved_excel_read {
                                    "excel-read-saved-table-scope"
                                } else if saved_map {
                                    "map-saved-table-scope"
                                } else if date_add_choice.is_some() {
                                    "date-add-binding-scope"
                                } else if saved_date {
                                    "date-parse-saved-destination-scope"
                                } else if saved_file_write_output {
                                    "file-write-saved-destination-scope"
                                } else if saved_format {
                                    "format-saved-destination-scope"
                                } else if saved_format_values {
                                    "format-saved-values-scope"
                                } else if saved_regex_destination {
                                    "regex-saved-destination-scope"
                                } else if saved_parse_json {
                                    "parse-json-saved-destination-scope"
                                } else {
                                    "date-boundary-destination-scope"
                                }
                                .into()
                            })
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(scope),
                    );
                }
            } else if let Some(target) = &row.browser_target {
                line = line.child(target.render(form, i, locale, theme, cx));
            } else if row.input.is_none() {
                line = line.child(div().text_color(rgb(theme.danger)).child(
                    if form.entry.typed_pure_form() && row.field.ty == FieldType::Any {
                        locale.label(pure::NO_SCALAR)
                    } else {
                        row.missing_destination(locale)
                    },
                ));
            }
            if let Some(focus) = row.variable_focus() {
                let choice = row
                    .selected()
                    .map(|(_, label)| format!("{{{label}}}"))
                    .unwrap_or_else(|| locale.label(Msg::FormVariable).into());
                let painted = focus.clone();
                let activate = painted.clone();
                let variable_id: ElementId = if (!form.editing()
                    && prior_text_picker::source(form.entry, row.field))
                    || file_list_insert
                    || saved_rename
                    || saved_native_text_mode
                    || excel_create
                    || date_format_insert
                    || excel_read_insert
                    || clipboard_write
                    || form.entry.choose_file_insert()
                {
                    focus.into()
                } else {
                    ("ea-text-variable", i).into()
                };
                line = line.child(
                    button(theme, variable_id)
                        .relative()
                        .children(form.exact_control_reveal(focus))
                        .debug_selector(move || {
                            if file_list_insert {
                                "file-list-pattern-variable".into()
                            } else {
                                format!("ea-text-variable-{i}")
                            }
                        })
                        .w_full()
                        .min_w_0()
                        .px_2()
                        .track_focus(focus)
                        .aria_label(format!("{name} · {choice}"))
                        .child(div().flex_1().truncate().child(choice))
                        .child(field_anatomy::value_mark(true, theme))
                        .when(
                            !csv_write
                                && !saved_rename
                                && !file_list_insert
                                && !excel_create
                                && !excel_read_insert
                                && !saved_native_text_mode
                                && !date_format_insert
                                && !clipboard_write,
                            |button| {
                                button.key_context("ActivateChoice").on_action(cx.listener(
                                    move |this, _: &ActivateChoice, w, cx| {
                                        this.cycle_text_variable(i, &activate, w, cx)
                                    },
                                ))
                            },
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.cycle_text_variable(i, &painted, w, cx)
                        })),
                );
            }
            if let Some(painted) = local_switch {
                let label = locale.label(if want_local {
                    Msg::Source(
                        "New local data item · Alt+N",
                        "Mục dữ liệu cục bộ mới · Alt+N",
                    )
                } else {
                    Msg::Source(
                        "Use existing data item · Alt+E",
                        "Dùng mục dữ liệu có sẵn · Alt+E",
                    )
                });
                let reason = locale.label(if want_local {
                    Msg::Source("Stage a new local Text data item. It is created only when Add succeeds.", "Soạn mục dữ liệu Text cục bộ mới. Mục này chỉ được tạo khi Thêm thành công.")
                } else {
                    Msg::Source("Return to the previous data item, if one was selected. The new local name remains in this form.", "Quay lại Dữ liệu có sẵn đã chọn, nếu có. Tên mục dữ liệu cục bộ mới vẫn được giữ trong biểu mẫu.")
                });
                let click = painted.clone();
                let keyboard = painted.clone();
                line = line.child(
                    button(theme, &painted)
                        .debug_selector(|| "r4-switch-result-destination".into())
                        .track_focus(&painted)
                        .tab_stop(false)
                        .key_context("ActivateChoice")
                        .aria_label(label)
                        .aria_description(reason)
                        .aria_keyshortcuts(if want_local { "Alt+N" } else { "Alt+E" })
                        .tooltip(super::commands::tip(theme, reason))
                        .h(px(24.))
                        .px_2()
                        .min_w_0()
                        .text_size(px(metrics::CAPTION))
                        .child(div().min_w_0().truncate().child(label))
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                            this.stage_binding_choice(
                                i,
                                &keyboard,
                                BindingChoiceIntent::LocalDestination(want_local),
                                w,
                                c,
                            );
                        }))
                        .on_click(cx.listener(move |this, _, w, c| {
                            this.stage_binding_choice(
                                i,
                                &click,
                                BindingChoiceIntent::LocalDestination(want_local),
                                w,
                                c,
                            );
                        })),
                );
            }
            if let Some(painted) = clear_range {
                let label = locale.label(Msg::Source(
                    "Clear binding (Unset)",
                    "Bỏ liên kết (Chưa đặt)",
                ));
                let reason = locale.label(Msg::Source(
                    "Stage an omitted Range, not empty Text. Apply commits; Cancel discards. Switch back to recover the draft. Alt+Delete from the source mode.",
                    "Đặt Vùng thành chưa đặt, không phải Text rỗng. Áp dụng để lưu; Hủy để bỏ qua. Chuyển lại để khôi phục bản nhập. Alt+Delete từ chế độ nguồn.",
                ));
                let click = painted.clone();
                let keyboard = painted.clone();
                line = line.child(
                    div().flex().justify_end().child(
                        button(theme, &painted)
                            .debug_selector(|| "r4-clear-optional-range".into())
                            .track_focus(&painted)
                            .tab_stop(false)
                            .key_context("ActivateChoice")
                            .aria_label(label)
                            .aria_description(reason)
                            .aria_keyshortcuts("Alt+Delete")
                            .tooltip(super::commands::tip(theme, reason))
                            .h(px(24.))
                            .px_2()
                            .min_w_0()
                            .text_size(px(metrics::CAPTION))
                            .child(div().min_w_0().truncate().child(label))
                            .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                                this.clear_saved_optional_range(&keyboard, w, c);
                            }))
                            .on_click(cx.listener(move |this, _, w, c| {
                                this.clear_saved_optional_range(&click, w, c);
                            })),
                    ),
                );
            }
            // Place the one conflict notice beside its causal destination,
            // where a compact form is already focused after the selection.
            if let Some(warning) = prior_warning
                && row.field.role == FieldRole::Output
                && row.field.key == "text"
            {
                line = line.child(
                    div()
                        .id(("r4-prior-text-conflict", i))
                        .debug_selector(|| "r4-prior-text-conflict".into())
                        .role(Role::Status)
                        .aria_label(warning)
                        .text_color(rgb(theme.danger))
                        .text_size(px(metrics::CAPTION))
                        .min_w_0()
                        .whitespace_normal()
                        .child(warning),
                );
            }
            if let Some(local) = row.active_local() {
                line = line.child(
                    div()
                        .relative()
                        .flex_none()
                        .children(form.exact_control_reveal(&local.name.focus_handle(cx)))
                        .debug_selector(move || format!("r4-config-local-name-{i}"))
                        .when(parse_first_local, |input| {
                            input.debug_selector(|| "parse-json-first-local-name".into())
                        })
                        .when(excel_row == Some(ExcelSessionRow::CreateLocal), |input| {
                            input.debug_selector(|| ExcelSessionRow::CreateLocal.selector().into())
                        })
                        .child(local.name.clone()),
                );
            }
            if parse_first_local {
                line = line.child(
                    div()
                        .debug_selector(|| "parse-json-first-local-commit-note".into())
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(parse_local_commit),
                );
            }
            if let Some(projection) = &row.projection {
                line = line.child(projection.render(theme, locale, cx));
            }
            if let Some(input) = row.literal() {
                let editor = div()
                    .id(("binding-literal", i))
                    .relative()
                    .flex_none()
                    .when(saved_csv_read_path_field(form.entry, row.field), |editor| {
                        let full = input.read(cx).value();
                        editor
                            .debug_selector(|| "csv-file-path".into())
                            .when(!full.is_empty(), |editor| {
                                editor.tooltip(super::commands::tip(theme, full))
                            })
                    })
                    .when(
                        prior_text_picker::read_text_path(form.entry, row.field),
                        |editor| {
                            // Keep the single-line keys while the buffer preserves pasted bytes.
                            editor
                                .capture_action(|_: &crate::input::NewLine, _, cx| {
                                    cx.stop_propagation()
                                })
                                .capture_action(|_: &crate::input::PreviousLine, _, cx| {
                                    cx.stop_propagation()
                                })
                                .capture_action(|_: &crate::input::NextLine, _, cx| {
                                    cx.stop_propagation()
                                })
                        },
                    )
                    .children(form.exact_control_reveal(&input.focus_handle(cx)))
                    .when_some(excel_row.map(ExcelSessionRow::selector), |row, selector| {
                        row.debug_selector(move || selector.into())
                    })
                    .when(transfer_insert, |input| {
                        input.debug_selector(move || {
                            let row = if i == 0 {
                                "source-literal"
                            } else {
                                "target-literal"
                            };
                            format!("{transfer_prefix}-{row}")
                        })
                    })
                    .when(unzip_insert, |input| {
                        input.debug_selector(move || {
                            if i == 0 {
                                "file-unzip-source-literal".into()
                            } else {
                                "file-unzip-folder-literal".into()
                            }
                        })
                    })
                    .when(mkdir_insert, |input| {
                        input.debug_selector(|| "file-mkdir-literal".into())
                    })
                    .when(file_list_insert, |input| {
                        input.debug_selector(move || {
                            if i == 0 {
                                "file-list-folder-literal".into()
                            } else {
                                "file-list-pattern-literal".into()
                            }
                        })
                    })
                    .when(
                        form.entry.choose_file_insert()
                            && !form.editing()
                            && crate::catalog::system_choose_file_authoring_fields()
                                .is_some_and(|[filter, _]| std::ptr::eq(filter, row.field)),
                        |row| row.debug_selector(|| "resource-choice-filter".into()),
                    )
                    .when(form.entry.wait_v2_insert(), |row| {
                        row.debug_selector(|| "wait-v2-duration".into())
                    })
                    .child(input.clone());
                line = match self.path_browse_button(form, i, theme, cx) {
                    Some(browse) => line
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .flex_wrap()
                                .items_start()
                                .gap_2()
                                .min_w_0()
                                .child(editor.flex_1().min_w(px(160.)))
                                .child(browse)
                                .children(self.csv_check_button(form, i, theme, cx)),
                        )
                        .children(form.path_browse.note(i, theme))
                        .children(self.csv_check_preview(form, i, theme, cx)),
                    None => line.child(editor),
                };
                if let Some(units) = form
                    .wait_display_units
                    .as_ref()
                    .and_then(|visit| visit.render(self, row, locale, theme, cx))
                {
                    line = line.child(units);
                }
            }
            if i == 1
                && let Some(focus) = &form.format_record_review
                && let Some(record) = self
                    .document
                    .editable()
                    .and_then(|draft| form.staged_format_record(draft))
                && let Some(pin) = DraftPin::current(self)
            {
                let title = locale.label(Msg::Source(
                    "View Record declaration",
                    "Xem khai báo Record",
                ));
                let click = focus.clone();
                let keyboard = focus.clone();
                let pin = Rc::new(pin);
                let key_pin = pin.clone();
                let key_record = record.clone();
                line = line.child(
                    button(theme, focus)
                        .debug_selector(|| "format-record-review".into())
                        .track_focus(focus)
                        .key_context("ActivateChoice")
                        .aria_label(title)
                        .px_2()
                        .child(title)
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                            this.open_staged_format_record(&key_pin, &keyboard, &key_record, w, c);
                        }))
                        .on_click(cx.listener(move |this, _, w, c| {
                            this.open_staged_format_record(&pin, &click, &record, w, c);
                        })),
                );
            }
            if i == 0
                && let Some(summary) = parse_syntax
            {
                line = line.child(
                    div()
                        .id("factory-parse-json-syntax")
                        .debug_selector(|| "factory-parse-json-syntax".into())
                        .role(Role::Status)
                        .aria_label(summary)
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(summary),
                );
            }
            if i == 0
                && let Some(filter) = &form.destination_filter
                && filter.visible_for(row)
            {
                line =
                    line.child(self.destination_filter_field(form, filter, row, locale, theme, cx));
            }
            if let Some(local) = &form.saved_local {
                line = line.child(self.saved_local_toggle(local, theme, locale, cx));
            }
            body = if let Some((_, reason)) = current_refusal {
                body.child(
                    line.child(inline_configuration_refusal::field_refusal(
                        i, reason, theme,
                    ))
                    .id(("configuration-refused-row", i))
                    .role(Role::Group)
                    .aria_label(name)
                    .aria_description(reason),
                )
            } else {
                body.child(line)
            };
        }
        let body = body.children(form.batch_preview(self, locale, theme, cx));
        if batch {
            shared_field_edit::scroll_body(body, &form.scroll, theme, cx).into_any_element()
        } else {
            body.into_any_element()
        }
    }

    pub(super) fn edit_every_field(
        &mut self,
        entry: &'static Entry,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_fields(entry, FormMode::All, restore, window, cx);
    }

    fn step_header(
        &self,
        draft: &Draft,
        entry: &'static Entry,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        configuration_header::Header {
            entry,
            authored: draft
                .selected_node()
                .map(|node| draft.localized_title(node, locale)),
            locale,
            theme,
            surface: "r4-properties",
            compact: false,
            step_below: true,
            step: draft
                .selected
                .as_ref()
                .and_then(|id| prior_text_picker::position(draft, id)),
            identity: ElementId::Name(
                format!(
                    "properties-action-header-{:p}-{}-{}-{}-{}",
                    Rc::as_ptr(&self.document_session),
                    draft.document().revision(),
                    draft.selected.as_ref().map_or("", Id::as_str),
                    locale.name(),
                    theme.panel
                )
                .into(),
            ),
            show_tip: !self.blocked(cx),
        }
        .render()
    }

    /// The head of Properties: the chosen step, or the workflow without one.
    pub(super) fn step_title(&self, draft: &Draft, theme: Theme, cx: &Context<Self>) -> AnyElement {
        let locale = self.locale;
        let Some(node) = draft.selected_node() else {
            return self.flow_title(draft, theme).into_any_element();
        };
        let entry = match node {
            _ if super::log_parts::editing_parts(draft).is_some() => Some(&crate::catalog::LOG),
            Node::Action {
                action: action @ Action::Catalog(_),
                ..
            } => crate::catalog::registered_entry(action.id(), action.version())
                .or_else(|| binding_entry(action)),
            _ => None,
        };
        let header = match entry {
            Some(entry) => self.step_header(draft, entry, theme, cx).into_any_element(),
            None => {
                let tone = theme.tone(super::node_family(node));
                let title = draft.localized_title(node, locale).to_owned();
                div()
                    .id("properties-step-header")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(title.clone())
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_none()
                            .size(px(28.))
                            .rounded(px(metrics::CONTROL_RADIUS))
                            .bg(rgb(tone.fill))
                            .child(super::node_icon(node).glyph(tone.ink)),
                    )
                    .child(
                        div().min_w_0().flex_1().child(
                            div()
                                .line_clamp(2)
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        ),
                    )
                    .into_any_element()
            }
        };
        div()
            .flex()
            .items_start()
            .gap_1()
            .min_w_0()
            .child(div().flex_1().min_w_0().child(header))
            .children(self.step_menu_button(draft, theme, cx))
            .into_any_element()
    }

    /// A word only when this version cannot run the step, and its details
    /// while they are open. Its name is in the head of the panel.
    pub(super) fn step_notes(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let support = draft
            .selected_node()
            .map(|node| library::RunSupport::of_node(draft.document(), node))
            .filter(|support| !support.runs());
        let support = support.map(|support| support.line(theme, self.locale).into_any_element());
        let details = self.step_details(draft, theme, cx);
        let details = details.map(|details| details.into_any_element());
        support.into_iter().chain(details).collect()
    }

    /// Puts a variable in the place of the words of a message.
    pub(super) fn log_source_button(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (choose, caption) =
            self.choose_log_source(button(theme, "log-message-source"), draft, cx)?;
        Some(
            choose
                .size(px(28.))
                .p_0()
                .justify_center()
                .aria_label(caption)
                .tooltip(super::commands::tip(theme, caption))
                .child(Icon::Variable.glyph(theme.muted)),
        )
    }

    /// The field of a message that a variable holds.
    pub(super) fn log_source_field(
        &self,
        draft: &Draft,
        variable: Option<&Variable>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (choose, caption) = self.choose_log_source(
            field_anatomy::named_property_control(theme, "log-message-source"),
            draft,
            cx,
        )?;
        let name = variable.map_or_else(
            || self.locale.label(Msg::BindingUnavailable).to_owned(),
            |variable| variable_label(variable, &name_counts(draft.document().variables())),
        );
        Some(
            choose
                .w_full()
                .min_w_0()
                .px_2()
                .aria_label(format!("{caption}: {name}"))
                .child(field_anatomy::held(
                    name,
                    variable.map(|variable| variable.ty),
                    theme,
                ))
                .child(field_anatomy::value_mark(true, theme)),
        )
    }

    fn choose_log_source(
        &self,
        control: Stateful<Div>,
        draft: &Draft,
        cx: &Context<Self>,
    ) -> Option<(Stateful<Div>, &'static str)> {
        let target = draft.binding_target()?;
        let field = log_message_field(&crate::catalog::LOG)?;
        let selected = draft.selected_node()?;
        let caption = self
            .locale
            .label(Msg::Source("Choose message source", "Chọn nguồn tin nhắn"));
        if !matches!(selected, Node::Action { action, .. } if action.id() == crate::catalog::LOG.id)
        {
            return None;
        }
        let focus = self.file_focus[0].clone();
        let handle = focus.clone();
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let open = move |this: &mut Self, w: &mut Window, c: &mut Context<Self>| {
            if !this.blocked(c)
                && handle.is_rendered(w)
                && pin.matches(this)
                && this
                    .document
                    .editable()
                    .and_then(Draft::binding_target)
                    .as_ref()
                    == Some(&target)
            {
                this.edit_fields(
                    &crate::catalog::LOG,
                    FormMode::Single(field),
                    handle.clone(),
                    w,
                    c,
                );
            }
        };
        let activate = open.clone();
        Some((
            control
                .debug_selector(|| "log-message-source".into())
                .track_focus(&focus)
                .key_context("ActivateChoice")
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| activate(this, w, c)))
                .on_click(cx.listener(move |this, _, w, c| {
                    c.stop_propagation();
                    open(this, w, c);
                })),
            caption,
        ))
    }

    pub(super) fn binding_properties(
        &self,
        draft: &Draft,
        entry: &'static Entry,
        bindings: &Bindings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pb_3()
            .children(self.step_notes(draft, theme, cx));
        #[cfg(all(test, target_os = "linux"))]
        if csv_step::eligible(draft) {
            panel = panel
                .child(locale.label(Msg::FormLocalTest))
                .child(self.step_controls(draft, theme, cx));
        }
        let names = name_counts(draft.document().variables());
        let mut previous_group = None;
        for (i, field) in entry.fields().enumerate() {
            if entry.id == crate::catalog::BROWSER_WAIT_ID && !field.required {
                // Condition and expected text must be edited together. This
                // also keeps the six-field descriptor within the Properties focus slots.
                let caption = locale.label(Msg::Source("Edit wait options", "Sửa tùy chọn chờ"));
                let focus = self.file_focus[i].clone();
                let restore = focus.clone();
                let pin = DraftPin::for_draft(&self.document_session, draft);
                let selected = draft.selected.clone();
                let open =
                    move |studio: &mut Studio, window: &mut Window, cx: &mut Context<Studio>| {
                        if !studio.blocked(cx)
                            && pin.matches(studio)
                            && studio
                                .document
                                .editable()
                                .is_some_and(|draft| draft.selected == selected)
                        {
                            studio.edit_fields(entry, FormMode::All, restore.clone(), window, cx);
                            if let Some(Picker {
                                phase: Phase::Bindings(form),
                                ..
                            }) = &studio.picker
                            {
                                form.focus_refused_row(i, window, cx);
                            }
                        }
                    };
                let key = open.clone();
                panel = panel.child(
                    button(theme, "browser-wait-options")
                        .debug_selector(|| "browser-wait-options".into())
                        .track_focus(&focus)
                        .anchor_scroll(Some(self.binding_scroll.fields[i].clone()))
                        .key_context("ActivateChoice")
                        .child(caption)
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, cx| key(s, w, cx)))
                        .on_click(cx.listener(move |s, _, w, cx| open(s, w, cx))),
                );
                for option in entry.fields().skip(i) {
                    let (value, _) = binding_display(
                        option,
                        bindings,
                        draft.document().variables(),
                        &names,
                        locale,
                    );
                    panel = panel.child(
                        field_anatomy::row()
                            .child(div().child(label(option, locale)))
                            .child(field_anatomy::held(value, None, theme)),
                    );
                }
                break;
            }
            let group = properties_sections::Kind::from_role(&field.role);
            if previous_group != Some(group) {
                panel = panel.child(properties_sections::heading(i, group, locale, theme));
                previous_group = Some(group);
            }
            let prior = bindings.inputs.get(field.key).and_then(|input| {
                let Input::Variable(id) = input else {
                    return None;
                };
                let variable = draft
                    .document()
                    .variables()
                    .iter()
                    .find(|v| v.id == *id && v.scope != Scope::Input)?;
                let hint = prior_text_picker::saved_source(draft, entry, field, variable, locale)?;
                Some((
                    format!("{{{}}}", variable_label(variable, &names)),
                    Some(hint),
                ))
            });
            let (value, relationship) = prior.unwrap_or_else(|| {
                if entry.http_get() && web::field(field, "connection") {
                    return (self.web_connection_summary(bindings), None);
                }
                if let Some(option) = CsvReadOption::exact(field) {
                    let value = bindings.inputs.get(field.key);
                    if !matches!(value, Some(Input::Variable(_))) {
                        return (option.caption(value, locale).to_owned(), None);
                    }
                }
                binding_display(
                    field,
                    bindings,
                    draft.document().variables(),
                    &names,
                    locale,
                )
            });
            let name = label(field, locale);
            let accessible = binding_choice_label(name, &value, relationship.as_deref());
            let literal_csv_path = saved_csv_read_path_field(entry, field)
                && matches!(bindings.inputs.get(field.key), Some(Input::FilePath(_)));
            let visible = if literal_csv_path {
                crate::input::path_summary(&value)
            } else {
                value.clone()
            };
            let bound_caption = relationship.is_some();
            let unavailable = !bound_caption
                && (bindings.outputs.contains_key(field.key) && field.role == FieldRole::Output
                    || field.role == FieldRole::Input
                        && matches!(bindings.inputs.get(field.key), Some(Input::Variable(_))));
            let holds = bound_caption
                .then(|| bound_type(bindings, field, draft.document().variables()))
                .flatten();
            let visible = if bound_caption {
                field_anatomy::bare(&visible).to_owned()
            } else {
                visible
            };
            let value_label = field_anatomy::held(visible, holds, theme);
            // The extra visible text is only the already-admitted declaration
            // caption and scope, never a literal, path or inspected value.
            let value_label =
                if let (Some(_), Some(node)) = (&relationship, draft.selected.as_ref()) {
                    let tip_text = accessible.clone();
                    value_label
                        .id(format!(
                            "properties-bound-caption-{:p}-{}-{}-{i}-{}-{}",
                            Rc::as_ptr(&self.document_session),
                            draft.document().revision(),
                            node.as_str(),
                            locale.name(),
                            theme.panel,
                        ))
                        // The Picker keeps Properties painted beneath it. Keep the
                        // owner identity but withdraw its tooltip builder so GPUI
                        // clears any visible or pending tooltip without a mouse move.
                        .when(!self.blocked(cx), move |label| {
                            label.hoverable_tooltip(move |_, app| {
                                app.new(|_| rail::RailTip::binding(tip_text.clone(), theme))
                                    .into()
                            })
                        })
                        .into_any_element()
                } else {
                    value_label.into_any_element()
                };
            let open = move |this: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                if entry.http_get() {
                    this.edit_all_at(entry, i, w, c);
                    return;
                }
                this.open_property_field(
                    entry,
                    FormMode::Single(field),
                    field,
                    this.file_focus[i].clone(),
                    w,
                    c,
                );
            };
            let field_row = field_anatomy::row()
                .debug_selector(move || format!("r4-property-row-{i}"))
                .child(field_anatomy::property_heading(
                    i,
                    field,
                    name,
                    entry
                        .fields()
                        .filter(|f| f.role == FieldRole::Output)
                        .count()
                        == 1,
                    locale,
                    theme,
                    ElementId::Name(
                        format!(
                            "properties-field-heading-{:p}-{}-{}-{i}-{}-{}",
                            Rc::as_ptr(&self.document_session),
                            draft.document().revision(),
                            draft.selected.as_ref().map_or("", Id::as_str),
                            locale.name(),
                            theme.panel
                        )
                        .into(),
                    ),
                    !self.blocked(cx),
                ))
                .child(match self.inline_editor(i, name, theme, cx) {
                    Some(editor) => editor,
                    None => self
                        .follow_inline_press(
                            properties_sections::section_keys(
                                field_anatomy::property_control(theme, i)
                                    .debug_selector(move || format!("file-edit-{i}"))
                                    .w_full()
                                    .min_w_0()
                                    .when(unavailable, |row| {
                                        row.border_color(rgb(theme.danger))
                                            .child(Icon::Warning.glyph(theme.danger).flex_none())
                                    })
                                    .track_focus(&self.file_focus[i])
                                    .anchor_scroll(Some(self.binding_scroll.fields[i].clone()))
                                    .px_2()
                                    .key_context("ActivateChoice")
                                    .aria_label(accessible)
                                    .when(literal_csv_path && !self.blocked(cx), |control| {
                                        control.tooltip(super::commands::tip(theme, &value))
                                    })
                                    .child(value_label)
                                    .child(field_anatomy::value_mark(bound_caption, theme))
                                    .on_action(cx.listener(
                                        move |this, _: &ActivateChoice, w, cx| open(this, w, cx),
                                    ))
                                    .on_click(cx.listener(move |this, _, w, cx| open(this, w, cx))),
                                self,
                                draft,
                                entry,
                                i,
                                cx,
                            ),
                            open,
                            cx,
                        )
                        .into_any_element(),
                });
            panel = panel
                .child(field_row)
                .children(self.declaration_return_button(draft, entry, i, theme, cx));
        }
        #[cfg(all(test, target_os = "linux"))]
        if draft.step.is_some() {
            return panel;
        }
        panel.when(entry.id == "csv.read" && entry.version == 1, |panel| {
            panel.children(
                draft
                    .selected
                    .as_ref()
                    .map(|step| self.step_rows(step, theme, self.row_height())),
            )
        })
    }

    pub(super) fn saved_date_format_pattern_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let variables = draft.document().variables();
        let route = |input| saved_date_parse::saved_date_parse_binding(action, variables, input);
        let (entry, pattern) = route(saved_date_parse::SavedDateParseInput::DateFormatPattern)?;
        let mut fields =
            vec![SavedField::new(pattern).open(Some(entry), "edit-date-format-pattern", 1)];
        if let Some((entry, value)) = route(saved_date_parse::SavedDateParseInput::DateFormatValue)
        {
            fields.push(SavedField::new(value).open(Some(entry), "edit-date-format-value", 0));
        }
        self.saved_fields(draft, fields, theme, cx)
    }

    pub(super) fn saved_date_parse_input_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let variables = draft.document().variables();
        // The donor exposes Source only inside the existing exact Format projection.
        let (entry, format) = saved_date_parse::saved_date_parse_format(action, variables)?;
        let mut fields = vec![
            SavedField::new(format).open(Some(entry), "edit-date-parse-format", 1),
            SavedField::new(crate::catalog::date_parse_v1_fields()?[2]).own(
                self.saved_date_parse_timezone_summary(draft, action, theme)
                    .map(IntoElement::into_any_element),
            ),
        ];
        if let Some((entry, source)) = saved_date_parse::saved_date_parse_binding(
            action,
            variables,
            saved_date_parse::SavedDateParseInput::Source,
        ) {
            fields.push(SavedField::new(source).open(Some(entry), "edit-date-parse-source", 0));
        }
        if let Some((entry, destination)) =
            saved_date_parse::saved_date_parse_destination(action, variables)
        {
            fields.push(SavedField::new(destination).open(
                Some(entry),
                "edit-date-parse-destination",
                2,
            ));
        } else if let Some((destination, _)) =
            saved_date_parse::saved_date_parse_singleton_destination(action, variables)
        {
            fields.push(
                SavedField::new(destination)
                    .name(self.locale.label(saved_date_parse::DESTINATION_LABEL))
                    .passive("saved-date-parse-output-passive"),
            );
        }
        self.saved_fields(draft, fields, theme, cx)
    }

    pub(super) fn saved_excel_read_destination_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (field, _) = saved_excel_read_destination::current(draft)?;
        let mut fields = vec![
            SavedField::new(field)
                .name(self.locale.label(saved_excel_read_destination::LABEL))
                .passive("excel-read-saved-table-declaration")
                .open(
                    saved_excel_read_destination::editable(draft).map(|(entry, _)| entry),
                    "edit-excel-read-destination",
                    0,
                ),
        ];
        for input in [
            saved_excel_read_destination::SavedInput::Worksheet,
            saved_excel_read_destination::SavedInput::Range,
            saved_excel_read_destination::SavedInput::Path,
        ] {
            let Some((field, prior)) = input.current(draft) else {
                continue;
            };
            // Passive metadata only. An unrelated field never renders source text.
            let mode = match prior {
                Some(Input::Text(text)) if text.is_empty() => Msg::EmptyText,
                Some(Input::Text(_) | Input::FilePath(_)) => Msg::EaModeValue,
                Some(Input::Variable(_)) => Msg::EaModeVariable,
                None => Msg::NotSet,
                Some(_) => continue,
            };
            fields.push(
                SavedField::new(field)
                    .name(self.locale.label(input.label()))
                    .value(self.locale.label(mode))
                    .passive(input.mode_selector())
                    .open(
                        input.editable(draft).map(|(entry, _)| entry),
                        input.selector(),
                        input.slot(),
                    ),
            );
        }
        self.saved_fields(draft, fields, theme, cx)
    }

    pub(super) fn saved_map_columns_destination_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let destination = saved_map_destination::current(draft);
        let output = destination.map_or(crate::catalog::map_columns_v1_fields()?[2], |(_, f)| f);
        let mut fields = vec![
            SavedField::new(output)
                .name(self.locale.label(saved_map_destination::LABEL))
                .open(
                    destination.map(|(entry, _)| entry),
                    "edit-map-columns-destination",
                    0,
                ),
        ];
        for input in [MapInputRow::Source, MapInputRow::Mapping] {
            if let Some((field, _)) = input.current(draft) {
                let (selector, slot) = input.editor();
                fields.push(
                    SavedField::new(field)
                        .name(self.locale.label(input.label()))
                        .passive(input.disclosure())
                        .open(
                            input.editable(draft).map(|(entry, _)| entry),
                            selector,
                            slot,
                        ),
                );
            }
        }
        if destination.is_none() && fields.len() == 1 {
            return None;
        }
        self.saved_fields(draft, fields, theme, cx)
    }

    pub(super) fn saved_format_destination_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let current = saved_format_destination::current(draft)?;
        let output =
            SavedField::new(current.field).name(self.locale.label(saved_format_destination::LABEL));
        let mut fields = vec![if current.has_alternative {
            let (entry, _) = saved_format_destination::editable(draft)?;
            output.open(Some(entry), "edit-text-format-output", 0)
        } else {
            output.passive("saved-format-output-passive")
        }];
        if let Some((entry, template)) = saved_format_template::editable(draft) {
            fields.push(SavedField::new(template).open(
                Some(entry),
                "edit-text-format-template",
                1,
            ));
        }
        if let Some(current) = saved_format_values::current(draft) {
            let values =
                SavedField::new(current.field).name(self.locale.label(saved_format_values::LABEL));
            fields.push(if current.has_alternative {
                values.open(
                    saved_format_values::editable(draft).map(|(entry, _)| entry),
                    "edit-text-format-values",
                    2,
                )
            } else {
                values.passive("saved-format-values-passive")
            });
        }
        self.saved_fields(draft, fields, theme, cx)
    }

    pub(super) fn saved_request_input_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        saved_request_input::properties(self, draft, theme, cx)
    }

    pub(super) fn saved_parse_json_source_property(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let saved = saved_parse_json_source::current(draft)?;
        let entry = saved_parse_json_source::editable(draft).map(|(entry, _)| entry);
        let row = SavedField::new(saved.field)
            .name(self.locale.label(saved_parse_json_source::LABEL))
            .passive("saved-parse-json-source")
            .open(entry, "edit-saved-parse-json-source", 1);
        self.saved_field_row(draft, self.selected_entry(draft)?, 1, row, theme, cx)
    }

    pub(super) fn saved_parse_json_destination_property(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (field, _) = saved_parse_json_destination::current(draft)?;
        let entry = saved_parse_json_destination::editable(draft).map(|(entry, _)| entry);
        let row = SavedField::new(field)
            .name(self.locale.label(saved_parse_json_destination::LABEL))
            .passive("saved-parse-json-destination")
            .open(entry, "edit-saved-parse-json-destination", 0);
        self.saved_field_row(draft, self.selected_entry(draft)?, 0, row, theme, cx)
    }

    pub(super) fn saved_extract_json_destination_button(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let field = saved_extract_json_destination::editable(draft)?;
        self.pinned_saved_field_button(draft, field, "edit-extract-json-destination", 0, theme, cx)
    }

    pub(super) fn saved_set_variable_text_destination_property(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (field, _) = saved_set_variable_destination::current(draft)?;
        let entry = saved_set_variable_destination::editable(draft).map(|(entry, _)| entry);
        let row = SavedField::new(field)
            .name(self.locale.label(saved_set_variable_destination::LABEL))
            .passive("saved-set-variable-text-destination")
            .open(entry, "edit-set-variable-text-destination", 0);
        let literal = saved_set_variable_destination::editable_literal(draft).and_then(
            |(entry, field, _)| {
                self.pinned_saved_field_button(
                    draft,
                    (entry, field),
                    "edit-set-variable-text-literal",
                    1,
                    theme,
                    cx,
                )
            },
        );
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.saved_field_row(
                    draft,
                    self.selected_entry(draft)?,
                    0,
                    row,
                    theme,
                    cx,
                )?)
                .children(literal)
                .into_any_element(),
        )
    }

    fn pinned_saved_field_control(
        &self,
        draft: &Draft,
        (entry, field): (&'static Entry, &'static Field),
        selector: &'static str,
        slot: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let target = draft.binding_target()?;
        let pin = Rc::new(DraftPin::for_draft(&self.document_session, draft));
        let handle = self.file_focus[slot].clone();
        let parse_source = saved_parse_json_source::field_for_entry(entry)
            .is_some_and(|canonical| std::ptr::eq(canonical, field));
        let saved_write_path = saved_file_write_text_path::field_for_entry(entry)
            .is_some_and(|canonical| std::ptr::eq(canonical, field));
        let saved_write_text = saved_file_write_text_path::text_field_for_entry(entry)
            .is_some_and(|canonical| std::ptr::eq(canonical, field));
        let saved_write_output = saved_file_write_text_path::output_field_for_entry(entry)
            .is_some_and(|canonical| std::ptr::eq(canonical, field));
        let saved_write_encoding = saved_file_write_text_path::encoding_field_for_entry(entry)
            .is_some_and(|canonical| std::ptr::eq(canonical, field));
        let saved_set_literal = saved_set_variable_destination::literal_for_entry(entry)
            .is_some_and(|canonical| std::ptr::eq(canonical, field));
        let saved_rename = saved_rename::RowKind::for_field(entry, field).is_some();
        let saved_transfer = saved_file_transfer::field(entry, field).is_some();
        let saved_list = saved_file_list::field(entry, field).is_some();
        let request_input = saved_request_input::owns_field(entry, field);
        let native_release = saved_rename
            || saved_transfer
            || saved_list
            || request_input
            || parse_source
            || saved_set_literal
            || saved_excel_read_destination::field_for_entry(entry)
                .or_else(|| saved_excel_read_destination::input_field_for_entry(entry))
                .is_some_and(|canonical| std::ptr::eq(canonical, field))
            || saved_write_encoding
            || saved_write_text
            || saved_write_output
            || saved_map_destination::input_field_for_entry(entry)
                .or_else(|| saved_format_values::field_for_entry(entry))
                .or_else(|| saved_regex_input::field_for_entry(entry))
                .or_else(|| saved_regex_destination::field_for_entry(entry))
                .or_else(|| saved_file_write_text_path::field_for_entry(entry))
                .is_some_and(|canonical| std::ptr::eq(canonical, field))
            || saved_date_parse::saved_date_parse_input_field(entry)
                .is_some_and(|(_, canonical)| std::ptr::eq(canonical, field))
            || saved_date_parse::saved_date_parse_destination_field(entry)
                .is_some_and(|canonical| std::ptr::eq(canonical, field));
        let button_id: ElementId = if native_release {
            let node = draft.selected.as_ref()?;
            format!(
                "{selector}-{:p}-{}-{:?}-{}",
                Rc::as_ptr(&pin.session),
                pin.revision,
                pin.orientation,
                node.as_str()
            )
            .into()
        } else {
            selector.into()
        };
        let open = {
            let handle = handle.clone();
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                if this.blocked(cx)
                    || ((parse_source
                        || saved_set_literal
                        || saved_rename
                        || saved_transfer
                        || saved_list
                        || request_input
                        || saved_write_path
                        || saved_write_text
                        || saved_write_output
                        || saved_write_encoding)
                        && (this.binding_lens.is_some()
                            || this.variables.is_some()
                            || this.test_panel.is_some()
                            || this.live_presentation.is_some()
                            || this.debugger.is_some()))
                    || !this.show_panel(Panel::Properties, window)
                    || !handle.is_rendered(window)
                    || !pin.matches(this)
                    || this
                        .document
                        .editable()
                        .and_then(Draft::binding_target)
                        .as_ref()
                        != Some(&target)
                {
                    return;
                }
                this.open_property_field(
                    entry,
                    FormMode::Single(field),
                    field,
                    handle.clone(),
                    window,
                    cx,
                );
            }
        };
        let activate = open.clone();
        // That press has itself moved the revision, so the pin above is spent.
        // The form still checks the selected step and field.
        let follow = {
            let handle = handle.clone();
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                if !this.blocked(cx) {
                    let mode = FormMode::Single(field);
                    this.open_property_field(entry, mode, field, handle.clone(), window, cx);
                }
            }
        };
        let caption = if parse_source {
            self.locale.label(Msg::Source(
                "Change workflow input",
                "Đổi đầu vào quy trình",
            ))
        } else {
            form_label(entry, field, self.locale)
        };
        Some(
            self.follow_inline_press(
                field_anatomy::named_property_control(theme, button_id)
                    .debug_selector(move || selector.into())
                    .w_full()
                    .min_w_0()
                    .when(!native_release, |button| {
                        button.key_context("ActivateChoice").on_action(
                            cx.listener(move |this, _: &ActivateChoice, w, cx| {
                                activate(this, w, cx)
                            }),
                        )
                    })
                    .track_focus(&handle)
                    .anchor_scroll(Some(self.binding_scroll.fields[slot].clone()))
                    .px_2()
                    .aria_label(caption)
                    .on_click(cx.listener(move |this, click, w, cx| {
                        if native_release
                            && let gpui::ClickEvent::Keyboard(key) = click
                            && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                        {
                            return;
                        }
                        open(this, w, cx)
                    })),
                follow,
                cx,
            ),
        )
    }

    pub(super) fn edit_fields(
        &mut self,
        entry: &'static Entry,
        mode: FormMode,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.is_some() {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if let (FormMode::Single(requested), Some(output)) = (
            mode,
            saved_file_write_text_path::output_field_for_entry(entry),
        ) && std::ptr::eq(requested, output)
            && saved_file_write_text_path::editable_output(draft)
                .is_none_or(|current| !std::ptr::eq(output, current))
        {
            return;
        }
        let file_write_all = matches!(mode, FormMode::All)
            && saved_file_write_text_path::all_fields(entry).is_some();
        if file_write_all && !saved_file_write_text_path::all_current(draft, entry) {
            return;
        }
        let request_input = entry.request_input_insert();
        if request_input
            && saved_request_input::selected_field(entry, mode)
                .is_none_or(|field| !saved_request_input::editable(draft, entry, field))
        {
            return;
        }
        let saved_list = entry.file_list_insert();
        if saved_list
            && !matches!(mode, FormMode::Single(field) if saved_file_list::editable(draft, entry, field))
        {
            return;
        }
        let saved_transfer = entry.file_transfer_insert();
        if saved_transfer
            && !matches!(mode, FormMode::Single(field) if saved_file_transfer::editable(draft, entry, field))
        {
            return;
        }
        let saved_rename = entry.rename_insert();
        if saved_rename
            && !matches!(mode, FormMode::Single(field) if saved_rename::editable(draft, entry, field))
        {
            return;
        }
        let saved_extract = saved_extract_json_destination::field_for_entry(entry);
        if let Some(exact) = saved_extract
            && (!ui::studio_kit_ready(cx)
                || !matches!(mode, FormMode::Single(field) if std::ptr::eq(field, exact))
                || saved_extract_json_destination::editable(draft).is_none_or(
                    |(current, field)| !std::ptr::eq(current, entry) || !std::ptr::eq(field, exact),
                ))
        {
            return;
        }
        let saved_set_literal = saved_set_variable_destination::literal_for_entry(entry);
        if let Some(exact) = saved_set_literal
            && (!matches!(mode, FormMode::Single(field) if std::ptr::eq(field, exact))
                || saved_set_variable_destination::editable_literal(draft).is_none_or(
                    |(current, field, _)| {
                        !std::ptr::eq(current, entry) || !std::ptr::eq(field, exact)
                    },
                ))
        {
            return;
        }
        let saved_set_variable = saved_set_variable_destination::field_for_entry(entry);
        if let Some(exact) = saved_set_variable
            && (!matches!(mode, FormMode::Single(field) if std::ptr::eq(field, exact))
                || saved_set_variable_destination::editable(draft).is_none_or(
                    |(current, field)| !std::ptr::eq(current, entry) || !std::ptr::eq(field, exact),
                ))
        {
            return;
        }
        self.open_picker(
            draft.target_after_selection(),
            Some(restore),
            true,
            window,
            cx,
        );
        self.configure_bindings(entry, mode, window, cx);
        if (file_write_all
            || saved_transfer
            || saved_list
            || saved_rename
            || request_input
            || saved_extract.is_some()
            || saved_set_variable.is_some()
            || saved_set_literal.is_some())
            && self.picker.as_ref().is_some_and(Picker::searching)
        {
            // A private output opener must never fall back to generic search.
            self.close_picker(window, cx);
        }
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "binding_form_test.rs"]
mod tests;

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "file_form/excel_session_authoring_test.rs"]
mod excel_session_authoring_test;
