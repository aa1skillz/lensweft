//! Typed authoring only. A path is inert workflow data.
use super::*;
use crate::catalog::{
    BUSINESS_ID, ENVIRONMENT_ID, Msg,
    action_factory::{ActionIdentity, present},
};

const NO_JSON_DESTINATION: Msg =
    Msg::Source("No writable JSON variable", "Không có biến JSON có thể ghi");
const SELECT_JSON_DESTINATION: Msg =
    Msg::Source("Choose a JSON destination.", "Chọn biến JSON đích.");
#[path = "csv_preview_view.rs"]
mod csv_preview_view;
use crate::catalog::{Group, MONTH_BOUNDARIES, binding_label, month_boundary_field};
use lensweft_catalog::{Field, FieldType, MonthBoundary, Role as FieldRole};
use lensweft_editor::{
    Binding, Bindings, Change, EditError, Id, Input, Scalar, Scope, TextField, Variable,
};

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

#[cfg(test)]
#[path = "file_form/date_test.rs"]
mod date_test;

#[path = "file_form/typed_editors.rs"]
mod typed_editors;
use typed_editors::{LiteralEditor, month_boundary_input};

#[path = "file_form/factory_rows.rs"]
mod factory_rows;
use factory_rows::{form_fields, retains_legacy_file_path};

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
                && (entry.id, entry.version) == (ENVIRONMENT_ID, 1)
                && entry.factory_insert_only()
                && field.role == FieldRole::Input
                && field.key == "name"
                && entry
                    .fields()
                    .any(|canonical| std::ptr::eq(field, canonical)))
            || (matches!(
                (entry.id, entry.version),
                ("text.sanitize_filename" | "text.split", 1)
            ) && matches!(mode, FormMode::Single(requested) if std::ptr::eq(field, requested))
                && field.role == FieldRole::Input
                && field.key == "text"
                && field.required
                && field.choices == lensweft_catalog::Choices::Unspecified
                && entry
                    .fields()
                    .any(|canonical| std::ptr::eq(field, canonical))))
}

const EA01_SUPPORT: [(&str, Msg); 5] = [
    ("catalog", Msg::EaCatalogDefined),
    ("authoring", Msg::EaAuthoringScoped),
    ("backend", Msg::EaBackendPortableOnly),
    ("simulation", Msg::EaSimulationNotEnabled),
    ("run", Msg::EaRunNeedsPreflight),
];

fn notice(entry: &Entry, locale: Locale) -> &'static str {
    if (entry.id, entry.version) == (ENVIRONMENT_ID, 1) && entry.factory_insert_only() {
        return locale.label(Msg::Source(
            "Editing only · Environment access is unavailable",
            "Chỉ chỉnh sửa · Không truy cập biến môi trường",
        ));
    }
    if matches!(entry.group, Group::Text | Group::Data)
        || ((entry.id, entry.version) == (BUSINESS_ID, 1) && entry.factory_insert_only())
    {
        return locale.label(Msg::FormNoExecution);
    }
    locale.label(Msg::FormNoFile)
}

