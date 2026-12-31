//! Edit All for a saved step whose Action is otherwise offered for insertion.
//! The form reuses the insertion rows, seeded with what the step holds, and
//! submits through the insertion validator as one whole-step edit. The list
//! names only Actions the Editor already admits for a whole saved edit; it adds
//! no binding mode, declaration or execution authority.
use super::*;
use crate::catalog::{EXTRACT_JSON_ID, SET_VARIABLE_ID, registered_entry};

const ACTIONS: [(&str, u32); 17] = [
    ("date.add", 1),
    ("date.format", 1),
    ("date.parse", 1),
    (FORMAT_ID, 1),
    (REGEX_ID, 1),
    (SET_VARIABLE_ID, 1),
    ("data.map_columns", 1),
    ("data.parse_json", 1),
    (EXTRACT_JSON_ID, 1),
    ("file.write_text", 1),
    (FILE_INFO_ID, 1),
    (BUSINESS_ID, 1),
    (ENVIRONMENT_ID, 1),
    (NOTIFY_ID, 1),
    (crate::catalog::CLIPBOARD_READ_ID, 1),
    (crate::catalog::CLIPBOARD_WRITE_ID, 1),
    (
        lensweft_catalog::SYSTEM_WAIT_ID,
        lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
    ),
];

/// The library registration only, never a private saved-field entry.
pub(super) fn supported(entry: &Entry) -> bool {
    ACTIONS.contains(&(entry.id, entry.version))
        && entry.factory_insert_only()
        && registered_entry(entry.id, entry.version).is_some_and(|live| std::ptr::eq(live, entry))
}

/// The row layout a mode uses. Everything except Edit All of a listed Action
/// keeps its own.
pub(super) fn layout(entry: &Entry, mode: FormMode) -> FormMode {
    match mode {
        FormMode::All if supported(entry) => FormMode::Insert,
        _ => mode,
    }
}

pub(super) fn fields(entry: &Entry, mode: FormMode) -> Option<Vec<&'static Field>> {
    (matches!(mode, FormMode::All) && supported(entry))
        .then(|| form_fields(entry, FormMode::Insert))
        .flatten()
}

/// Rebuild from the insertion rows, using the saved reference validator when
/// Parse JSON already reads a workflow input.
fn prepare(
    entry: &Entry,
    rows: &[&'static Field],
    bindings: Bindings,
    draft: &Draft,
) -> Option<Action> {
    let vars = draft.document().variables();
    let factory = present(ActionIdentity {
        id: entry.id,
        version: entry.version,
    })
    .ok()?;
    match (entry.id, rows) {
        ("date.add", &[a, b, c, d]) => {
            factory.prepare_date_add_insertion([a, b, c, d], bindings, vars)
        }
        ("date.format", &[a, b, c, d]) => {
            factory.prepare_date_format_insertion([a, b, c, d], bindings, vars)
        }
        ("date.parse", &[a, b, c, d]) => {
            factory.prepare_date_parse_insertion([a, b, c, d], bindings, vars)
        }
        (FORMAT_ID, &[a, b, c]) => factory.prepare_format_insert([a, b, c], bindings, vars),
        (REGEX_ID, &[a, b, c]) => factory.prepare_regex_insert([a, b, c], bindings, vars),
        (SET_VARIABLE_ID, &[a, b]) => {
            factory.prepare_set_variable_text_insertion([a, b], bindings, vars)
        }
        ("data.map_columns", &[a, b, c]) => {
            factory.prepare_map_columns_insert([a, b, c], bindings, vars)
        }
        ("data.parse_json", &[input, output]) => match bindings.inputs.get(input.key) {
            Some(Input::Text(literal)) => {
                let selected = bindings.outputs.get(output.key)?;
                let destination = factory.selected_writable_destination(output, vars, selected)?;
                portable_json_draft::prepare_factory_literal(rows, literal, selected, destination)
                    .ok()
            }
            Some(Input::Variable(_)) => {
                saved_parse_json_source::prepare_reference(rows, &bindings, vars)
            }
            _ => None,
        },
        (EXTRACT_JSON_ID, &[a, b, c]) => {
            factory.prepare_extract_json_insertion([a, b, c], bindings, vars)
        }
        ("file.write_text", &[a, b, c, d, e]) => {
            factory.prepare_file_write_text_insertion([a, b, c, d, e], bindings, vars)
        }
        (FILE_INFO_ID, &[path, output]) => {
            let earlier_paths = match bindings.inputs.get(path.key) {
                Some(Input::Variable(id))
                    if factory.selected_workflow_input(path, vars, id).is_none() =>
                {
                    saved_file_info_prior_paths(draft)
                }
                _ => Vec::new(),
            };
            factory
                .prepare_file_info_insert(path, output, bindings, vars, &earlier_paths)
                .ok()
        }
        (BUSINESS_ID, &[a, b]) => factory.prepare_business_insert([a, b], bindings, vars),
        (ENVIRONMENT_ID, &[a, b]) => factory.prepare_environment_insertion([a, b], bindings, vars),
        (NOTIFY_ID, &[a, b]) => factory.prepare_notify_insertion([a, b], bindings, vars),
        (crate::catalog::CLIPBOARD_READ_ID, &[a]) => {
            factory.prepare_clipboard_read_insertion(a, bindings, vars)
        }
        (crate::catalog::CLIPBOARD_WRITE_ID, &[a]) => {
            factory.prepare_clipboard_write_insertion(a, bindings, vars)
        }
        (lensweft_catalog::SYSTEM_WAIT_ID, &[a]) => {
            factory.prepare_wait_milliseconds_insertion([a], bindings)
        }
        _ => None,
    }
}

/// The listed Action of the selected step, when this form can hold all of it.
/// An imported step with a binding the form has no control for keeps its
/// dedicated Properties and is never offered here.
pub(super) fn editable(draft: &Draft) -> Option<&'static Entry> {
    let Some(Node::Action {
        action: action @ Action::Catalog(node),
        ..
    }) = draft.selected_node()
    else {
        return None;
    };
    let entry = registered_entry(action.id(), action.version()).filter(|entry| supported(entry))?;
    let rows = form_fields(entry, FormMode::Insert)?;
    let same = prepare(entry, &rows, node.bindings().clone(), draft)?;
    (&same == action).then_some(entry)
}

