//! Authoring subset. Catalog resolution does not imply runtime availability.
use crate::workflow::FilePathList;
use crate::{Action, Binding, Date, EditError, Id};
use lensweft_catalog::{self as catalog, Choices, FieldType, Kind, Role};
use std::collections::{BTreeMap, HashSet};
use EditError::InvalidBinding;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scalar {
    Text,
    Boolean,
    Integer,
    FilePath,
    /// Existing typed declaration for the exact admitted inert folder fields.
    FolderPath,
    /// Typed source or writable destination only where explicitly admitted.
    Date,
    /// Declaration and reference only. No table literal or cell coercion.
    DataTable,
    /// Reference-only on explicitly admitted fields. No literal or value coercion.
    Record,
    /// JSON destination on admitted fields. JSON input literals are separate from references.
    Json,
    /// Declared output or prior List<Text> source. No List literal,
    /// workflow input or generic collection conversion.
    List,
    /// Symbolic workflow-local workbook binding; never a literal/runtime handle.
    ExcelSession,
    /// Separate symbolic Local Word document identity, never an Office handle.
    WordSession,
    /// Symbolic browser session, never a driver or process handle.
    BrowserSession,
}

impl Scalar {
    fn matches(self, ty: &FieldType) -> bool {
        matches!(
            (self, ty),
            (Self::Text, FieldType::Text)
                | (Self::Boolean, FieldType::Boolean)
                | (Self::Integer, FieldType::Integer)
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
        // Excel sessions are symbolic Locals on only the exact approved Catalog
        // session fields. No generic FieldType/coercion or Workflow Input mode.
        if self.ty == Scalar::ExcelSession {
            if self.scope != Scope::Local {
                return Err(EditError::InvalidScope);
            }
            return if [
                "excel.create",
                "excel.open",
                "excel.list_sheets",
                "excel.read_range",
                "excel.close",
            ]
            .into_iter()
            .filter_map(crate::workflow::excel_session::excel_session_v1_fields)
            .any(|fields| {
                fields.iter().any(|canonical| {
                    canonical.ty == FieldType::ExcelSession && std::ptr::eq(canonical, field)
                })
            }) {
                Ok(())
            } else {
                Err(InvalidBinding)
            };
        }
        if self.ty == Scalar::WordSession {
            if self.scope != Scope::Local {
                return Err(EditError::InvalidScope);
            }
            return crate::workflow::word_session::is_exact_session_field(field)
                .then_some(())
                .ok_or(InvalidBinding);
        }
        if self.ty == Scalar::BrowserSession {
            if self.scope != Scope::Local {
                return Err(EditError::InvalidScope);
            }
            return crate::workflow::browser::is_exact_session_field(field)
                .then_some(())
                .ok_or(InvalidBinding);
        }
        // Only workflow inputs are definitely assigned at every insertion site.
        if (field.role == Role::Output) != matches!(self.scope, Scope::Output | Scope::Local) {
            return Err(EditError::InvalidScope);
        }
        if self.ty == Scalar::FolderPath {
            return if file_mkdir_authoring_fields().is_some_and(|fields| {
                fields
                    .into_iter()
                    .any(|canonical| std::ptr::eq(canonical, field))
            }) || file_list_authoring_fields()
                .is_some_and(|[folder, ..]| std::ptr::eq(folder, field))
                || system_choose_folder_authoring_field()
                    .is_some_and(|output| std::ptr::eq(output, field))
                || file_unzip_authoring_fields()
                    .is_some_and(|[_, folder, _, _]| std::ptr::eq(folder, field))
            {
                Ok(())
            } else {
                Err(InvalidBinding)
            };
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
    /// Only for a Text port of a Call. Log has its own structured binding.
    TextParts(Vec<crate::MessagePart>),
    TargetRef(crate::workflow::browser::TargetRef),
    Text(String),
    Boolean(bool),
    FilePath(String),
    /// Opaque folder configuration, admitted only for exact typed folder inputs.
    FolderPath(String),
    Date(Date),
    /// Signed literal admitted only by Date Add v1 at in.amount.
    Integer(i64),
    /// Inert Duration admitted only by its exact Action version and directed input.
    Duration(crate::workflow::DurationLiteral),
    /// Explicit typed literal; admitted only by Extract JSON v1 at in.value.
    Json(crate::workflow::JsonLiteral),
    /// Ordered physical page indexes for exact inert PDF Extract and Split inputs.
    PdfPageList(crate::workflow::PdfPageList),
    /// Ordered opaque FilePath strings for the exact ZIP and PDF Merge authoring profiles.
    FilePathList(crate::workflow::FilePathList),
    Variable(Id),
}

impl Input {
    pub(super) fn file_path_literal_allowed(value: &str, incumbent: Option<&Self>) -> bool {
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
    pub(crate) text_parts: Option<Vec<crate::MessagePart>>,
    // Only the directed Sort transaction can set this. Never a generic Input.
    pub(crate) sort_columns: Option<crate::workflow::JsonLiteral>,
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

    /// Historical blank FolderPath is readable form data, not a valid new insert.
    pub(super) fn new_file_list_folder_is_blank(&self) -> bool {
        is_file_list_insert_profile(self.id, self.version)
            && matches!(self.bindings.inputs.get("folder"),
                Some(Input::FolderPath(raw)) if raw.trim().is_empty())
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

pub const SYSTEM_CHOOSE_FOLDER_ID: &str = "system.choose_folder";
pub const SYSTEM_CHOOSE_FILE_ID: &str = "system.choose_file";

/// Signed, inert Choose File authoring. Descriptor capability is not a grant.
pub fn system_choose_file_authoring_fields() -> Option<[&'static catalog::Field; 2]> {
    let entry = catalog::resolve(SYSTEM_CHOOSE_FILE_ID, Some(1)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    if entry.id != SYSTEM_CHOOSE_FILE_ID
        || entry.group.id != "system"
        || entry.subgroup != "system"
        || entry.icon != "file"
        || action.version != 1
        || action.effect != catalog::Effect::Conditional
        || action.capabilities != ["user.prompt"]
    {
        return None;
    }
    let [filter @ catalog::Field {
        key: "filter",
        role: Role::Input,
        ty: FieldType::Text,
        required: false,
        choices: Choices::Unspecified,
    }, output @ catalog::Field {
        key: "file",
        role: Role::Output,
        ty: FieldType::FilePath,
        required: true,
        choices: Choices::Unspecified,
    }] = action.fields
    else {
        return None;
    };
    Some([filter, output])
}

/// Signed Choose Folder v1, without a chooser or path access.
pub fn system_choose_folder_authoring_field() -> Option<&'static catalog::Field> {
    let entry = catalog::resolve(SYSTEM_CHOOSE_FOLDER_ID, Some(1)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    if entry.id != SYSTEM_CHOOSE_FOLDER_ID
        || entry.group.id != "system"
        || entry.subgroup != "system"
        || entry.icon != "resources"
        || action.version != 1
        || action.effect != catalog::Effect::Conditional
        || action.capabilities != ["user.prompt"]
    {
        return None;
    }
    let [output @ catalog::Field {
        key: "folder",
        role: Role::Output,
        ty: FieldType::FolderPath,
        required: true,
        choices: Choices::Unspecified,
    }] = action.fields
    else {
        return None;
    };
    Some(output)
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
const DATE_ADD_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("value", Role::Input, FieldType::Date, true),
    ("amount", Role::Input, FieldType::Integer, true),
    ("unit", Role::Input, FieldType::Text, true),
    ("date", Role::Output, FieldType::Date, true),
];
const DATE_PARSE_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("text", Role::Input, FieldType::Text, true),
    ("format", Role::Input, FieldType::Text, true),
    ("timezone", Role::Input, FieldType::Text, false),
    ("date", Role::Output, FieldType::Date, true),
];
const DATE_FORMAT_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("value", Role::Input, FieldType::Any, true),
    ("format", Role::Input, FieldType::Text, true),
    ("locale", Role::Input, FieldType::Text, false),
    ("text", Role::Output, FieldType::Text, true),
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

pub const SET_VARIABLE_ID: &str = catalog::SET_VARIABLE_ID;
pub const SET_VARIABLE_SCALAR_VERSION: u32 = catalog::SET_VARIABLE_SCALAR_VERSION;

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

/// The exact two directed rows of Set v2. Any remains catalog metadata; it
/// is never interpreted by generic field validation or a stored variable.
pub fn set_variable_scalar_fields() -> Option<[&'static catalog::Field; 2]> {
    let (_, action) = descriptor(SET_VARIABLE_ID, SET_VARIABLE_SCALAR_VERSION).ok()?;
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

/// The largest Text literal Set Variable v2 may author; one run value holds no more.
pub const SET_VARIABLE_TEXT_MAX_BYTES: usize = 8192;

/// Shape only; the document and runtime separately revalidate declaration
/// identity, type, scope and definite assignment at the actual node.
fn set_variable_scalar_shape(bindings: &Bindings) -> Result<(&Input, &Id), EditError> {
    let [input, output] = set_variable_scalar_fields().ok_or(InvalidBinding)?;
    if bindings.inputs.len() != 1 || bindings.outputs.len() != 1 {
        return Err(InvalidBinding);
    }
    let value = bindings.inputs.get(input.key).ok_or(InvalidBinding)?;
    let destination = bindings.outputs.get(output.key).ok_or(InvalidBinding)?;
    match value {
        Input::Text(_) | Input::Boolean(_) | Input::Integer(_) => {}
        Input::Variable(source) if source != destination => {}
        _ => return Err(InvalidBinding),
    }
    Ok((value, destination))
}

/// Exact Set v2 declaration proof. Only a declared writable Local/Output
/// of the same closed type is eligible. Produced references are still just
/// shape-valid here: the enclosing workflow proves the earlier assignment.
pub fn set_variable_scalar_type(
    bindings: &Bindings,
    variables: &[Variable],
) -> Result<Scalar, EditError> {
    fn unique<'a>(variables: &'a [Variable], id: &Id) -> Result<&'a Variable, EditError> {
        let mut found = variables.iter().filter(|variable| &variable.id == id);
        let variable = found.next().ok_or(EditError::InvalidScope)?;
        if found.next().is_some() {
            return Err(EditError::InvalidScope);
        }
        Ok(variable)
    }

    let (value, destination) = set_variable_scalar_shape(bindings)?;
    let target = unique(variables, destination)?;
    if !matches!(target.scope, Scope::Local | Scope::Output) {
        return Err(EditError::InvalidScope);
    }
    let kind = match value {
        Input::Text(_) => Scalar::Text,
        Input::Boolean(_) => Scalar::Boolean,
        Input::Integer(_) => Scalar::Integer,
        Input::Variable(source) => unique(variables, source)?.ty,
        _ => return Err(InvalidBinding),
    };
    if !matches!(kind, Scalar::Text | Scalar::Boolean | Scalar::Integer) || target.ty != kind {
        return Err(InvalidBinding);
    }
    Ok(kind)
}

pub const FILE_WRITE_TEXT_ID: &str = "file.write_text";

/// The exact authoring-only File Write Text shape. This is not a capability or
/// an executor: neither an input path nor its result declaration is a file handle.
pub fn file_write_text_authoring_fields() -> Option<[&'static catalog::Field; 5]> {
    let (_, action) = descriptor(FILE_WRITE_TEXT_ID, 1).ok()?;
    if action.effect != catalog::Effect::Conditional || action.capabilities != ["file.write"] {
        return None;
    }
    let [path, text, collision, encoding, output] = action.fields else {
        return None;
    };
    let expected = [
        (
            "path",
            Role::Input,
            FieldType::FilePath,
            true,
            Choices::Unspecified,
        ),
        (
            "text",
            Role::Input,
            FieldType::Text,
            true,
            Choices::Unspecified,
        ),
        (
            "collision",
            Role::Input,
            FieldType::Text,
            true,
            Choices::Known(&[catalog::FILE_WRITE_TEXT_FAIL_IF_EXISTS]),
        ),
        (
            "encoding",
            Role::Input,
            FieldType::Text,
            false,
            Choices::Known(&[catalog::FILE_WRITE_TEXT_UTF8]),
        ),
        (
            "file",
            Role::Output,
            FieldType::FilePath,
            true,
            Choices::Unspecified,
        ),
    ];
    for (field, (key, role, ty, required, choices)) in action.fields.iter().zip(expected) {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, required, &choices)
        {
            return None;
        }
    }
    Some([path, text, collision, encoding, output])
}

fn file_write_text_bindings(bindings: &Bindings) -> Result<(), EditError> {
    let [path, text, collision, encoding, output] =
        file_write_text_authoring_fields().ok_or(InvalidBinding)?;
    let destination = bindings.outputs.get(output.key).ok_or(InvalidBinding)?;
    let encoding_valid = match bindings.inputs.get(encoding.key) {
        None => true,
        Some(Input::Text(value)) => value == catalog::FILE_WRITE_TEXT_UTF8,
        _ => false,
    };
    if bindings.outputs.len() != 1
        || bindings.inputs.len() != 3 + usize::from(bindings.inputs.contains_key(encoding.key))
        || !matches!(
            bindings.inputs.get(text.key),
            Some(Input::Text(_) | Input::Variable(_))
        )
        || !matches!(
            bindings.inputs.get(collision.key),
            Some(Input::Text(policy)) if policy == catalog::FILE_WRITE_TEXT_FAIL_IF_EXISTS
        )
        || !encoding_valid
    {
        return Err(InvalidBinding);
    }
    match bindings.inputs.get(path.key) {
        Some(Input::FilePath(value)) if !value.trim().is_empty() => Ok(()),
        Some(Input::Variable(source)) if source != destination => Ok(()),
        _ => Err(InvalidBinding),
    }
}

// Exact authoring-only profile. FilePath values remain opaque workflow data.
pub(crate) fn is_csv_write_insert_profile(id: &str, version: u32) -> bool {
    (id, version) == ("csv.write", 1)
}

/// Existing persisted CSV Write v1 supports only directed Table and Path edits.
pub(crate) fn csv_write_saved_input_change(id: &str, version: u32, change: &Change) -> bool {
    is_csv_write_insert_profile(id, version)
        && match change {
            Change::Input {
                key,
                value: Some(Input::Variable(_)),
            } => matches!(key.as_str(), "table" | "path"),
            Change::Input {
                key,
                value: Some(Input::FilePath(_)),
            } => key == "path",
            _ => false,
        }
}

fn validate_csv_write_insert(
    action: &catalog::Action,
    bindings: &Bindings,
) -> Result<(), EditError> {
    let [table, path, collision, delimiter, output] = action.fields else {
        return Err(InvalidBinding);
    };
    if action.effect != catalog::Effect::Conditional
        || action.capabilities != ["file.write"]
        || bindings.inputs.len() != 3
        || bindings.outputs.len() != 1
    {
        return Err(InvalidBinding);
    }
    for (field, key, role, ty, required, choices) in [
        (
            table,
            "table",
            Role::Input,
            FieldType::DataTable,
            true,
            Choices::Unspecified,
        ),
        (
            path,
            "path",
            Role::Input,
            FieldType::FilePath,
            true,
            Choices::Unspecified,
        ),
        (
            collision,
            "collision",
            Role::Input,
            FieldType::Text,
            true,
            Choices::Unconfirmed,
        ),
        (
            delimiter,
            "delimiter",
            Role::Input,
            FieldType::Text,
            false,
            Choices::Unspecified,
        ),
        (
            output,
            "file",
            Role::Output,
            FieldType::FilePath,
            true,
            Choices::Unspecified,
        ),
    ] {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, required, &choices)
        {
            return Err(InvalidBinding);
        }
    }

    let destination = bindings.outputs.get(output.key).ok_or(InvalidBinding)?;
    // The three admitted inputs are required. Delimiter is deliberately
    // unapproved, including an explicit empty value; don't normalize it.
    if !matches!(bindings.inputs.get(table.key), Some(Input::Variable(source)) if source != destination)
        || !matches!(bindings.inputs.get(collision.key), Some(Input::Text(raw)) if raw == "fail")
    {
        return Err(InvalidBinding);
    }
    match bindings.inputs.get(path.key) {
        Some(Input::FilePath(raw)) if !raw.trim().is_empty() => Ok(()),
        Some(Input::Variable(source)) if source != destination => Ok(()),
        _ => Err(InvalidBinding),
    }
}

pub(crate) fn is_file_mkdir_insert_profile(id: &str, version: u32) -> bool {
    (id, version) == ("file.mkdir", 1)
}

/// Exact signed v1 same-key FolderPath fields for inert Insert and reopen.
/// There is no collision member, path resolution, or execution capability here.
pub fn file_mkdir_authoring_fields() -> Option<[&'static catalog::Field; 2]> {
    let (_, action) = descriptor("file.mkdir", 1).ok()?;
    let [folder, result] = action.fields else {
        return None;
    };
    (action.effect == catalog::Effect::Conditional
        && action.capabilities == ["file.write"]
        && [folder, result]
            .into_iter()
            .zip([Role::Input, Role::Output])
            .all(|(field, role)| {
                field.key == "folder"
                    && field.role == role
                    && field.ty == FieldType::FolderPath
                    && field.required
                    && field.choices == Choices::Unspecified
            }))
    .then_some([folder, result])
}

fn validate_file_mkdir_insert(bindings: &Bindings) -> Result<(), EditError> {
    let [folder, result] = file_mkdir_authoring_fields().ok_or(InvalidBinding)?;
    let destination = bindings.outputs.get(result.key).ok_or(InvalidBinding)?;
    if bindings.inputs.len() != 1 || bindings.outputs.len() != 1 {
        return Err(InvalidBinding);
    }
    // The original v1 wire accepts a nonblank opaque literal or a distinct
    // Workflow Input reference. Preserve the delivered value, not its trim.
    match bindings.inputs.get(folder.key) {
        Some(Input::FolderPath(folder)) if !folder.trim().is_empty() => Ok(()),
        Some(Input::Variable(source)) if source != destination => Ok(()),
        _ => Err(InvalidBinding),
    }
}

pub(crate) fn is_file_unzip_insert_profile(id: &str, version: u32) -> bool {
    (id, version) == ("file.unzip", 1)
}

/// Exact signed Extract Archive v1: typed workflow operands, not file handles.
pub fn file_unzip_authoring_fields() -> Option<[&'static catalog::Field; 4]> {
    let (_, action) = descriptor("file.unzip", 1).ok()?;
    let [source, folder, collision, files] = action.fields else {
        return None;
    };
    let expected = [
        (
            "source",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            "destination",
            Role::Input,
            FieldType::FolderPath,
            Choices::Unspecified,
        ),
        (
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        ("files", Role::Output, FieldType::List, Choices::Unspecified),
    ];
    (action.effect == catalog::Effect::Mutation
        && action.capabilities == ["file.read", "file.write"]
        && action
            .fields
            .iter()
            .zip(expected)
            .all(|(field, (key, role, ty, choices))| {
                field.key == key
                    && field.role == role
                    && field.ty == ty
                    && field.required
                    && field.choices == choices
            }))
    .then_some([source, folder, collision, files])
}

fn validate_file_unzip_insert(bindings: &Bindings) -> Result<(), EditError> {
    let [source, folder, collision, files] = file_unzip_authoring_fields().ok_or(InvalidBinding)?;
    let output = bindings.outputs.get(files.key).ok_or(InvalidBinding)?;
    if bindings.inputs.len() != 3
        || bindings.outputs.len() != 1
        || !matches!(bindings.inputs.get(collision.key), Some(Input::Text(value)) if value == "fail")
    {
        return Err(InvalidBinding);
    }
    for field in [source, folder] {
        match (&field.ty, bindings.inputs.get(field.key)) {
            (FieldType::FilePath, Some(Input::FilePath(value)))
            | (FieldType::FolderPath, Some(Input::FolderPath(value)))
                if !value.trim().is_empty() => {}
            (_, Some(Input::Variable(id))) if id != output => {}
            _ => return Err(InvalidBinding),
        }
    }
    Ok(())
}

pub(crate) fn is_file_list_insert_profile(id: &str, version: u32) -> bool {
    (id, version) == ("file.list", 1)
}

/// Directed historical saved File List operands only. No result edit or
/// generic binding replacement. All path bytes remain opaque.
pub(crate) fn file_list_saved_input_change(id: &str, version: u32, change: &Change) -> bool {
    is_file_list_insert_profile(id, version)
        && match change {
            Change::Input {
                key,
                value: Some(Input::FolderPath(_) | Input::Variable(_)),
            } if key == "folder" => true,
            Change::Input {
                key,
                value: None | Some(Input::Text(_) | Input::Variable(_)),
            } if key == "pattern" => true,
            _ => false,
        }
}

/// Exact signed File List v1 inert typed fields. A descriptor is not file access.
pub fn file_list_authoring_fields() -> Option<[&'static catalog::Field; 3]> {
    const EXPECTED: &[(&str, Role, FieldType, bool)] = &[
        ("folder", Role::Input, FieldType::FolderPath, true),
        ("pattern", Role::Input, FieldType::Text, false),
        ("files", Role::Output, FieldType::List, true),
    ];
    let (_, action) = descriptor("file.list", 1).ok()?;
    let [folder, pattern, files] = action.fields else {
        return None;
    };
    (action.effect == catalog::Effect::Read
        && action.capabilities == ["file.read"]
        && action
            .fields
            .iter()
            .zip(EXPECTED)
            .all(|(field, (key, role, ty, required))| {
                field.key == *key
                    && &field.role == role
                    && &field.ty == ty
                    && field.required == *required
                    && field.choices == Choices::Unspecified
            }))
    .then_some([folder, pattern, files])
}

fn validate_file_list_insert(bindings: &Bindings) -> Result<(), EditError> {
    let [folder, pattern, files] = file_list_authoring_fields().ok_or(InvalidBinding)?;
    let destination = bindings.outputs.get(files.key).ok_or(InvalidBinding)?;
    let pattern = bindings.inputs.get(pattern.key);
    if bindings.inputs.len() != 1 + usize::from(pattern.is_some())
        || bindings.outputs.len() != 1
        || !matches!(pattern, None | Some(Input::Text(_) | Input::Variable(_)))
        || matches!(pattern, Some(Input::Variable(source)) if source == destination)
    {
        return Err(InvalidBinding);
    }

    // Existing v1 wire may carry the authored opaque bytes even when a legacy
    // literal is blank. Only new insertion adds the nonblank fence.
    match bindings.inputs.get(folder.key) {
        Some(Input::FolderPath(_)) => Ok(()),
        Some(Input::Variable(source)) if source != destination => Ok(()),
        _ => Err(InvalidBinding),
    }
}

const EXCEL_CREATE_FILE_ID: &str = "excel.create_file";

pub(crate) fn is_file_copy_insert_profile(id: &str, version: u32) -> bool {
    (id, version) == ("file.copy", 1)
}

pub(crate) fn is_file_move_insert_profile(id: &str, version: u32) -> bool {
    (id, version) == ("file.move", 1)
}

/// The exact persisted transfer profiles admit only a directed path edit.
/// Policy, output assignment, other versions and wholesale replacement stay
/// outside this saved surface. The existing constructor owns final alias,
/// requiredness and opaque authored-value checks.
pub(crate) fn file_transfer_saved_input_change(id: &str, version: u32, change: &Change) -> bool {
    (is_file_copy_insert_profile(id, version) || is_file_move_insert_profile(id, version))
        && matches!(change, Change::Input {
            key,
            value: Some(Input::FilePath(_) | Input::Variable(_)),
        } if key == "source" || key == "destination")
}

/// Signed File Copy v1 fields for the previously approved inert authoring profile.
/// The unconfirmed Catalog choice is still unconfirmed; only this editor admits
/// an explicitly authored tagged Text "fail". Nothing here resolves a path.
pub fn file_copy_authoring_fields() -> Option<[&'static catalog::Field; 4]> {
    file_transfer_authoring_fields(
        "file.copy",
        catalog::Effect::Conditional,
        &["file.read", "file.write"],
    )
}

/// Signed File Move v1 fields for the separately approved inert authoring profile.
/// The descriptor's Mutation and file.delete metadata are checked, not granted.
pub fn file_move_authoring_fields() -> Option<[&'static catalog::Field; 4]> {
    file_transfer_authoring_fields(
        "file.move",
        catalog::Effect::Mutation,
        &["file.read", "file.write", "file.delete"],
    )
}

fn file_transfer_authoring_fields(
    id: &str,
    effect: catalog::Effect,
    capabilities: &[&str],
) -> Option<[&'static catalog::Field; 4]> {
    let (_, action) = descriptor(id, 1).ok()?;
    let [source, destination, collision, file] = action.fields else {
        return None;
    };
    let expected = [
        (
            "source",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            "destination",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            "file",
            Role::Output,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
    ];
    (action.effect == effect
        && action.capabilities == capabilities
        && action
            .fields
            .iter()
            .zip(expected)
            .all(|(field, (key, role, ty, choices))| {
                field.key == key
                    && field.role == role
                    && field.ty == ty
                    && field.required
                    && field.choices == choices
            }))
    .then_some([source, destination, collision, file])
}

fn validate_file_transfer_insert(
    fields: Option<[&catalog::Field; 4]>,
    bindings: &Bindings,
) -> Result<(), EditError> {
    let [source, destination, collision, file] = fields.ok_or(InvalidBinding)?;
    let result = bindings.outputs.get(file.key).ok_or(InvalidBinding)?;
    let source = bindings.inputs.get(source.key);
    let destination = bindings.inputs.get(destination.key);
    if bindings.inputs.len() != 3
        || bindings.outputs.len() != 1
        || !matches!(bindings.inputs.get(collision.key), Some(Input::Text(value)) if value == "fail")
        // Equality here is only of exact authored bindings, not path identity.
        || source == destination
    {
        return Err(InvalidBinding);
    }
    for operand in [source, destination] {
        match operand {
            Some(Input::FilePath(value)) if !value.trim().is_empty() => (),
            Some(Input::Variable(id)) if id != result => (),
            _ => return Err(InvalidBinding),
        }
    }
    Ok(())
}

pub(crate) fn is_excel_create_file_insert_profile(id: &str, version: u32) -> bool {
    (id, version) == (EXCEL_CREATE_FILE_ID, 1)
}

/// Resolve the signed fields for the exact inert Excel Create File v1 profile.
pub fn excel_create_file_v1_fields() -> Option<[&'static catalog::Field; 5]> {
    let (_, action) = descriptor(EXCEL_CREATE_FILE_ID, 1).ok()?;
    let [table, path, sheet, collision, output] = action.fields else {
        return None;
    };
    if action.effect != catalog::Effect::Conditional || action.capabilities != ["file.write"] {
        return None;
    }
    let expected = [
        (
            "table",
            Role::Input,
            FieldType::DataTable,
            Choices::Unspecified,
        ),
        (
            "path",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        ("sheet", Role::Input, FieldType::Text, Choices::Unspecified),
        (
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            "file",
            Role::Output,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
    ];
    for (field, (key, role, ty, choices)) in action.fields.iter().zip(expected) {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, true, &choices)
        {
            return None;
        }
    }
    Some([table, path, sheet, collision, output])
}

/// The exact inert Excel Create File worksheet literal contract.
pub fn excel_create_file_sheet_valid(value: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= 31
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
}

/// The exact inert Excel Create File opaque path literal contract.
pub fn excel_create_file_path_valid(value: &str) -> bool {
    bounded_nonblank(value, 1024)
}

fn validate_excel_create_file_insert(bindings: &Bindings) -> Result<(), EditError> {
    let [table, path, sheet, collision, output] =
        excel_create_file_v1_fields().ok_or(InvalidBinding)?;
    let destination = bindings.outputs.get(output.key).ok_or(InvalidBinding)?;
    if bindings.inputs.len() != 4
        || bindings.outputs.len() != 1
        || !matches!(bindings.inputs.get(table.key), Some(Input::Variable(source)) if source != destination)
        || !matches!(bindings.inputs.get(sheet.key), Some(Input::Text(raw)) if excel_create_file_sheet_valid(raw))
        || !matches!(bindings.inputs.get(collision.key), Some(Input::Text(raw)) if raw == "fail")
    {
        return Err(InvalidBinding);
    }
    // This byte limit applies only to this decoded opaque literal. A declared
    // reference is only checked for ID/type/scope, never resolved to a value here.
    match bindings.inputs.get(path.key) {
        Some(Input::FilePath(raw)) if excel_create_file_path_valid(raw) => Ok(()),
        Some(Input::Variable(source)) if source != destination => Ok(()),
        _ => Err(InvalidBinding),
    }
}

pub const EXCEL_READ_FILE_ID: &str = "excel.read_file";

/// Exact signed fields for inert workbook-read authoring. This grants no I/O.
pub fn excel_read_file_v1_fields() -> Option<[&'static catalog::Field; 4]> {
    let (_, action) = descriptor(EXCEL_READ_FILE_ID, 1).ok()?;
    let rows: &[catalog::Field; 4] = action.fields.try_into().ok()?;
    const FIELDS: [(&str, Role, FieldType, bool); 4] = [
        ("path", Role::Input, FieldType::FilePath, true),
        ("sheet", Role::Input, FieldType::Text, true),
        ("range", Role::Input, FieldType::Text, false),
        ("table", Role::Output, FieldType::DataTable, true),
    ];
    (action.effect == catalog::Effect::Read
        && action.capabilities == ["file.read"]
        && rows
            .iter()
            .zip(FIELDS)
            .all(|(row, (key, role, ty, required))| {
                (row.key, &row.role, &row.ty, row.required, &row.choices)
                    == (key, &role, &ty, required, &Choices::Unspecified)
            }))
    .then(|| rows.each_ref())
}

pub(crate) fn excel_read_file_saved_change(id: &str, version: u32, change: &Change) -> bool {
    if (id, version) != (EXCEL_READ_FILE_ID, 1) {
        return false;
    }
    match change {
        Change::Output {
            key,
            value: Some(_),
        } => key == "table",
        Change::Input {
            key,
            value: Some(Input::FilePath(_)),
        } => key == "path",
        Change::Input {
            key,
            value: Some(Input::Variable(_)),
        } => {
            matches!(key.as_str(), "path" | "sheet" | "range")
        }
        Change::Input {
            key,
            value: Some(Input::Text(_)),
        } => {
            matches!(key.as_str(), "sheet" | "range")
        }
        Change::Input { key, value: None } => key == "range",
        _ => false,
    }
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

pub(crate) fn exact_pure_fields(
    action: &catalog::Action,
    expected: &[(&str, Role, FieldType, bool)],
) -> bool {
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

pub(crate) fn is_request_input_v2_profile(id: &str, version: u32) -> bool {
    (id, version)
        == (
            catalog::SYSTEM_REQUEST_INPUT_ID,
            catalog::SYSTEM_REQUEST_INPUT_VERSION,
        )
}

/// Validate the closed, authoring-only schema for exactly Request Input v2.
pub fn request_input_schema_valid(schema: &crate::workflow::JsonLiteral) -> bool {
    if schema.compact_wire_bytes() > 8192 {
        return false;
    }
    let Some(root) = schema.as_value().as_object() else {
        return false;
    };
    if root.len() != 2
        || root
            .get("schema_version")
            .and_then(serde_json::Value::as_number)
            .is_none_or(|n| n.as_str() != "1")
    {
        return false;
    }
    let Some(fields) = root.get("fields").and_then(serde_json::Value::as_array) else {
        return false;
    };
    if !(1..=16).contains(&fields.len()) {
        return false;
    }
    let mut keys = HashSet::new();
    fields.iter().all(|entry| {
        let Some(field) = entry.as_object() else {
            return false;
        };
        let Some(key) = field.get("key").and_then(serde_json::Value::as_str) else {
            return false;
        };
        field.len() == 4
            && key.len() <= 64
            && Id::new(key).is_ok()
            && keys.insert(key)
            && field
                .get("label")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|label| bounded_nonblank(label, 160))
            && matches!(
                field.get("type").and_then(serde_json::Value::as_str),
                Some("Text" | "Boolean")
            )
            && field
                .get("required")
                .and_then(serde_json::Value::as_bool)
                .is_some()
    })
}

fn request_input_v2_fields(action: &catalog::Action) -> Option<[&'static catalog::Field; 3]> {
    let [schema, timeout, values] = action.fields else {
        return None;
    };
    if action.effect != catalog::Effect::Conditional || action.capabilities != ["user.prompt"] {
        return None;
    }
    for (field, role, key, ty) in [
        (schema, Role::Input, "schema", FieldType::JSON),
        (timeout, Role::Input, "timeout", FieldType::Duration),
        (values, Role::Output, "values", FieldType::Record),
    ] {
        if (
            &field.role,
            field.key,
            &field.ty,
            field.required,
            &field.choices,
        ) != (&role, key, &ty, true, &Choices::Unspecified)
        {
            return None;
        }
    }
    Some([schema, timeout, values])
}

fn validate_request_input_v2(
    action: &catalog::Action,
    bindings: &Bindings,
) -> Result<(), EditError> {
    let [schema, timeout, values] = request_input_v2_fields(action).ok_or(InvalidBinding)?;
    if bindings.inputs.len() != 2
        || bindings.outputs.len() != 1
        || !matches!(bindings.inputs.get(schema.key), Some(Input::Json(value)) if request_input_schema_valid(value))
        || !matches!(bindings.inputs.get(timeout.key), Some(Input::Duration(value)) if value.request_input_timeout().is_some())
        || !bindings.outputs.contains_key(values.key)
    {
        return Err(InvalidBinding);
    }
    Ok(())
}

/// Only the existing required fields of an exact saved Request Input v2.
pub(crate) fn request_input_v2_saved_change(id: &str, version: u32, change: &Change) -> bool {
    if !is_request_input_v2_profile(id, version) {
        return false;
    }
    let Some([schema, timeout, values]) = descriptor(id, version)
        .ok()
        .and_then(|(_, action)| request_input_v2_fields(action))
    else {
        return false;
    };
    match change {
        Change::Input {
            key,
            value: Some(Input::Json(_)),
        } => key == schema.key,
        Change::Input {
            key,
            value: Some(Input::Duration(duration)),
        } => key == timeout.key && duration.request_input_timeout().is_some(),
        Change::Output {
            key,
            value: Some(_),
        } => key == values.key,
        _ => false,
    }
}

pub(crate) fn is_confirm_insert_profile(id: &str, version: u32) -> bool {
    (id, version)
        == (
            catalog::SYSTEM_CONFIRM_ID,
            catalog::SYSTEM_CONFIRM_AUTHORING_VERSION,
        )
}

fn validate_confirm_insert(action: &catalog::Action, bindings: &Bindings) -> Result<(), EditError> {
    let [message, timeout, approved] = action.fields else {
        return Err(InvalidBinding);
    };
    if action.effect != catalog::Effect::Conditional || action.capabilities != ["user.prompt"] {
        return Err(InvalidBinding);
    }
    for (field, role, key, ty) in [
        (message, Role::Input, "message", FieldType::Text),
        (timeout, Role::Input, "timeout", FieldType::Duration),
        (approved, Role::Output, "approved", FieldType::Boolean),
    ] {
        if (
            &field.role,
            field.key,
            &field.ty,
            field.required,
            &field.choices,
        ) != (&role, key, &ty, true, &Choices::Unspecified)
        {
            return Err(InvalidBinding);
        }
    }
    let destination = bindings.outputs.get(approved.key).ok_or(InvalidBinding)?;
    let message_ok = match bindings.inputs.get(message.key) {
        Some(Input::Text(text)) => !text.trim().is_empty() && text.len() <= 8192,
        Some(Input::Variable(source)) => source != destination,
        _ => false,
    };
    if bindings.inputs.len() != 2
        || bindings.outputs.len() != 1
        || !message_ok
        || !matches!(bindings.inputs.get(timeout.key), Some(Input::Duration(value)) if value.confirm_timeout().is_some())
    {
        return Err(InvalidBinding);
    }
    Ok(())
}

pub(crate) fn is_http_get(id: &str, version: u32) -> bool {
    id == catalog::HTTP_REQUEST_ID && catalog::is_http_get_version(version)
}

/// Only the shape. Whether the text names a server is for the run and its check.
fn validate_http_get(version: u32, bindings: &Bindings) -> Result<(), EditError> {
    let table = version == catalog::HTTP_TABLE_VERSION;
    let key = if table { "table" } else { "text" };
    let destination = bindings.outputs.get(key).ok_or(InvalidBinding)?;
    if table
        && crate::web_table::Projection::from_input(bindings.inputs.get("projection")).is_none()
    {
        return Err(InvalidBinding);
    }
    let sound = |(key, input): (&String, &Input)| match (key.as_str(), input) {
        ("host", Input::Text(text)) => bounded_nonblank(text, 260),
        ("path", Input::Text(text)) => bounded_nonblank(text, 8192),
        ("path", Input::Variable(source)) => source != destination,
        ("connection", Input::Text(text)) => bounded_nonblank(text, 128),
        ("timeout", Input::Integer(seconds)) => *seconds > 0,
        ("projection", Input::Json(_)) => table,
        _ => false,
    };
    let required = ["host", "path"].map(|key| bindings.inputs.contains_key(key));
    if required != [true; 2] || bindings.outputs.len() != 1 || !bindings.inputs.iter().all(sound) {
        return Err(InvalidBinding);
    }
    Ok(())
}

pub(crate) fn is_rename_insert_profile(id: &str, version: u32) -> bool {
    (id, version)
        == (
            catalog::FILE_RENAME_ID,
            catalog::FILE_RENAME_AUTHORING_VERSION,
        )
}

/// The existing Rename v2 profile also permits these exact directed saved edits.
/// The same whole-profile validator retains the immutable fail policy and bounds.
pub(crate) fn rename_saved_field_change(id: &str, version: u32, change: &Change) -> bool {
    is_rename_insert_profile(id, version)
        && match change {
            Change::Input {
                key,
                value: Some(Input::FilePath(_) | Input::Variable(_)),
            } => key == "source",
            Change::Input {
                key,
                value: Some(Input::Text(_)),
            } => key == "name",
            Change::Output {
                key,
                value: Some(_),
            } => key == "file",
            _ => false,
        }
}

fn bounded_nonblank(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max
}

fn file_rename_source_valid(value: &str) -> bool {
    bounded_nonblank(value, 1024)
}

fn file_rename_basename_valid(value: &str) -> bool {
    bounded_nonblank(value, 255)
        && !matches!(value, "." | "..")
        && !value
            .chars()
            .any(|c| matches!(c, '/' | '\\') || c.is_control())
}
fn validate_rename_insert(action: &catalog::Action, bindings: &Bindings) -> Result<(), EditError> {
    let [source, name, collision, output] = action.fields else {
        return Err(InvalidBinding);
    };
    if action.effect != catalog::Effect::Mutation
        || action.capabilities != ["file.write", "file.delete"]
        || bindings.inputs.len() != 3
        || bindings.outputs.len() != 1
    {
        return Err(InvalidBinding);
    }
    for (field, key, role, ty, choices) in [
        (
            source,
            "source",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            name,
            "name",
            Role::Input,
            FieldType::Text,
            Choices::Unspecified,
        ),
        (
            collision,
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            output,
            "file",
            Role::Output,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
    ] {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, true, &choices)
        {
            return Err(InvalidBinding);
        }
    }
    let destination = bindings.outputs.get(output.key).ok_or(InvalidBinding)?;
    let source_ok = match bindings.inputs.get(source.key) {
        Some(Input::FilePath(raw)) => file_rename_source_valid(raw),
        Some(Input::Variable(id)) => id != destination,
        _ => false,
    };
    if !source_ok
        || !matches!(bindings.inputs.get(name.key), Some(Input::Text(raw)) if file_rename_basename_valid(raw))
        || !matches!(bindings.inputs.get(collision.key), Some(Input::Text(raw)) if raw == "fail")
    {
        return Err(InvalidBinding);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PdfPagesInsert {
    Extract,
    Split,
}

impl PdfPagesInsert {
    pub(crate) fn for_action(id: &str, version: u32) -> Option<Self> {
        match (id, version) {
            ("pdf.extract_pages", 1) => Some(Self::Extract),
            ("pdf.split", 1) => Some(Self::Split),
            _ => None,
        }
    }
}

fn validate_pdf_pages_insert(
    profile: PdfPagesInsert,
    action: &catalog::Action,
    bindings: &Bindings,
) -> Result<(), EditError> {
    let [path, pages, target, collision, output] = action.fields else {
        return Err(InvalidBinding);
    };
    let (target_key, target_type, output_key, output_type) = match profile {
        PdfPagesInsert::Extract => (
            "destination",
            FieldType::FilePath,
            "file",
            FieldType::FilePath,
        ),
        PdfPagesInsert::Split => ("folder", FieldType::FolderPath, "files", FieldType::List),
    };
    if action.effect != catalog::Effect::Conditional
        || action.capabilities != ["file.read", "file.write"]
        || bindings.inputs.len() != 4
        || bindings.outputs.len() != 1
    {
        return Err(InvalidBinding);
    }
    for (field, key, role, ty, choices) in [
        (
            path,
            "path",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            pages,
            "pages",
            Role::Input,
            FieldType::List,
            Choices::Unspecified,
        ),
        (
            target,
            target_key,
            Role::Input,
            target_type,
            Choices::Unspecified,
        ),
        (
            collision,
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            output,
            output_key,
            Role::Output,
            output_type,
            Choices::Unspecified,
        ),
    ] {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, true, &choices)
        {
            return Err(InvalidBinding);
        }
    }
    let Some(Input::FilePath(from)) = bindings.inputs.get(path.key) else {
        return Err(InvalidBinding);
    };
    let target_ok = match (profile, bindings.inputs.get(target.key)) {
        // Compare opaque authored bytes, not real paths or aliases.
        (PdfPagesInsert::Extract, Some(Input::FilePath(to))) => {
            FilePathList::valid_opaque_path_literal(to) && from != to
        }
        (PdfPagesInsert::Split, Some(Input::FolderPath(folder))) => {
            FilePathList::valid_opaque_path_literal(folder)
        }
        _ => false,
    };
    if !FilePathList::valid_opaque_path_literal(from)
        || !target_ok
        || !matches!(bindings.inputs.get(pages.key), Some(Input::PdfPageList(_)))
        || !matches!(bindings.inputs.get(collision.key), Some(Input::Text(raw)) if raw == "fail")
        || !bindings.outputs.contains_key(output.key)
    {
        return Err(InvalidBinding);
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum FileCollectionInsert {
    Zip,
    PdfMerge,
}

impl FileCollectionInsert {
    pub(crate) fn for_action(id: &str, version: u32) -> Option<Self> {
        match (id, version) {
            ("file.zip", 1) => Some(Self::Zip),
            ("pdf.merge", 1) => Some(Self::PdfMerge),
            _ => None,
        }
    }
}

fn validate_file_collection_insert(
    profile: FileCollectionInsert,
    action: &catalog::Action,
    bindings: &Bindings,
) -> Result<(), EditError> {
    let (target, min_files) = match profile {
        FileCollectionInsert::Zip => ("destination", 1),
        FileCollectionInsert::PdfMerge => ("path", 2),
    };
    let [files, path, collision, output] = action.fields else {
        return Err(InvalidBinding);
    };
    if action.effect != catalog::Effect::Conditional
        || action.capabilities != ["file.read", "file.write"]
        || bindings.inputs.len() != 3
        || bindings.outputs.len() != 1
    {
        return Err(InvalidBinding);
    }
    for (field, key, role, ty, choices) in [
        (
            files,
            "files",
            Role::Input,
            FieldType::List,
            Choices::Unspecified,
        ),
        (
            path,
            target,
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (
            collision,
            "collision",
            Role::Input,
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            output,
            "file",
            Role::Output,
            FieldType::FilePath,
            Choices::Unspecified,
        ),
    ] {
        if (
            field.key,
            &field.role,
            &field.ty,
            field.required,
            &field.choices,
        ) != (key, &role, &ty, true, &choices)
        {
            return Err(InvalidBinding);
        }
    }
    let (Some(Input::FilePathList(files)), Some(Input::FilePath(destination))) = (
        bindings.inputs.get(files.key),
        bindings.inputs.get(path.key),
    ) else {
        return Err(InvalidBinding);
    };
    // Only compare exact authored bytes. Never inspect or resolve a path.
    if !files.has_at_least(min_files)
        || !FilePathList::valid_opaque_path_literal(destination)
        || files.contains(destination)
        || !matches!(bindings.inputs.get(collision.key), Some(Input::Text(raw)) if raw == "fail")
        || !bindings.outputs.contains_key(output.key)
    {
        return Err(InvalidBinding);
    }
    Ok(())
}

impl Action {
    /// Prepare the exact inert Request Input v2 fields and existing result declaration.
    pub fn request_input_v2(bindings: Bindings, variables: &[Variable]) -> Result<Self, EditError> {
        let id = catalog::SYSTEM_REQUEST_INPUT_ID;
        let version = catalog::SYSTEM_REQUEST_INPUT_VERSION;
        let (_, descriptor) = descriptor(id, version)?;
        let [_, _, values] = request_input_v2_fields(descriptor).ok_or(InvalidBinding)?;
        let destination = bindings.outputs.get(values.key).ok_or(InvalidBinding)?;
        let mut matching = variables
            .iter()
            .filter(|variable| &variable.id == destination);
        let only = matching.next().ok_or(EditError::InvalidScope)?;
        if matching.next().is_some() {
            return Err(EditError::InvalidScope);
        }
        only.validate_reference(values)?;
        Self::catalog(id, version, bindings)
    }

    /// Prepare only inert Excel Create File v1, using existing exact declarations.
    /// Document admission rechecks the referenced declarations and insertion slot.
    pub fn excel_create_file_v1(
        bindings: Bindings,
        variables: &[Variable],
    ) -> Result<Self, EditError> {
        let fields = excel_create_file_v1_fields().ok_or(InvalidBinding)?;
        let action = Self::catalog(EXCEL_CREATE_FILE_ID, 1, bindings)?;
        let Self::Catalog(node) = &action else {
            return Err(InvalidBinding);
        };
        for field in fields {
            let reference = if field.role == Role::Output {
                node.bindings.outputs.get(field.key)
            } else if let Some(Input::Variable(id)) = node.bindings.inputs.get(field.key) {
                Some(id)
            } else {
                None
            };
            if let Some(id) = reference {
                let mut matching = variables.iter().filter(|variable| &variable.id == id);
                let only = matching.next().ok_or(EditError::InvalidScope)?;
                if matching.next().is_some() {
                    return Err(EditError::InvalidScope);
                }
                only.validate_reference(field)?;
            }
        }
        Ok(action)
    }

    /// Validate descriptor fields now. Variable visibility is checked at document admission.
    pub fn catalog(id: &str, version: u32, bindings: Bindings) -> Result<Self, EditError> {
        let action = Self::from_saved(id, version, bindings)?;
        action.check_set_text(None)?;
        Ok(action)
    }

    /// Set Variable v2 Text must fit one run value. Text already in the
    /// incumbent step stays, so a file saved before this check can be repaired.
    pub(crate) fn check_set_text(&self, incumbent: Option<&Self>) -> Result<(), EditError> {
        match self.set_text() {
            Some(text)
                if text.len() > SET_VARIABLE_TEXT_MAX_BYTES
                    && incumbent.and_then(Self::set_text) != Some(text) =>
            {
                Err(EditError::TextLimit {
                    max_bytes: SET_VARIABLE_TEXT_MAX_BYTES,
                })
            }
            _ => Ok(()),
        }
    }

    fn set_text(&self) -> Option<&str> {
        match self {
            Self::Catalog(node)
                if (node.id, node.version) == (SET_VARIABLE_ID, SET_VARIABLE_SCALAR_VERSION) =>
            {
                match node.bindings.inputs.get("value") {
                    Some(Input::Text(text)) => Some(text),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `catalog` for a step that is already stored, without the limits that
    /// apply only to newly authored literals.
    pub(crate) fn from_saved(
        id: &str,
        version: u32,
        mut bindings: Bindings,
    ) -> Result<Self, EditError> {
        if bindings
            .inputs
            .values()
            .any(|input| matches!(input, Input::TextParts(_)))
        {
            return Err(InvalidBinding);
        }
        let (id, action) = descriptor(id, version)?;
        if matches!(id, "text.length" | "text.case") {
            let [source, setting, output] =
                catalog::text_transform_fields(id, version).ok_or(InvalidBinding)?;
            if bindings.inputs.len() != 2 || bindings.outputs.len() != 1 {
                return Err(InvalidBinding);
            }
            let destination = bindings.outputs.get(output.key).ok_or(InvalidBinding)?;
            if !matches!((bindings.inputs.get(setting.key), &setting.choices),
                (Some(Input::Text(value)), Choices::Known(choices)) if choices.contains(&value.as_str()))
            {
                return Err(InvalidBinding);
            }
            match bindings.inputs.get(source.key) {
                Some(Input::Text(text)) if text.len() <= catalog::TEXT_TRANSFORM_MAX_BYTES => {}
                Some(Input::Variable(reference)) if reference != destination => {}
                _ => return Err(InvalidBinding),
            }
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if id == catalog::TEXT_COMPARE_ID
            && (version != 1
                || catalog::text_compare_fields().is_none()
                || !["left", "right"]
                    .iter()
                    .all(|key| match bindings.inputs.get(*key) {
                        Some(Input::Text(text)) => text.len() <= catalog::TEXT_COMPARE_MAX_BYTES,
                        Some(Input::Variable(_)) => true,
                        _ => false,
                    })
                || !matches!(bindings.inputs.get("operator"), Some(Input::Text(op))
                    if catalog::TEXT_COMPARE_OPERATORS.contains(&op.as_str())))
        {
            return Err(InvalidBinding);
        }
        if let Some(recipe) = crate::recipe::find(id, version) {
            recipe.check_bindings(&bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if let Some(operation) = crate::list_text::ListTextOperation::from_identity(id, version) {
            operation.validate_bindings(action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if id == catalog::TEXT_JOIN_ID {
            let expected = [
                ("parts", Role::VariableInput, FieldType::List, true),
                ("delimiter", Role::Input, FieldType::Text, true),
                ("text", Role::Output, FieldType::Text, true),
            ];
            if version != 1
                || !exact_pure_fields(action, &expected)
                || bindings.inputs.len() != 2
                || bindings.outputs.len() != 1
            {
                return Err(InvalidBinding);
            }
            let Some(Input::Variable(parts)) = bindings.inputs.get("parts") else {
                return Err(InvalidBinding);
            };
            let destination = bindings.outputs.get("text").ok_or(InvalidBinding)?;
            if parts == destination {
                return Err(InvalidBinding);
            }
            match bindings.inputs.get("delimiter") {
                Some(Input::Text(delimiter)) if delimiter.len() <= 8192 => {}
                Some(Input::Variable(source)) if source != destination => {}
                _ => return Err(InvalidBinding),
            }
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if crate::workflow::tabular_successor_requires_active_route(id, version) {
            return Err(InvalidBinding);
        }
        if let Some(operation) = crate::date_ops::DateOperation::from_identity(id, version) {
            operation.validate_bindings(action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if let Some(operation) = crate::scalar_ops::ScalarOperation::from_identity(id, version) {
            operation.validate_bindings(action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if id == crate::workflow::sort_binding::SORT_ID {
            return Err(InvalidBinding);
        }
        // These Office-facing descriptors enroll only an inert authoring
        // profile. Their catalog capabilities are not execution grants.
        if matches!(
            id,
            "excel.create"
                | "excel.open"
                | "excel.list_sheets"
                | "excel.read_range"
                | "excel.close"
        ) {
            crate::workflow::excel_session::validate_binding_shape(id, version, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if crate::workflow::browser::is_profile(id, version) {
            crate::workflow::browser::validate_binding_shape(id, version, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if crate::workflow::word_session::is_id(id) {
            crate::workflow::word_session::validate_binding_shape(id, version, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if id == SYSTEM_CHOOSE_FOLDER_ID {
            let output = system_choose_folder_authoring_field().ok_or(InvalidBinding)?;
            if version != 1
                || !bindings.inputs.is_empty()
                || bindings.outputs.len() != 1
                || !bindings.outputs.contains_key(output.key)
            {
                return Err(InvalidBinding);
            }
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if id == SYSTEM_CHOOSE_FILE_ID {
            let [filter, output] = system_choose_file_authoring_fields().ok_or(InvalidBinding)?;
            let valid_filter = bindings.inputs.is_empty()
                || (bindings.inputs.len() == 1
                    && matches!(
                        bindings.inputs.get(filter.key),
                        Some(Input::Text(_) | Input::Variable(_))
                    ));
            if version != 1
                || !valid_filter
                || bindings.outputs.len() != 1
                || !bindings.outputs.contains_key(output.key)
            {
                return Err(InvalidBinding);
            }
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_request_input_v2_profile(id, version) {
            validate_request_input_v2(action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_confirm_insert_profile(id, version) {
            validate_confirm_insert(action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_rename_insert_profile(id, version) {
            validate_rename_insert(action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if let Some(profile) = PdfPagesInsert::for_action(id, version) {
            validate_pdf_pages_insert(profile, action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if let Some(profile) = FileCollectionInsert::for_action(id, version) {
            validate_file_collection_insert(profile, action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_http_get(id, version) {
            validate_http_get(version, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if (id, version) == crate::formula::FORMULA_STEP
            || crate::script::is_script_step((id, version))
        {
            if id == SET_VARIABLE_ID {
                crate::formula::formula_step(&bindings).ok_or(InvalidBinding)?;
            } else {
                crate::script::script_step_for((id, version), &bindings).ok_or(InvalidBinding)?;
            }
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if (id, version) == (SET_VARIABLE_ID, SET_VARIABLE_SCALAR_VERSION) {
            set_variable_scalar_shape(&bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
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
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_csv_write_insert_profile(id, version) {
            validate_csv_write_insert(action, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        let copy_insert = is_file_copy_insert_profile(id, version);
        let move_insert = is_file_move_insert_profile(id, version);
        if copy_insert || move_insert {
            let fields = if copy_insert {
                file_copy_authoring_fields()
            } else {
                file_move_authoring_fields()
            };
            validate_file_transfer_insert(fields, &bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_file_unzip_insert_profile(id, version) {
            validate_file_unzip_insert(&bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_file_list_insert_profile(id, version) {
            validate_file_list_insert(&bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_file_mkdir_insert_profile(id, version) {
            validate_file_mkdir_insert(&bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if is_excel_create_file_insert_profile(id, version) {
            validate_excel_create_file_insert(&bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        if id == FILE_WRITE_TEXT_ID {
            file_write_text_bindings(&bindings)?;
            return Ok(Self::Catalog(Box::new(CatalogAction {
                id,
                version,
                bindings,
                text_parts: None,
                sort_columns: None,
            })));
        }
        let date_boundary = (id, version) == ("date.boundary", 1);
        // The saved and Studio authoring paths share only these v1 Date choices.
        if id == "date.boundary" && (!date_boundary || !exact_date_boundary_fields(action)) {
            return Err(InvalidBinding);
        }
        // Exact, inert authoring exception; descriptor capabilities are not grants.
        let system_session = (id, version) == ("system.session", 1);
        if system_session
            && (action.effect != catalog::Effect::Read
                || action.capabilities != ["system.inspect"]
                || !exact_authoring_fields(
                    action,
                    &[("state", Role::Output, FieldType::Record, true)],
                ))
        {
            return Err(InvalidBinding);
        }
        let lookup = (id, version) == ("data.lookup", 1);
        let date_add = (id, version) == ("date.add", 1);
        let date_parse = id == "date.parse";
        let date_format = (id, version) == ("date.format", 1);
        let text_format = id == "text.format";
        let map_columns = id == "data.map_columns";
        let extract_json = id == "data.extract_json";
        let extract_json_pointer = (id, version)
            == (
                catalog::DATA_EXTRACT_JSON_ID,
                catalog::DATA_EXTRACT_JSON_POINTER_VERSION,
            );
        if extract_json_pointer {
            use crate::workflow::json_pointer::JsonPointer;
            let Some(Input::Text(pointer)) = bindings.inputs.get("path") else {
                return Err(InvalidBinding);
            };
            JsonPointer::parse(pointer).map_err(|_| InvalidBinding)?;
            match bindings.inputs.get("value") {
                Some(Input::Json(value)) => {
                    JsonPointer::check_literal(value).map_err(|_| InvalidBinding)?
                }
                Some(Input::Variable(source)) if bindings.outputs.get("value") != Some(source) => {}
                _ => return Err(InvalidBinding),
            }
        }
        let file_info = id == "file.info";
        let excel_read_file = id == EXCEL_READ_FILE_ID;
        if excel_read_file
            && (version != 1
                || excel_read_file_v1_fields().is_none()
                || matches!(bindings.inputs.get("path"), Some(Input::FilePath(path)) if path.trim().is_empty())
                || matches!(bindings.inputs.get("sheet"), Some(Input::Text(sheet)) if sheet.trim().is_empty()))
        {
            return Err(InvalidBinding);
        }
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
            "date.add" => Some(DATE_ADD_FIELDS),
            "date.parse" => Some(DATE_PARSE_FIELDS),
            "date.format" => Some(DATE_FORMAT_FIELDS),
            "text.format" => Some(TEXT_FORMAT_FIELDS),
            "data.map_columns" => Some(MAP_COLUMNS_FIELDS),
            "text.regex" => Some(TEXT_REGEX_FIELDS),
            "data.extract_json" => Some(EXTRACT_JSON_FIELDS),
            _ => None,
        };
        let wait_milliseconds = (id, version)
            == (
                catalog::SYSTEM_WAIT_ID,
                catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
            );
        if exact_fields.is_some_and(|fields| {
            (version != 1 && !wait_milliseconds && !extract_json_pointer)
                || !exact_pure_fields(action, fields)
        }) {
            return Err(InvalidBinding);
        }
        if date_add {
            let Some(Input::Integer(amount)) = bindings.inputs.get("amount") else {
                return Err(InvalidBinding);
            };
            if !matches!(bindings.inputs.get("unit"), Some(Input::Text(unit)) if unit == "day") {
                return Err(InvalidBinding);
            }
            if matches!(bindings.inputs.get("value"), Some(Input::Date(date)) if date.checked_add_days(*amount).is_none())
            {
                return Err(InvalidBinding);
            }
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
            || excel_read_file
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
                            || ((map_columns || excel_read_file)
                                && field.key == "table"
                                && field.ty == FieldType::DataTable)
                            || (lookup && lookup_field(field))
                            || (system_session
                                && field.key == "state"
                                && field.ty == FieldType::Record)
                            || (file_info
                                && field.key == "info"
                                && field.ty == FieldType::Record)
                            || ((date_boundary || date_parse || date_add)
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
                        if field.key == "value"
                            && (((date_boundary || date_add) && field.ty == FieldType::Date)
                                || (date_format && field.ty == FieldType::Any)) =>
                    {
                        Some(catalog::Binding::Literal)
                    }
                    Some(Input::Integer(_))
                        if date_add && field.key == "amount" && field.ty == FieldType::Integer =>
                    {
                        Some(catalog::Binding::Literal)
                    }
                    Some(Input::Duration(duration))
                        if id == catalog::SYSTEM_WAIT_ID
                            && field.key == "duration"
                            && field.role == Role::Input
                            && field.ty == FieldType::Duration
                            && ((version == 1 && duration.is_unitless())
                                || (wait_milliseconds && duration.milliseconds().is_some())) =>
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
                        if extract_json_pointer
                            && field.role == Role::Input
                            && field.key == "value"
                            && field.ty == FieldType::JSON =>
                    {
                        Some(catalog::Binding::Variable)
                    }
                    Some(Input::Variable(_))
                        if !extract_json
                            && field.choices == Choices::Unspecified
                            && (matches!(field.ty, FieldType::Text | FieldType::Boolean)
                                || (file_path && field.ty == FieldType::FilePath)
                                || ((date_boundary || date_add)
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
        if id == "system.log" && matches!(bindings.inputs.get("message"), Some(Input::Text(_))) {
            let Some(Input::Text(message)) = bindings.inputs.remove("message") else {
                unreachable!();
            };
            return Ok(Self::Log { message });
        }
        Ok(Self::Catalog(Box::new(CatalogAction {
            id,
            version,
            bindings,
            text_parts: None,
            sort_columns: None,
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
        if crate::workflow::excel_session::is_profile(node.id, node.version) {
            // Only Create/Open may atomically introduce the exact symbolic Local.
            // Open can still reference an existing Workflow Input FilePath;
            // never let a prospective Local stand in for a prior consumer input.
            let prospective;
            let available = match local {
                Some(local)
                    if matches!(node.id, "excel.create" | "excel.open")
                        && !variables.by_id.contains_key(&local.id) =>
                {
                    prospective = variables
                        .ordered
                        .iter()
                        .cloned()
                        .chain([local.clone()])
                        .collect::<Vec<_>>();
                    prospective.as_slice()
                }
                Some(_) => return Err(EditError::InvalidScope),
                None => &variables.ordered,
            };
            return crate::workflow::excel_session::validate_bindings(
                node.id,
                node.version,
                &node.bindings,
                available,
            );
        }
        if crate::workflow::word_session::is_profile(node.id, node.version) {
            let prospective;
            let available = match local {
                Some(local)
                    if node.id == crate::workflow::word_session::OPEN_ID
                        && local.ty == Scalar::WordSession
                        && !variables.by_id.contains_key(&local.id) =>
                {
                    prospective = variables
                        .ordered
                        .iter()
                        .cloned()
                        .chain([local.clone()])
                        .collect::<Vec<_>>();
                    prospective.as_slice()
                }
                Some(_) => return Err(EditError::InvalidScope),
                None => &variables.ordered,
            };
            return crate::workflow::word_session::validate_bindings(
                node.id,
                node.version,
                &node.bindings,
                available,
            );
        }
        if crate::workflow::browser::is_profile(node.id, node.version) {
            let prospective;
            let available = match local {
                Some(local)
                    if node.id == crate::workflow::browser::LAUNCH_ID
                        && local.ty == Scalar::BrowserSession
                        && !variables.by_id.contains_key(&local.id) =>
                {
                    prospective = variables
                        .ordered
                        .iter()
                        .cloned()
                        .chain([local.clone()])
                        .collect::<Vec<_>>();
                    prospective.as_slice()
                }
                Some(_) => return Err(EditError::InvalidScope),
                None => &variables.ordered,
            };
            return crate::workflow::browser::validate_bindings(
                node.id,
                node.version,
                &node.bindings,
                available,
            );
        }
        if (node.id, node.version) == crate::formula::FORMULA_STEP {
            let step = crate::formula::formula_step(&node.bindings);
            let (formula, destination) = step.ok_or(InvalidBinding)?;
            let declared = |id: &Id| {
                let index = variables.by_id.get(id).ok_or(EditError::InvalidScope)?;
                Ok::<_, EditError>(&variables.ordered[*index])
            };
            let target = declared(destination)?;
            if local.is_some() || !matches!(target.scope, Scope::Local | Scope::Output) {
                return Err(EditError::InvalidScope);
            }
            for (id, ty) in formula.variables() {
                if declared(id)?.ty != ty {
                    return Err(InvalidBinding);
                }
            }
            return (target.ty == formula.ty())
                .then_some(())
                .ok_or(InvalidBinding);
        }
        if crate::script::is_script_step((node.id, node.version)) {
            let script = crate::script::script_step_for((node.id, node.version), &node.bindings)
                .ok_or(InvalidBinding)?;
            let declared = |id: &Id| {
                let index = variables.by_id.get(id).ok_or(EditError::InvalidScope)?;
                Ok::<_, EditError>(&variables.ordered[*index])
            };
            for (result, destination) in script.destinations(&node.bindings) {
                let target = declared(destination)?;
                if local.is_some() || !matches!(target.scope, Scope::Local | Scope::Output) {
                    return Err(EditError::InvalidScope);
                }
                if target.ty != result.ty {
                    return Err(InvalidBinding);
                }
            }
            for given in &script.inputs {
                if declared(&given.variable)?.ty != given.ty {
                    return Err(InvalidBinding);
                }
            }
            return Ok(());
        }
        if (node.id, node.version) == (SET_VARIABLE_ID, SET_VARIABLE_SCALAR_VERSION) {
            if local.is_some() {
                return Err(EditError::InvalidScope);
            }
            return set_variable_scalar_type(&node.bindings, &variables.ordered).map(|_| ());
        }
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
        // These exact authoring profiles require an existing writable destination.
        if matches!(
            (node.id, node.version),
            (
                "system.session" | SYSTEM_CHOOSE_FILE_ID | SYSTEM_CHOOSE_FOLDER_ID,
                1
            )
        ) && local.is_some()
        {
            return Err(EditError::InvalidScope);
        }
        // Date Add and Text Compare target already declared writable variables.
        if matches!(
            (node.id, node.version),
            (
                "date.add" | catalog::TEXT_COMPARE_ID | "text.length" | "text.case",
                1
            )
        ) && local.is_some()
        {
            return Err(EditError::InvalidScope);
        }
        if local.is_some()
            && (is_rename_insert_profile(node.id, node.version)
                || PdfPagesInsert::for_action(node.id, node.version).is_some()
                || FileCollectionInsert::for_action(node.id, node.version).is_some()
                || is_csv_write_insert_profile(node.id, node.version)
                || is_file_copy_insert_profile(node.id, node.version)
                || is_file_move_insert_profile(node.id, node.version)
                || is_excel_create_file_insert_profile(node.id, node.version)
                || is_request_input_v2_profile(node.id, node.version)
                || is_file_mkdir_insert_profile(node.id, node.version)
                || is_file_list_insert_profile(node.id, node.version)
                || is_file_unzip_insert_profile(node.id, node.version))
        {
            return Err(InvalidBinding);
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
                // Context-free shape only: the enclosing document/transaction
                // proves definite assignment before admitting a produced
                // reference. Every other field retains the original scope rules.
                let prior = crate::prior_text::flow_consumer_type(node.id, node.version, field.key);
                if let Some(expected) = prior.filter(|ty| {
                    matches!(field.role, Role::Input | Role::VariableInput)
                        && (ty.matches(&field.ty)
                            // Computed Text can fill a path. Any other type
                            // follows the ordinary FilePath rules below.
                            || field.ty == FieldType::FilePath && variable.ty == *ty)
                        && (variable.scope != Scope::Input
                            || matches!(ty, Scalar::List | Scalar::Json))
                }) {
                    if (variable.scope == Scope::Input && expected != Scalar::Json)
                        || node.bindings.outputs.values().any(|dest| dest == id)
                    {
                        return Err(EditError::InvalidScope);
                    }
                    if variable.ty != expected {
                        return Err(InvalidBinding);
                    }
                } else {
                    variable.validate_reference(field)?;
                }
            }
        }
        for (id, ty) in node.rule_variables() {
            let index = variables.by_id.get(&id).ok_or(EditError::InvalidScope)?;
            if variables.ordered[*index].ty != ty {
                return Err(InvalidBinding);
            }
        }
        Ok(())
    }

    pub(crate) fn edited(&self, binding: Binding) -> Result<Self, EditError> {
        if self.id() == crate::workflow::sort_binding::SORT_ID
            || crate::workflow::tabular_successor_requires_active_route(self.id(), self.version())
        {
            return Err(InvalidBinding);
        }
        if is_request_input_v2_profile(self.id(), self.version())
            && !matches!(&binding, Binding::Field { action, version, change }
                if (action.as_str(), *version) == (self.id(), self.version())
                    && request_input_v2_saved_change(action, *version, change))
        {
            return Err(InvalidBinding);
        }
        if matches!(
            (self.id(), self.version()),
            (
                "system.session" | SYSTEM_CHOOSE_FILE_ID | SYSTEM_CHOOSE_FOLDER_ID,
                1
            )
        ) {
            return Err(InvalidBinding);
        }
        // Saved Excel session changes must use the directed field route,
        // which reconstructs the entire exact profile via Action::catalog.
        // The document transaction separately rechecks the whole lifecycle.
        if crate::workflow::excel_session::is_profile(self.id(), self.version())
            && !matches!(&binding, Binding::Field { .. })
        {
            return Err(InvalidBinding);
        }
        if crate::workflow::word_session::is_profile(self.id(), self.version())
            && !matches!(&binding, Binding::Field { .. })
        {
            if let Binding::Catalog(node) = binding {
                if (node.id, node.version) == (self.id(), self.version()) {
                    return Self::catalog(node.id, node.version, node.bindings);
                }
            }
            return Err(InvalidBinding);
        }
        let saved_csv_write_input = matches!(&binding,
            Binding::Field { action, version, change }
                if (action.as_str(), *version) == (self.id(), self.version())
                    && csv_write_saved_input_change(action, *version, change));
        let saved_rename_field = matches!(&binding,
            Binding::Field { action, version, change }
                if (action.as_str(), *version) == (self.id(), self.version())
                    && rename_saved_field_change(action, *version, change));
        // Exact saved Excel Read Singles only. Whole-action replacement
        // stays outside this authoring surface.
        if self.id() == EXCEL_READ_FILE_ID
            && !matches!(&binding, Binding::Field { action, version, change }
                if (action.as_str(), *version) == (self.id(), self.version())
                    && excel_read_file_saved_change(action, *version, change))
        {
            return Err(InvalidBinding);
        }
        let saved_list_input = matches!(&binding,
            Binding::Field { action, version, change }
                if (action.as_str(), *version) == (self.id(), self.version())
                    && file_list_saved_input_change(action, *version, change));
        let saved_list_pattern = saved_list_input
            && matches!(&binding, Binding::Field { change: Change::Input { key, .. }, .. } if key == "pattern");
        // Preserve historical blank FolderPath bytes only on an exact
        // no-op. No changed blank literal or other saved edit admits it.
        if saved_list_input
            && matches!(self, Self::Catalog(node) if node.new_file_list_folder_is_blank())
        {
            if matches!((&binding, self),
                (Binding::Field { change: Change::Input { key, value: Some(value @ Input::FolderPath(_)) }, .. },
                 Self::Catalog(node)) if key == "folder" && node.bindings.inputs.get(key) == Some(value))
            {
                return Ok(self.clone());
            }
            return Err(InvalidBinding);
        }
        if saved_list_input
            && matches!(&binding, Binding::Field { change: Change::Input { key, value: Some(Input::FolderPath(raw)) }, .. }
                if key == "folder" && raw.trim().is_empty())
        {
            return Err(InvalidBinding);
        }
        let saved_transfer_input = matches!(&binding,
            Binding::Field { action, version, change }
                if (action.as_str(), *version) == (self.id(), self.version())
                    && file_transfer_saved_input_change(action, *version, change));
        // Except for exact directed CSV Write, Rename v2 and transfer path
        // saved edits, these profiles admit Insert and decode only.
        if (is_rename_insert_profile(self.id(), self.version()) && !saved_rename_field)
            || PdfPagesInsert::for_action(self.id(), self.version()).is_some()
            || FileCollectionInsert::for_action(self.id(), self.version()).is_some()
            || (is_csv_write_insert_profile(self.id(), self.version()) && !saved_csv_write_input)
            || is_excel_create_file_insert_profile(self.id(), self.version())
            || ((is_file_copy_insert_profile(self.id(), self.version())
                || is_file_move_insert_profile(self.id(), self.version()))
                && !saved_transfer_input)
            || is_file_mkdir_insert_profile(self.id(), self.version())
            || (is_file_list_insert_profile(self.id(), self.version()) && !saved_list_input)
            || is_file_unzip_insert_profile(self.id(), self.version())
        {
            return Err(InvalidBinding);
        }
        let (id, version, change) = match binding {
            Binding::Condition(_) | Binding::ConditionV2(_) => return Err(InvalidBinding),
            Binding::Catalog(node) => {
                if node.id != self.id()
                    || node.version != self.version()
                    || node.incomplete_input()
                    || !node.valid_file_path_repair(self)
                {
                    return Err(InvalidBinding);
                }
                let candidate = Self::Catalog(node);
                candidate.check_set_text(Some(self))?;
                return Ok(candidate);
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
                if saved_list_pattern && value.is_none() && !bindings.inputs.contains_key(&key) {
                    return Ok(self.clone());
                }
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
        let candidate = Self::from_saved(&id, version, bindings)?;
        candidate.check_set_text(Some(self))?;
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