// Display a stable disambiguator only when the name alone cannot identify a variable.
pub(super) fn variable_label(variable: &Variable, names: &HashMap<&str, usize>) -> String {
    if variable.name.trim().is_empty() {
        variable.id.as_str().to_owned()
    } else if names[variable.name.as_str()] > 1 {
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

fn binding_choice_label(name: &str, choice: &str, scope: Option<&str>) -> String {
    match scope {
        Some(scope) => format!("{name} · {choice} · {scope}"),
        None => format!("{name} · {choice}"),
    }
}

fn binding_display(
    field: &Field,
    bindings: &Bindings,
    variables: &[Variable],
    names: &HashMap<&str, usize>,
    locale: Locale,
) -> (String, Option<String>) {
    let input = if field.role == FieldRole::Input {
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
        if let Some(variable) = variables.iter().find(|v| v.id == *id)
            && let Some(scope) = binding_relationship(variable, field, locale)
        {
            let kind = match field.ty {
                FieldType::Text => "Text",
                FieldType::Boolean => "Boolean",
                FieldType::FilePath => "FilePath",
                FieldType::DataTable => "DataTable",
                FieldType::List => "List",
                FieldType::Record => "Record",
                FieldType::Date => "Date",
                _ => "",
            };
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
        Some(Input::Date(date)) => date.to_string(),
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
}

fn local_destination(entry: &Entry, field: &Field, vars: &[Variable]) -> Option<Scalar> {
    if entry.version != 1 || field.role != FieldRole::Output {
        return None;
    }
    match (entry.id, field.key, &field.ty) {
        ("text.trim" | "text.replace", "text", FieldType::Text)
        | ("text.sanitize_filename", "name", FieldType::Text) => Some(Scalar::Text),
        ("text.split", "parts", FieldType::List) => Some(Scalar::List),
        // Fresh CSV workflows can opt in to a typed destination without a
        // trip to Variables. Do not add a choice to a populated selector.
        ("csv.read", "table", FieldType::DataTable)
            if field.required
                && field.choices == lensweft_catalog::Choices::Unspecified
                && entry
                    .fields()
                    .any(|canonical| std::ptr::eq(field, canonical))
                && !vars.iter().any(|v| v.validate_reference(field).is_ok()) =>
        {
            Some(Scalar::DataTable)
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

struct TextModeDraft {
    mode: TextMode,
    allow_unset: bool,
    variable_id: Option<Id>,
    variable_focus: FocusHandle,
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

struct Row {
    text_modes: Option<TextModeDraft>,
    field: &'static Field,
    date_destination_scopes: Option<HashMap<Id, &'static str>>,
    lookup_destination_scopes: Option<HashMap<Id, &'static str>>,
    input: Option<LiteralEditor>,
    choices: Vec<(Id, String)>,
    index: usize,
    focus: FocusHandle,
    new_local: Option<NewLocal>,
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
        let prior_boundary = if boundary {
            match current.and_then(|b| b.inputs.get(key)) {
                Some(Input::Text(wire)) => MonthBoundary::from_wire(wire),
                _ => None,
            }
        } else {
            None
        };
        let input = if field.role == FieldRole::Input {
            let prior = current.and_then(|b| b.inputs.get(key));
            if let Some(Input::Variable(id)) = prior {
                selected = Some(id);
            }
            LiteralEditor::new(field, prior, theme, locale, cx)
        } else {
            selected = current.and_then(|b| b.outputs.get(key));
            None
        };
        let mut date_destination_scopes = date_boundary_destination_field(field).then(HashMap::new);
        let choices: Vec<_> = vars
            .iter()
            .filter(|v| {
                !boundary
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
        } else {
            choices
                .iter()
                .position(|(id, _)| Some(id) == selected)
                .map_or(0, |n| n + 1)
        };
        Self {
            text_modes: None,
            field,
            date_destination_scopes,
            lookup_destination_scopes: None,
            input,
            choices,
            index,
            focus: cx.focus_handle().tab_stop(true),
            new_local: None,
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
        month_boundary_field(self.field)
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
        self.index.checked_sub(1).and_then(|i| self.choices.get(i))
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
        locale.label(
            if requires_reference(self.field) || self.field.ty == FieldType::Record {
                Msg::BindingUnavailable
            } else if self.field.ty == FieldType::Boolean {
                Msg::NoBoolean
            } else if self.field.ty == FieldType::DataTable {
                Msg::NoTable
            } else if self.field.ty == FieldType::List {
                Msg::NoList
            } else if self.field.ty == FieldType::Date {
                Msg::Source("No writable Date variable", "Không có biến Date có thể ghi")
            } else if self.field.ty == FieldType::JSON {
                NO_JSON_DESTINATION
            } else {
                Msg::NoText
            },
        )
    }
    fn change(&self, locale: Locale, cx: &App) -> Result<Change, &'static str> {
        let variable = self.selected().map(|(id, _)| id.clone());
        let key = self.field.key;
        if let Some(local) = self.active_local() {
            return Ok(Change::Output {
                key: key.into(),
                value: Some(local.declaration.id.clone()),
            });
        }
        match self.field.role {
            FieldRole::Output if !self.has_choices() => Err(self.missing_destination(locale)),
            FieldRole::Output => Ok(Change::Output {
                key: key.into(),
                value: Some(variable.ok_or_else(|| {
                    locale.label(if self.field.ty == FieldType::Record {
                        Msg::FormVariable
                    } else if self.field.ty == FieldType::Boolean {
                        Msg::SelectBoolean
                    } else if self.field.ty == FieldType::DataTable {
                        Msg::SelectTable
                    } else if self.field.ty == FieldType::List {
                        Msg::SelectList
                    } else if self.field.ty == FieldType::Date {
                        Msg::Source("Choose a Date destination", "Chọn biến Date đích")
                    } else if self.field.ty == FieldType::JSON {
                        SELECT_JSON_DESTINATION
                    } else {
                        Msg::SelectText
                    })
                })?),
            }),
            FieldRole::Input => {
                let value = if month_boundary_field(self.field) {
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
                Ok(Change::Input {
                    key: key.into(),
                    value,
                })
            }
            _ => unreachable!("unsupported binding role"),
        }
    }
}

pub(super) struct BindingForm {
    entry: &'static Entry,
    edit: Option<BindingTarget>,
    rows: Vec<Row>,
    pub(super) scroll: ScrollHandle,
}

impl BindingForm {
    pub(super) fn edit_title(&self, locale: Locale) -> String {
        if self.rows.len() > 1 {
            return locale.label(Msg::FormEditAll).into();
        }
        format!(
            "{} · {}",
            locale.label(Msg::FormEditBinding),
            label(self.rows[0].field, locale)
        )
    }

    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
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
                "Table: add a DataTable in Variables → Workflow input (Esc to close).",
                "Bảng: thêm DataTable trong Biến → Đầu vào quy trình (Esc để đóng).",
            ),
            (FieldRole::Input, "key", FieldType::Record) => Msg::Source(
                "Key: add a Record in Variables → Workflow input (Esc to close).",
                "Khóa: thêm Record trong Biến → Đầu vào quy trình (Esc để đóng).",
            ),
            _ => return None,
        };
        Some(locale.label(guidance))
    }
    pub(super) fn composing(&self, cx: &App) -> bool {
        self.rows
            .iter()
            .filter_map(|row| {
                row.literal()
                    .or_else(|| row.active_local().map(|local| &local.name))
            })
            .any(|i| i.read(cx).is_composing())
    }
    pub(super) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        let mut controls = Vec::new();
        for row in &self.rows {
            if let Some(input) = row.literal() {
                controls.push(input.focus_handle(cx));
            }
            if row.has_choices() {
                controls.push(row.focus.clone());
            }
            if let Some(focus) = row.variable_focus() {
                controls.push(focus.clone());
            }
            if let Some(local) = row.active_local() {
                controls.push(local.name.focus_handle(cx));
            }
        }
        controls
    }
    pub(super) fn reveal_focus(&self, window: &Window, cx: &App) {
        if let Some(index) = self.rows.iter().position(|row| {
            row.focus.is_focused(window)
                || row
                    .variable_focus()
                    .is_some_and(|focus| focus.is_focused(window))
                || row
                    .active_local()
                    .is_some_and(|local| local.name.focus_handle(cx).is_focused(window))
                || row
                    .literal()
                    .is_some_and(|input| input.focus_handle(cx).is_focused(window))
        }) {
            self.reveal_row(index);
        }
    }

    fn reveal_row(&self, index: usize) {
        // The title and capability notice precede one scroll item per field.
        self.scroll.scroll_to_item(index + 2);
    }

    fn checked_change(
        &self,
        row: &Row,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<Change, &'static str> {
        row.change(locale, cx).inspect_err(|_| {
            if let Some(input) = row.literal() {
                window.focus(&input.focus_handle(cx), cx);
            } else if row.has_choices() {
                window.focus(row.variable_focus().unwrap_or(&row.focus), cx);
            } else {
                // No writable destination: this row is explanatory text, not a control.
                return;
            }
            self.reveal_focus(window, cx);
        })
    }

    pub(super) fn apply(
        &self,
        draft: &mut Draft,
        target: &Target,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<bool, &'static str> {
        let stale = locale.label(Msg::FormStale);
        let insert_only = self.entry.factory_insert_only();
        if insert_only
            && (self.editing()
                || &target.slot.workflow != draft.document().id()
                || target.slot.revision != draft.document().revision())
        {
            return Err(stale);
        }
        for row in &self.rows {
            if let Some(input) = row.literal()
                && let Some(blank) = TextField::blank(
                    self.entry.id,
                    self.entry.version,
                    row.field.key,
                    input.read(cx).value(),
                )
            {
                window.focus(&input.focus_handle(cx), cx);
                self.reveal_focus(window, cx);
                return Err(required(blank, locale));
            }
        }
        if let Some(edit) = &self.edit
            && self.rows.len() == 1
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
            let change = self.checked_change(row, locale, window, cx)?;
            if let Change::Input { key, value: None } = &change
                && let Some(Node::Action {
                    action: Action::Catalog(node),
                    ..
                }) = draft.selected_node()
                && !node.bindings().inputs.contains_key(key)
            {
                return Ok(false);
            }
            return draft
                .set_binding(
                    edit,
                    Binding::Field {
                        action: self.entry.id.into(),
                        version: self.entry.version,
                        change,
                    },
                )
                .map_err(|_| stale);
        }
        let mut bindings = Bindings::default();
        let lookup_guidance = self.lookup_guidance_allowed(draft, target);
        for (index, row) in self.rows.iter().enumerate() {
            // Only add guidance to the refusal for the first failing field.
            // A compatible but unselected input keeps its choose-variable prompt.
            let change = self
                .checked_change(row, locale, window, cx)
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
                    let destination = factory
                        .selected_writable_destination(output.field, variables, selected)
                        .ok_or(stale)?;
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
            // No local declaration or runtime action: only the existing atomic Editor insert.
            draft.insert_action(target, action).map_err(|_| stale)?;
            return Ok(true);
        }
        let action =
            Action::catalog(self.entry.id, self.entry.version, bindings).map_err(|_| stale)?;
        if let Some(edit) = &self.edit {
            let Action::Catalog(node) = action else {
                return Err(stale);
            };
            return draft
                .set_binding(edit, Binding::Catalog(node))
                .map_err(|_| stale);
        }
        if let Some(destination) = self.rows.iter().find_map(Row::active_local) {
            let variable = Variable {
                name: destination.name.read(cx).value().trim().to_owned(),
                ..destination.declaration.clone()
            };
            draft
                .insert_action_with_local(target, action, variable)
                .map_err(|error| {
                    if error == EditError::InvalidVariableName {
                        window.focus(&destination.name.focus_handle(cx), cx);
                        self.reveal_focus(window, cx);
                        match locale {
                            Locale::En => {
                                "Enter a unique local variable name without control characters."
                            }
                            Locale::Vi => {
                                "Nhập tên biến cục bộ duy nhất và không chứa ký tự điều khiển."
                            }
                        }
                    } else {
                        stale
                    }
                })?;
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
        let theme = self.theme();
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
        let (edit, current) = if !matches!(mode, FormMode::Insert) {
            let Some(Node::Action {
                action: action @ Action::Catalog(node),
                ..
            }) = draft.selected_node()
            else {
                return;
            };
            if (action.id(), action.version()) != (entry.id, entry.version) {
                return;
            }
            (draft.binding_target(), Some(node.bindings()))
        } else {
            (None, None)
        };
        let Some(fields) = form_fields(entry, mode) else {
            picker.error = Some(locale.label(Msg::BindingUnavailable));
            cx.notify();
            return;
        };
        let vars = draft.document().variables();
        let names = name_counts(vars);
        let business_insert = matches!(mode, FormMode::Insert)
            && entry.factory_insert_only()
            && (entry.id, entry.version) == (BUSINESS_ID, 1);
        let date_parse_fields = (matches!(mode, FormMode::Insert)
            && (entry.id, entry.version) == ("date.parse", 1)
            && entry.factory_insert_only())
        .then(crate::catalog::date_parse_v1_fields)
        .flatten();
        let rows: Vec<_> = fields
            .into_iter()
            .map(|f| {
                // Only Parse JSON is literal-only; exact Business and Environment can select Text Inputs.
                let row_vars = if (entry.id, entry.version) == ("data.parse_json", 1)
                    && entry.factory_insert_only()
                    && f.role == FieldRole::Input
                {
                    &[]
                } else {
                    vars
                };
                let mut row = Row::new(f, row_vars, &names, current, theme, locale, cx);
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
                let allow_unset = business_message || date_parse_timezone;
                if (uses_text_mode_drafts(entry, mode, f) || business_insert || date_parse_text)
                    && row.input.is_some()
                    && (allow_unset || !row.choices.is_empty())
                {
                    let variable_id = match current.and_then(|bindings| bindings.inputs.get(f.key))
                    {
                        Some(Input::Variable(id)) => Some(id.clone()),
                        _ => None,
                    };
                    row.text_modes = Some(TextModeDraft {
                        mode: if allow_unset {
                            TextMode::Unset
                        } else if variable_id.is_some() {
                            TextMode::Variable
                        } else {
                            TextMode::Value
                        },
                        allow_unset,
                        variable_id,
                        variable_focus: cx.focus_handle().tab_stop(true),
                    });
                }
                if matches!(mode, FormMode::Insert)
                    && let Some(ty) = local_destination(entry, f, vars)
                {
                    row.new_local = Some(NewLocal {
                        declaration: draft.local_variable(draft.document().revision(), "", ty),
                        name: cx.new(|cx| {
                            TextInput::single_line(
                                theme,
                                "",
                                match locale {
                                    Locale::En => "Local variable name",
                                    Locale::Vi => "Tên biến cục bộ",
                                },
                                cx,
                            )
                        }),
                    });
                }
                row
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        let form = BindingForm {
            entry,
            edit,
            rows,
            scroll: ScrollHandle::new(),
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
        picker.phase = Phase::Bindings(form);
        window.focus(&picker.phase.focus_handle(cx), cx);
        cx.notify();
    }

    fn cycle_binding_choice(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        if form.composing(cx) {
            return;
        }
        let row = &mut form.rows[index];
        if let Some(mode) = &mut row.text_modes {
            mode.cycle_mode(!row.choices.is_empty());
            picker.error = None;
            window.focus(&row.focus, cx);
            form.reveal_focus(window, cx);
            cx.notify();
            return;
        }
        let extra = usize::from(row.new_local.is_some());
        let choices = if month_boundary_field(row.field) {
            MONTH_BOUNDARIES.len()
        } else {
            row.choices.len()
        };
        row.index = (row.index + 1) % (choices + 1 + extra);
        picker.error = None;
        let focus = row
            .active_local()
            .map_or_else(|| row.focus.clone(), |local| local.name.focus_handle(cx));
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    fn cycle_text_variable(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        if form.composing(cx) {
            return;
        }
        let row = &mut form.rows[index];
        let Some(mode) = row
            .text_modes
            .as_mut()
            .filter(|mode| mode.mode == TextMode::Variable)
        else {
            return;
        };
        mode.next_choice(&row.choices);
        picker.error = None;
        window.focus(&mode.variable_focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    pub(super) fn binding_fields(
        &self,
        form: &BindingForm,
        locale: Locale,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut body = div()
            .id("file-fields")
            .track_scroll(&form.scroll)
            .min_h_0()
            .max_h(px(264.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(form.entry.title)),
            )
            .child(
                div()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(notice(form.entry, locale)),
            );
        for (i, row) in form.rows.iter().enumerate() {
            let name = label(row.field, locale);
            let mut line = div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .when(!form.editing() || form.rows.len() > 1, |line| {
                    line.child(name)
                });
            if row.has_choices() {
                let choice = row
                    .selected()
                    .map(|(_, name)| format!("{{{name}}}"))
                    .unwrap_or_else(|| {
                        if row.input.is_some() {
                            locale.label(Msg::FormValue).into()
                        } else {
                            locale.label(Msg::FormVariable).into()
                        }
                    });
                let choice = if let Some(mode) = &row.text_modes {
                    locale
                        .label(match mode.mode {
                            TextMode::Unset => Msg::NotSet,
                            TextMode::Variable => Msg::EaModeVariable,
                            TextMode::Value => Msg::EaModeValue,
                        })
                        .into()
                } else if let Some(local) = row.active_local() {
                    match (local.declaration.ty, locale) {
                        (Scalar::Record, _) => {
                            format!("{} · Record", locale.label(Msg::BindingLocal))
                        }
                        (Scalar::DataTable, _) => {
                            format!("{} · DataTable", locale.label(Msg::BindingLocal))
                        }
                        (Scalar::List, _) => locale.label(Msg::CreateLocalList).into(),
                        (Scalar::Date, _) => locale
                            .label(Msg::Source(
                                "Create local Date variable",
                                "Tạo biến Date cục bộ",
                            ))
                            .into(),
                        (_, Locale::En) => "Create local Text variable".into(),
                        (_, Locale::Vi) => "Tạo biến Text cục bộ".into(),
                    }
                } else if month_boundary_field(row.field) {
                    row.month_boundary()
                        .map(|mode| locale.label(month_boundary_label(mode)))
                        .unwrap_or_else(|| locale.label(Msg::NotSet))
                        .into()
                } else if row.choices.is_empty() {
                    match locale {
                        Locale::En => "No destination · activate to create one",
                        Locale::Vi => "Chưa có biến đích · chọn để tạo biến",
                    }
                    .into()
                } else {
                    choice
                };
                let lookup = row.lookup_destination_scopes.is_some();
                let destination_scope = row
                    .selected_date_scope()
                    .or_else(|| row.selected_lookup_scope());
                line = line.child(
                    button(theme, ("file-choice", i))
                        .when(row.text_modes.is_some(), |d| {
                            d.debug_selector(move || format!("ea-text-mode-{i}"))
                        })
                        .when(month_boundary_field(row.field), |d| {
                            d.debug_selector(|| "date-boundary-choice".into())
                        })
                        .when(
                            (form.entry.id, form.entry.version) == ("data.parse_json", 1)
                                && form.entry.factory_insert_only()
                                && row.field.role == FieldRole::Output,
                            |d| d.debug_selector(|| "parse-json-destination".into()),
                        )
                        .when(row.date_destination_scopes.is_some(), |d| {
                            d.debug_selector(|| "date-boundary-destination".into())
                        })
                        .when(lookup, |d| {
                            d.debug_selector(|| "lookup-record-destination".into())
                        })
                        .w_full()
                        .min_w_0()
                        .px_2()
                        .key_context("ActivateChoice")
                        .track_focus(&row.focus)
                        .aria_label(binding_choice_label(name, &choice, destination_scope))
                        .child(div().flex_1().truncate().child(choice))
                        .child(Icon::Right.glyph(theme.accent))
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                            this.cycle_binding_choice(i, w, cx)
                        }))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.cycle_binding_choice(i, w, cx)),
                        ),
                );
                if let Some(scope) = destination_scope {
                    line = line.child(
                        div()
                            .debug_selector(move || {
                                if lookup {
                                    "lookup-record-destination-scope"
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
            } else if row.input.is_none() {
                line = line.child(
                    div()
                        .text_color(rgb(theme.danger))
                        .child(row.missing_destination(locale)),
                );
            }
            if let Some(focus) = row.variable_focus() {
                let choice = row
                    .selected()
                    .map(|(_, label)| format!("{{{label}}}"))
                    .unwrap_or_else(|| locale.label(Msg::FormVariable).into());
                line = line.child(
                    button(theme, ("ea-text-variable", i))
                        .debug_selector(move || format!("ea-text-variable-{i}"))
                        .w_full()
                        .min_w_0()
                        .px_2()
                        .key_context("ActivateChoice")
                        .track_focus(focus)
                        .aria_label(format!("{name} · {choice}"))
                        .child(div().flex_1().truncate().child(choice))
                        .child(Icon::Right.glyph(theme.accent))
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                            this.cycle_text_variable(i, w, cx)
                        }))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.cycle_text_variable(i, w, cx)),
                        ),
                );
            }
            if let Some(local) = row.active_local() {
                line = line.child(div().flex_none().child(local.name.clone()));
            }
            if let Some(input) = row.literal() {
                line = line.child(div().flex_none().child(input.clone()));
            }
            body = body.child(line);
        }
        body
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
        let message = notice(entry, locale);
        #[cfg(all(test, target_os = "linux"))]
        let (message, controls) = if csv_step::eligible(draft) {
            (
                locale.label(Msg::FormLocalTest),
                Some(self.step_controls(draft, theme, cx)),
            )
        } else {
            (message, None)
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(entry.title)),
            )
            .child(div().text_color(rgb(theme.muted)).child(message));
        #[cfg(all(test, target_os = "linux"))]
        if let Some(controls) = controls {
            panel = panel.child(controls);
        }
        let names = name_counts(draft.document().variables());
        for (i, field) in entry.fields().enumerate() {
            let (value, relationship) = binding_display(
                field,
                bindings,
                draft.document().variables(),
                &names,
                locale,
            );
            let name = label(field, locale);
            let open = move |this: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                this.edit_fields(
                    entry,
                    FormMode::Single(field),
                    this.file_focus[i].clone(),
                    w,
                    c,
                );
            };
            panel = panel.child(name).child(
                button(theme, ("file-edit", i))
                    .debug_selector(move || format!("file-edit-{i}"))
                    .w_full()
                    .min_w_0()
                    .track_focus(&self.file_focus[i])
                    .anchor_scroll(Some(self.binding_scroll.fields[i].clone()))
                    .px_2()
                    .key_context("ActivateChoice")
                    .aria_label(relationship.as_deref().map_or_else(
                        || format!("{name} · {value}"),
                        |hint| format!("{name} · {value} · {hint}"),
                    ))
                    .child(div().flex_1().min_w_0().truncate().child(value))
                    .child(Icon::Right.glyph(theme.accent))
                    .on_action(
                        cx.listener(move |this, _: &ActivateChoice, w, cx| open(this, w, cx)),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| open(this, w, cx))),
            );
            if let Some(hint) = relationship {
                panel = panel.child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(hint),
                );
            }
        }
        if matches!(entry.group, Group::Text | Group::Data) {
            let open = move |this: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                this.edit_fields(entry, FormMode::All, this.edit_all_focus.clone(), w, c);
            };
            let title = locale.label(Msg::FormEditAllMenu);
            panel = panel.child(
                button(theme, "edit-all-fields")
                    .debug_selector(|| "edit-all-fields".into())
                    .track_focus(&self.edit_all_focus)
                    .key_context("ActivateChoice")
                    .aria_label(title)
                    .child(title)
                    .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| open(this, w, c)))
                    .on_click(cx.listener(move |this, _, w, c| open(this, w, c))),
            );
        }
        #[cfg(all(test, target_os = "linux"))]
        if draft.step.is_some() {
            return panel;
        }
        // Keep the existing field/Edit All traversal before optional inspection.
        panel = panel.children(entry.fields().enumerate().filter_map(|(i, field)| {
            self.binding_lens_button(draft, entry, i, label(field, locale), theme, cx)
        }));
        if ea01_properties(entry) {
            // These are read-only observations. Form validity, the portable module,
            // and lab fixtures cannot authorize or attest an exact application run.
            for (axis, msg) in EA01_SUPPORT {
                panel = panel.child(
                    div()
                        .id(axis)
                        .debug_selector(move || format!("ea-support-{axis}"))
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(locale.label(msg)),
                );
            }
        }
        panel.when(entry.id == "csv.read" && entry.version == 1, |panel| {
            panel.child(csv_preview_view::panel(
                draft,
                bindings.outputs.get("table"),
                locale,
                theme,
                self.row_height(),
            ))
        })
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
        self.open_picker(
            draft.target_after_selection(),
            self.scroll.bounds().center(),
            Some(restore),
            true,
            window,
            cx,
        );
        self.configure_bindings(entry, mode, window, cx);
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "binding_form_test.rs"]
mod tests;