/// Put the saved binding into a freshly built insertion row.
pub(super) fn seed(
    row: &mut Row,
    saved: &Bindings,
    variables: &[Variable],
    window: &mut Window,
    cx: &mut Context<Studio>,
) {
    let key = row.field.key;
    if let Some(Input::Variable(incumbent)) = saved.inputs.get(key)
        && row.field.role == FieldRole::Input
        && saved_parse_json_source::candidate(row.field, variables, incumbent).is_some()
    {
        row.input = None;
        row.choices = variables
            .iter()
            .filter_map(|variable| {
                saved_parse_json_source::candidate(row.field, variables, &variable.id).map(
                    |candidate| {
                        (
                            candidate.id.clone(),
                            saved_parse_json_destination::caption(candidate),
                        )
                    },
                )
            })
            .collect();
        row.index = row
            .choices
            .iter()
            .position(|(id, _)| id == incumbent)
            .map_or(0, |index| index + 1);
        return;
    }
    if row.field.role == FieldRole::Output {
        if portable_json_draft::parse_json_fields()
            .is_some_and(|(_, output)| std::ptr::eq(output, row.field))
        {
            ordinary_choice_labels::distinguish(&mut row.choices, Id::as_str);
        }
        row.index = position(&row.choices, saved.outputs.get(key));
        return;
    }
    let input = saved.inputs.get(key);
    if month_boundary_field(row.field) {
        let way = MONTH_BOUNDARIES.iter().position(
            |boundary| matches!(input, Some(Input::Text(text)) if text == boundary.wire()),
        );
        row.index = way.map_or(0, |way| way + 1);
        return;
    }
    if row.collision.is_some() || saved_file_write_text_path::is_encoding_field(row.field) {
        row.index = usize::from(input.is_some());
        return;
    }
    let reference = match input {
        Some(Input::Variable(id)) => Some(id),
        _ => None,
    };
    if let Some(mode) = &mut row.text_modes {
        mode.mode = match input {
            None if mode.allow_unset => TextMode::Unset,
            Some(Input::Variable(_)) => TextMode::Variable,
            _ => TextMode::Value,
        };
        mode.variable_id = reference.cloned();
    } else {
        row.index = position(&row.choices, reference);
    }
    if let (Some(editor), Some(input)) = (&row.input, input)
        && let Some(text) = literal(input)
    {
        editor
            .entity()
            .update(cx, |editor, cx| editor.restore_value(&text, window, cx));
    }
}

fn position(choices: &[(Id, String)], id: Option<&Id>) -> usize {
    choices
        .iter()
        .position(|(choice, _)| Some(choice) == id)
        .map_or(0, |index| index + 1)
}

