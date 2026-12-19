//! Authoring subset. Catalog resolution does not imply runtime availability.
use crate::{Action, Binding, Date, EditError, Id};
use lensweft_catalog::{self as catalog, Choices, FieldType, Kind, Role};
use std::collections::BTreeMap;
use EditError::InvalidBinding;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scalar {
    Text,
    Boolean,
    FilePath,
    /// Typed source or writable destination only where explicitly admitted.
    Date,
    /// Declaration and reference only. No table literal or cell coercion.
    DataTable,
    /// Reference-only on explicitly admitted fields. No literal or value coercion.
    Record,
    /// JSON destination on admitted fields. JSON input literals are separate from references.
    Json,
    /// Wire declaration and output reference only. No List literal,
    /// workflow input or generic collection conversion.
    List,
}

impl Scalar {
    fn matches(self, ty: &FieldType) -> bool {
        matches!(
            (self, ty),
            (Self::Text, FieldType::Text)
                | (Self::Boolean, FieldType::Boolean)
                | (Self::FilePath, FieldType::FilePath)
                | (Self::Date, FieldType::Date)
                | (Self::DataTable, FieldType::DataTable)
                | (Self::Record, FieldType::Record)
                | (Self::Json, FieldType::JSON)
                | (Self::List, FieldType::List)
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    Input,
    Local,
    Output,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Variable {
    pub id: Id,
    pub name: String,
    pub ty: Scalar,
    pub scope: Scope,
}

impl Variable {
    /// Check scope and type only. The action still validates binding modes
    /// and choices, and document admission rechecks the referenced ID.
    pub fn validate_reference(&self, field: &catalog::Field) -> Result<(), EditError> {
        // Only workflow inputs are definitely assigned at every insertion site.
        if (field.role == Role::Output) != matches!(self.scope, Scope::Output | Scope::Local) {
            return Err(EditError::InvalidScope);
        }
        if !self.ty.matches(&field.ty) {
            return Err(InvalidBinding);
        }
        Ok(())
    }

    /// Validate the existing text-only subset of Set variable's directed Any output.
    /// This is not a general interpretation of Any or any other action's output.
    pub fn validate_set_variable_text_destination(
        &self,
        field: &catalog::Field,
    ) -> Result<(), EditError> {
        let [_, output] = set_variable_text_fields().ok_or(InvalidBinding)?;
        if !std::ptr::eq(field, output) {
            return Err(InvalidBinding);
        }
        if !matches!(self.scope, Scope::Local | Scope::Output) {
            return Err(EditError::InvalidScope);
        }
        if self.ty != Scalar::Text {
            return Err(InvalidBinding);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Input {
    Text(String),
    Boolean(bool),
    FilePath(String),
    Date(Date),
    /// The inert Duration integer admitted only by Wait v1 at in.duration.
    Duration(crate::workflow::DurationLiteral),
    /// Explicit typed literal; admitted only by Extract JSON v1 at in.value.
    Json(crate::workflow::JsonLiteral),
    Variable(Id),
}

impl Input {
    fn file_path_literal_allowed(value: &str, incumbent: Option<&Self>) -> bool {
        !value.trim().is_empty()
            || matches!(incumbent, Some(Self::FilePath(original)) if original.as_str() == value)
    }
}

/// Draft-only checks. Empty replacement is a value, and a space is a
/// meaningful literal search pattern. Never trim the stored text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextField {
    Source,
    Find,
}

impl TextField {
    pub fn blank(action: &str, version: u32, key: &str, value: &str) -> Option<Self> {
        match (action, version, key) {
            ("text.replace" | "text.sanitize_filename" | "text.trim", 1, "text")
                if value.trim().is_empty() =>
            {
                Some(Self::Source)
            }
            ("text.replace", 1, "from") if value.is_empty() => Some(Self::Find),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Source => "text",
            Self::Find => "from",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub struct Bindings {
    pub inputs: BTreeMap<String, Input>,
    pub outputs: BTreeMap<String, Id>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Change {
    Input { key: String, value: Option<Input> },
    Output { key: String, value: Option<Id> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CatalogAction {
    pub(crate) id: &'static str,
    pub(crate) version: u32,
    pub(crate) bindings: Bindings,
}

fn empty_delimiter(id: &str, version: u32, key: &str, value: &str) -> bool {
    (id, version, key) == ("text.split", 1, "delimiter") && value.is_empty()
}

impl CatalogAction {
    /// A newly edited File path uses the same inert literal check as Studio.
    /// Preserve an exact imported blank on no-op or an unrelated repair.
    fn valid_file_path_repair(&self, incumbent: &Action) -> bool {
        if !matches!(
            (self.id, self.version),
            (
                "file.info" | "file.read_text" | "file.checksum" | "file.exists",
                1
            )
        ) {
            return true;
        }
        let Some(Input::FilePath(value)) = self.bindings.inputs.get("path") else {
            return true;
        };
        let prior = match incumbent {
            Action::Catalog(action) => action.bindings.inputs.get("path"),
            _ => None,
        };
        Input::file_path_literal_allowed(value, prior)
    }

    pub(crate) fn incomplete_input(&self) -> bool {
        self.blank_fields().next().is_some()
            || matches!(self.bindings.inputs.get("delimiter"), Some(Input::Text(value))
                if empty_delimiter(self.id, self.version, "delimiter", value))
    }

    pub fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    /// Keep incomplete, structurally valid v1 drafts editable on load.
    pub fn blank_fields(&self) -> impl Iterator<Item = TextField> + '_ {
        [TextField::Source, TextField::Find]
            .into_iter()
            .filter_map(|field| {
                let Input::Text(value) = self.bindings.inputs.get(field.key())? else {
                    return None;
                };
                TextField::blank(self.id, self.version, field.key(), value)
            })
    }
}

fn descriptor(
    id: &str,
    version: u32,
) -> Result<(&'static str, &'static catalog::Action), EditError> {
    let entry = catalog::resolve(id, Some(version)).map_err(|_| InvalidBinding)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(InvalidBinding);
    };
    Ok((entry.id, action))
}

// Freeze the locally authorable Lookup shape without enabling the executor.
fn lookup_field(field: &catalog::Field) -> bool {
    field.required
        && field.choices == Choices::Unspecified
        && matches!(
            (&field.role, field.key, &field.ty),
            (Role::Input, "table", FieldType::DataTable)
                | (Role::Input, "key", FieldType::Record)
                | (Role::Output, "record", FieldType::Record)
        )
}

// Exact v1 authoring contracts must not implicitly admit descriptor drift.
const WAIT_DURATION_FIELDS: &[(&str, Role, FieldType, bool)] =
    &[("duration", Role::Input, FieldType::Duration, true)];
const DATE_PARSE_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("text", Role::Input, FieldType::Text, true),
    ("format", Role::Input, FieldType::Text, true),
    ("timezone", Role::Input, FieldType::Text, false),
    ("date", Role::Output, FieldType::Date, true),
];
const TEXT_FORMAT_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("template", Role::Input, FieldType::Text, true),
    ("values", Role::Input, FieldType::Record, true),
    ("text", Role::Output, FieldType::Text, true),
];

const MAP_COLUMNS_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("table", Role::Input, FieldType::DataTable, true),
    ("mapping", Role::Input, FieldType::Record, true),
    ("table", Role::Output, FieldType::DataTable, true),
];
const TEXT_REGEX_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("text", Role::Input, FieldType::Text, true),
    ("pattern", Role::Input, FieldType::Text, true),
    ("matches", Role::Output, FieldType::List, true),
];

const EXTRACT_JSON_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("value", Role::Input, FieldType::JSON, true),
    ("path", Role::Input, FieldType::Text, true),
    ("value", Role::Output, FieldType::JSON, true),
];

pub const SET_VARIABLE_ID: &str = "var.set";

const SET_VARIABLE_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("value", Role::Input, FieldType::Any, true),
    ("value", Role::Output, FieldType::Any, true),
];

/// Exact canonical rows for the Text-only authoring subset. The catalog rows
/// remain Any; code using this projection must not generalize their admission.
pub fn set_variable_text_fields() -> Option<[&'static catalog::Field; 2]> {
    let (_, action) = descriptor(SET_VARIABLE_ID, 1).ok()?;
    if !exact_pure_fields(action, SET_VARIABLE_FIELDS) {
        return None;
    }
    Some([
        action
            .fields
            .iter()
            .find(|field| field.role == Role::Input)?,
        action
            .fields
            .iter()
            .find(|field| field.role == Role::Output)?,
    ])
}

const FILE_INFO_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("path", Role::Input, FieldType::FilePath, true),
    ("info", Role::Output, FieldType::Record, true),
];

fn exact_date_boundary_fields(action: &catalog::Action) -> bool {
    const MONTH_CHOICES: &[&str] = &[
        catalog::MonthBoundary::Start.wire(),
        catalog::MonthBoundary::End.wire(),
    ];
    let field = |key, role, ty, choices| {
        action.fields.iter().any(|field| {
            field.key == key
                && field.role == role
                && field.ty == ty
                && field.required
                && field.choices == choices
        })
    };
    action.effect == catalog::Effect::Pure
        && action.capabilities.is_empty()
        && action.fields.len() == 3
        && field("value", Role::Input, FieldType::Date, Choices::Unspecified)
        && field(
            "which",
            Role::Input,
            FieldType::Text,
            Choices::Known(MONTH_CHOICES),
        )
        && field("date", Role::Output, FieldType::Date, Choices::Unspecified)
}

fn exact_pure_fields(action: &catalog::Action, expected: &[(&str, Role, FieldType, bool)]) -> bool {
    action.effect == catalog::Effect::Pure
        && action.capabilities.is_empty()
        && exact_authoring_fields(action, expected)
}

fn exact_authoring_fields(
    action: &catalog::Action,
    expected: &[(&str, Role, FieldType, bool)],
) -> bool {
    action.fields.len() == expected.len()
        && expected.iter().all(|(key, role, ty, required)| {
            action.fields.iter().any(|field| {
                field.key == *key
                    && &field.role == role
                    && &field.ty == ty
                    && field.required == *required
                    && field.choices == Choices::Unspecified
            })
        })
}

impl Action {
    /// Validate descriptor fields now. Variable visibility is checked at document admission.
    pub fn catalog(id: &str, version: u32, mut bindings: Bindings) -> Result<Self, EditError> {
        let (id, action) = descriptor(id, version)?;
        if id == SET_VARIABLE_ID {
            let [input, output] = set_variable_text_fields().ok_or(InvalidBinding)?;
            if version != 1
                || bindings.inputs.len() != 1
                || bindings.outputs.len() != 1
                || !matches!(bindings.inputs.get(input.key), Some(Input::Text(_)))
                || !bindings.outputs.contains_key(output.key)
            {
                return Err(InvalidBinding);
            }
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
            })));
        }
        let date_boundary = (id, version) == ("date.boundary", 1);
        // The saved and Studio authoring paths share only these v1 Date choices.
        if id == "date.boundary" && (!date_boundary || !exact_date_boundary_fields(action)) {
            return Err(InvalidBinding);
        }
        let lookup = (id, version) == ("data.lookup", 1);
        let date_parse = id == "date.parse";
        let text_format = id == "text.format";
        let map_columns = id == "data.map_columns";
        let extract_json = id == "data.extract_json";
        let file_info = id == "file.info";
        // This is a schema-only exception; File Info has no execution adapter here.
        if file_info
            && (version != 1
                || action.effect != catalog::Effect::Read
                || action.capabilities != ["file.read"]
                || !exact_authoring_fields(action, FILE_INFO_FIELDS))
        {
            return Err(InvalidBinding);
        }
        let exact_fields = match id {
            "system.wait" => Some(WAIT_DURATION_FIELDS),
            "date.parse" => Some(DATE_PARSE_FIELDS),
            "text.format" => Some(TEXT_FORMAT_FIELDS),
            "data.map_columns" => Some(MAP_COLUMNS_FIELDS),
            "text.regex" => Some(TEXT_REGEX_FIELDS),
            "data.extract_json" => Some(EXTRACT_JSON_FIELDS),
            _ => None,
        };
        if exact_fields.is_some_and(|fields| version != 1 || !exact_pure_fields(action, fields)) {
            return Err(InvalidBinding);
        }
        if lookup
            && (action.effect != catalog::Effect::Pure
                || !action.capabilities.is_empty()
                || action.fields.len() != 3
                || !action.fields.iter().all(lookup_field)
                || !["table", "key", "record"]
                    .iter()
                    .all(|key| action.fields.iter().any(|field| field.key == *key)))
        {
            return Err(InvalidBinding);
        }
        // Keep other file and table actions outside this authoring subset.
        let csv_read = (id, version) == ("csv.read", 1);
        let file_path = csv_read
            || file_info
            || matches!(
                (id, version),
                ("file.checksum" | "file.read_text" | "file.exists", 1)
            );
        let mut supplied = bindings.inputs.len() + bindings.outputs.len();
        for field in action.fields {
            let mode = if field.role == Role::Output {
                match bindings.outputs.get(field.key) {
                    Some(_)
                        if matches!(field.ty, FieldType::Text | FieldType::Boolean)
                            || (csv_read && field.ty == FieldType::DataTable)
                            || (map_columns
                                && field.key == "table"
                                && field.ty == FieldType::DataTable)
                            || (lookup && lookup_field(field))
                            || (file_info
                                && field.key == "info"
                                && field.ty == FieldType::Record)
                            || ((date_boundary || date_parse)
                                && field.key == "date"
                                && field.ty == FieldType::Date)
                            || ((id, version, field.key) == ("data.parse_json", 1, "value")
                                && field.ty == FieldType::JSON)
                            || (extract_json
                                && field.key == "value"
                                && field.ty == FieldType::JSON)
                            || (matches!(
                                (id, version, field.key),
                                ("text.split", 1, "parts") | ("text.regex", 1, "matches")
                            ) && field.ty == FieldType::List) =>
                    {
                        Some(catalog::Binding::Variable)
                    }
                    Some(_) => return Err(InvalidBinding),
                    None => None,
                }
            } else {
                match bindings.inputs.get(field.key) {
                    Some(Input::Text(value))
                        if field.ty == FieldType::Text
                            && match field.choices {
                                Choices::Unspecified => true,
                                Choices::Known(values) => values.contains(&value.as_str()),
                                Choices::Unconfirmed => false,
                            } =>
                    {
                        Some(catalog::Binding::Literal)
                    }
                    Some(Input::FilePath(_)) if file_path && field.ty == FieldType::FilePath => {
                        Some(catalog::Binding::Literal)
                    }
                    Some(Input::Date(_))
                        if date_boundary && field.key == "value" && field.ty == FieldType::Date =>
                    {
                        Some(catalog::Binding::Literal)
                    }
                    Some(Input::Duration(_))
                        if (id, version, field.key) == ("system.wait", 1, "duration")
                            && field.role == Role::Input
                            && field.ty == FieldType::Duration =>
                    {
                        Some(catalog::Binding::Literal)
                    }
                    Some(Input::Boolean(_)) if field.ty == FieldType::Boolean => {
                        Some(catalog::Binding::Literal)
                    }
                    Some(Input::Json(_))
                        if extract_json
                            && field.role == Role::Input
                            && field.key == "value"
                            && field.ty == FieldType::JSON =>
                    {
                        Some(catalog::Binding::Literal)
                    }
                    Some(Input::Variable(_))
                        if !extract_json
                            && field.choices == Choices::Unspecified
                            && (matches!(field.ty, FieldType::Text | FieldType::Boolean)
                                || (file_path && field.ty == FieldType::FilePath)
                                || (date_boundary
                                    && field.key == "value"
                                    && field.ty == FieldType::Date)
                                || (lookup && lookup_field(field))
                                || (map_columns
                                    && matches!(
                                        (field.key, &field.ty),
                                        ("table", FieldType::DataTable)
                                            | ("mapping", FieldType::Record)
                                    ))
                                || (text_format
                                    && field.key == "values"
                                    && field.ty == FieldType::Record)) =>
                    {
                        Some(catalog::Binding::Variable)
                    }
                    Some(_) => return Err(InvalidBinding),
                    None => None,
                }
            };
            match mode {
                Some(mode) if field.role.modes().contains(&mode) => supplied -= 1,
                None if !field.required => (),
                _ => return Err(InvalidBinding),
            }
        }
        if supplied != 0 {
            return Err(InvalidBinding);
        }
        if id == "system.log" {
            let Some(Input::Text(message)) = bindings.inputs.remove("message") else {
                return Err(InvalidBinding);
            };
            return Ok(Self::Log { message });
        }
        Ok(Self::Catalog(Box::new(CatalogAction {
            id,
            version,
            bindings,
        })))
    }

    pub(super) fn validate_scope(&self, variables: &crate::Variables) -> Result<(), EditError> {
        self.validate_scope_with_local(variables, None)
    }

    pub(super) fn validate_scope_with_local(
        &self,
        variables: &crate::Variables,
        local: Option<&Variable>,
    ) -> Result<(), EditError> {
        let Self::Catalog(node) = self else {
            return Ok(());
        };
        if (node.id, node.version) == (SET_VARIABLE_ID, 1) {
            let [_, output] = set_variable_text_fields().ok_or(InvalidBinding)?;
            let id = node
                .bindings
                .outputs
                .get(output.key)
                .ok_or(InvalidBinding)?;
            // Set variable requires an existing declaration, never an inline
            // prospective Local or an Input/other scalar with the same name.
            let variable = variables
                .by_id
                .get(id)
                .map(|index| &variables.ordered[*index])
                .ok_or(EditError::InvalidScope)?;
            return variable.validate_set_variable_text_destination(output);
        }
        let (_, action) = descriptor(node.id, node.version)?;
        for field in action.fields {
            let output = field.role == Role::Output;
            let reference = if output {
                node.bindings.outputs.get(field.key)
            } else if let Some(Input::Variable(id)) = node.bindings.inputs.get(field.key) {
                Some(id)
            } else {
                None
            };
            if let Some(id) = reference {
                let variable = local
                    .filter(|local| &local.id == id)
                    .or_else(|| {
                        variables
                            .by_id
                            .get(id)
                            .map(|index| &variables.ordered[*index])
                    })
                    .ok_or(EditError::InvalidScope)?;
                variable.validate_reference(field)?;
            }
        }
        Ok(())
    }

    pub(crate) fn edited(&self, binding: Binding) -> Result<Self, EditError> {
        let (id, version, change) = match binding {
            Binding::Condition(_) => return Err(InvalidBinding),
            Binding::Catalog(node) => {
                if node.id != self.id()
                    || node.version != self.version()
                    || node.incomplete_input()
                    || !node.valid_file_path_repair(self)
                {
                    return Err(InvalidBinding);
                }
                return Ok(Self::Catalog(node));
            }
            Binding::LogMessage(value) => (
                "system.log".to_owned(),
                1,
                Change::Input {
                    key: "message".into(),
                    value: Some(Input::Text(value)),
                },
            ),
            Binding::Field {
                action,
                version,
                change,
            } => (action, version, change),
        };
        if id != self.id() || version != self.version() {
            return Err(InvalidBinding);
        }
        let mut bindings = match self {
            Self::Log { message } => Bindings {
                inputs: BTreeMap::from([("message".into(), Input::Text(message.clone()))]),
                ..Default::default()
            },
            Self::Catalog(node) => node.bindings.clone(),
        };
        match change {
            Change::Input { key, value } => {
                // An unrelated blank in a loaded draft must not block repair.
                if matches!(&value, Some(Input::Text(s)) if TextField::blank(&id, version, &key, s).is_some()
                    || empty_delimiter(&id, version, &key, s))
                {
                    return Err(InvalidBinding);
                }
                update(&mut bindings.inputs, key, value)?;
            }
            Change::Output { key, value } => update(&mut bindings.outputs, key, value)?,
        }
        let candidate = Self::catalog(&id, version, bindings)?;
        if matches!(&candidate, Self::Catalog(node) if !node.valid_file_path_repair(self)) {
            return Err(InvalidBinding);
        }
        if candidate != *self
            && matches!(&candidate,Self::Log{message} if message.trim().is_empty())
        {
            return Err(InvalidBinding);
        }
        Ok(candidate)
    }
}

fn update<T>(
    values: &mut BTreeMap<String, T>,
    key: String,
    value: Option<T>,
) -> Result<(), EditError> {
    if let Some(value) = value {
        values.insert(key, value);
    } else {
        values.remove(&key).ok_or(InvalidBinding)?;
    }
    Ok(())
}