fn literal(input: &Input) -> Option<String> {
    Some(match input {
        Input::Text(text) | Input::FilePath(text) | Input::FolderPath(text) => text.clone(),
        Input::Date(date) => date.to_string(),
        Input::Integer(value) => value.to_string(),
        Input::Json(value) => value.as_value().to_string(),
        Input::Boolean(value) => value.to_string(),
        Input::Duration(value) => value.as_wire().to_owned(),
        Input::PdfPageList(list) => {
            let pages: Vec<_> = list.pages().iter().map(u32::to_string).collect();
            pages.join("\n")
        }
        Input::FilePathList(list) => serde_json::to_string(list.paths()).ok()?,
        _ => return None,
    })
}

/// Opening must be lossless: untouched rows give back exactly the saved step.
pub(super) fn holds(rows: &[Row], saved: &Bindings, locale: Locale, cx: &App) -> bool {
    let mut staged = Bindings::default();
    for row in rows {
        match row.change(locale, cx) {
            Ok(Change::Input {
                key,
                value: Some(value),
            }) => {
                staged.inputs.insert(key, value);
            }
            Ok(Change::Output {
                key,
                value: Some(value),
            }) => {
                staged.outputs.insert(key, value);
            }
            Ok(_) => (),
            Err(_) => return false,
        }
    }
    &staged == saved
}

impl BindingForm {
    /// Edit All of a listed Action: a saved step on the insertion rows.
    pub(super) fn saved_all(&self) -> bool {
        self.editing() && supported(self.entry)
    }

    /// The rows are the insertion rows, for a new or a saved step.
    pub(super) fn insertion_rows(&self) -> bool {
        !self.editing() || self.saved_all()
    }

    pub(super) fn apply_saved_all(
        &self,
        draft: &mut Draft,
        bindings: Bindings,
        document_session: &Rc<()>,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<bool, &'static str> {
        // Equal IDs and revision in another opened document are not this step.
        let Some(edit) = self.edit.as_ref().filter(|edit| {
            draft.binding_target().as_ref() == Some(*edit)
                && self
                    .inert_insert_pin
                    .as_ref()
                    .is_some_and(|pin| pin.matches_draft(document_session, draft))
        }) else {
            return Err(locale.label(Msg::FormStale));
        };
        if self.entry.date_add_insert()
            && typed_editors::date_add_literal_range_invalid(
                bindings.inputs.get("value"),
                bindings.inputs.get("amount"),
            )
        {
            self.focus_refused_row(1, window, cx);
            return Err(locale.label(typed_editors::DATE_ADD_RANGE));
        }
        let rows: Vec<_> = self.rows.iter().map(|row| row.field).collect();
        let Some(Action::Catalog(node)) = prepare(self.entry, &rows, bindings, draft) else {
            let blank = self.rows.iter().position(|row| {
                row.literal()
                    .is_some_and(|input| input.read(cx).value().trim().is_empty())
            });
            self.focus_refused_row(blank.unwrap_or(0), window, cx);
            return Err(locale.label(match self.entry.id {
                NOTIFY_ID => Msg::Source(
                    "Check the notification title and message bindings.",
                    "Kiểm tra liên kết tiêu đề và nội dung thông báo.",
                ),
                BUSINESS_ID => Msg::Source(
                    "Check the Business exception code and message bindings.",
                    "Kiểm tra liên kết mã và thông báo ngoại lệ nghiệp vụ.",
                ),
                _ => Msg::BindingUnavailable,
            }));
        };
        draft
            .set_saved_step(edit, Binding::Catalog(node))
            .map_err(|msg| locale.label(msg))
    }
}

/// What a field holds and, for a variable, where it comes from. File, PDF and
/// Excel steps only say that it is a variable, not which one.
pub(super) fn summary(
    entry: &Entry,
    field: &Field,
    bindings: &Bindings,
    vars: &[Variable],
    names: &HashMap<&str, usize>,
    locale: Locale,
) -> (String, Option<String>) {
    if entry.id == lensweft_catalog::SYSTEM_WAIT_ID
        && let Some(Input::Integer(milliseconds)) = bindings.inputs.get(field.key)
    {
        return (wait_duration_units::words(*milliseconds), None);
    }
    if let Some(Input::FilePath(path)) = bindings.inputs.get(field.key)
        && field.role == FieldRole::Input
        && !path.is_empty()
    {
        return (crate::input::path_summary(path), None);
    }
    if field.role == FieldRole::Input
        && matches!(bindings.inputs.get(field.key), Some(Input::Variable(_)))
        && ["file.", "pdf.", "excel."]
            .iter()
            .any(|family| entry.id.starts_with(family))
    {
        return (locale.label(Msg::EaModeVariable).to_owned(), None);
    }
    binding_display(field, bindings, vars, names, locale)
}

impl Studio {
    /// Edit All opened on the field it was asked from.
    pub(super) fn edit_all_at(
        &mut self,
        entry: &'static Entry,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_step_form(window, cx);
        if self.picker.is_some() {
            return;
        }
        let Some(field) = entry.fields().nth(index) else {
            return;
        };
        let restore = self.file_focus[index].clone();
        self.edit_fields(entry, FormMode::All, restore, window, cx);
        if let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &self.picker
            && let Some(row) = form.rows.iter().position(|row| {
                // One key can name both an input and an output.
                row.field.role == field.role && row.field.key == field.key
            })
        {
            form.focus_refused_row(row, window, cx);
        }
    }

    /// The shared step Properties for a listed Action that has no field control
    /// of its own: every field is shown, and opens Edit All on itself.
    pub(crate) fn saved_step_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let entry = editable(draft)?;
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            return None;
        };
        if self.has_controls_above(draft) {
            return None;
        }
        let locale = self.locale;
        let vars = draft.document().variables();
        let names = name_counts(vars);
        let single_output = entry
            .fields()
            .filter(|field| field.role == FieldRole::Output)
            .count()
            == 1;
        let mut panel = div()
            .debug_selector(|| "saved-step-properties".into())
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pb_3()
            .min_w_0()
            .children(self.step_notes(draft, theme, cx));
        let mut previous = None;
        for (i, field) in entry.fields().enumerate() {
            let group = properties_sections::Kind::from_role(&field.role);
            if previous != Some(group) {
                panel = panel.child(properties_sections::heading(i, group, locale, theme));
                previous = Some(group);
            }
            let name = form_label(entry, field, locale);
            let (value, scope) = summary(entry, field, node.bindings(), vars, &names, locale);
            let bound = scope.is_some();
            let open = move |this: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                let scope = this.file_focus[i].clone();
                this.open_property_field(entry, FormMode::All, field, scope, w, c);
            };
            let identity = ElementId::Name(
                format!(
                    "saved-step-heading-{:p}-{}-{}-{i}-{}-{}",
                    Rc::as_ptr(&self.document_session),
                    draft.document().revision(),
                    draft.selected.as_ref().map_or("", Id::as_str),
                    locale.name(),
                    theme.panel
                )
                .into(),
            );
            let control = field_anatomy::property_control(theme, i)
                .debug_selector(move || format!("saved-all-field-{i}"))
                .w_full()
                .min_w_0()
                .track_focus(&self.file_focus[i])
                .anchor_scroll(Some(self.binding_scroll.fields[i].clone()))
                .px_2()
                .key_context("ActivateChoice")
                .aria_label(binding_choice_label(name, &value, scope.as_deref()))
                // Where the value comes from, for the eye as well.
                .when(!self.blocked(cx), |control| {
                    control.when_some(scope.as_deref(), |control, scope| {
                        control.tooltip(commands::tip(theme, &format!("{value} · {scope}")))
                    })
                })
                .child(field_anatomy::held(
                    if bound {
                        field_anatomy::bare(&value).to_owned()
                    } else {
                        value
                    },
                    bound
                        .then(|| bound_type(node.bindings(), field, vars))
                        .flatten(),
                    theme,
                ))
                .child(field_anatomy::value_mark(scope.is_some(), theme))
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| open(this, w, c)))
                .on_click(cx.listener(move |this, _, w, c| open(this, w, c)));
            panel = panel.child(
                field_anatomy::row()
                    .child(field_anatomy::property_heading(
                        i,
                        field,
                        name,
                        single_output,
                        locale,
                        theme,
                        identity,
                        !self.blocked(cx),
                    ))
                    .child(match self.inline_editor(i, name, theme, cx) {
                        Some(editor) => editor,
                        None => self
                            .follow_inline_press(
                                properties_sections::section_keys(
                                    control, self, draft, entry, i, cx,
                                ),
                                open,
                                cx,
                            )
                            .into_any_element(),
                    }),
            );
        }
        Some(panel)
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "saved_all_test.rs"]
mod tests;
