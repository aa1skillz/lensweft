//! Read-only disclosure for the same immutable bytes the edit consumes.
use std::fmt::{self, Write};

use lensweft_catalog::{self as catalog, FieldType, Kind};
use serde_json::{json, Value};

use crate::{
    Action, Branch, BranchStep, Control, Id, IfV2Condition, Node, RowCell, Scope, Variable,
    WorkflowDocument,
};

use super::super::{if_rules::IfRules, typed_table::column_json};
use super::effects::effects;
use super::{
    connection_fields, default_input, read_file, v1, wire_error, ImportEffect, ImportSetup,
    ImportSubflowError,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SubflowFileCapabilities {
    pub reads_files: bool,
    pub writes_files: bool,
    pub deletes_files: bool,
    pub calls_web_servers: bool,
    /// Includes steps that use or close a browser.
    pub opens_browser: bool,
    pub runs_python: bool,
    pub runs_javascript: bool,
    pub controls_excel_or_desktop: bool,
    pub starts_programs: bool,
}

impl SubflowFileCapabilities {
    fn include(&mut self, effects: &[ImportEffect]) {
        use ImportEffect::*;

        for effect in effects {
            match effect {
                ReadFiles => self.reads_files = true,
                WriteFiles => self.writes_files = true,
                DeleteFiles => self.deletes_files = true,
                CallWebServers => self.calls_web_servers = true,
                UseBrowser => self.opens_browser = true,
                RunPython => self.runs_python = true,
                RunJavaScript => self.runs_javascript = true,
                ControlExcel | ControlDesktop | CaptureScreen | ReadClipboard | WriteClipboard => {
                    self.controls_excel_or_desktop = true;
                }
                StartProgram => self.starts_programs = true,
                StopProgram | InspectProgram | ReadQueue | WriteQueue | InspectSystem
                | PromptUser | NotifyUser | StopWorkflow => {}
            }
        }
    }
}

impl ImportEffect {
    /// Additional disclosure for effects that change the surrounding workflow
    /// or run outside the isolated JavaScript evaluator.
    pub fn notice(self, locale: catalog::Locale) -> Option<&'static str> {
        match (self, locale) {
            (Self::StopWorkflow, catalog::Locale::En) => Some("Stop ends the calling workflow"),
            (Self::StopWorkflow, catalog::Locale::Vi) => Some("Stop kết thúc quy trình gọi"),
            (Self::RunPython, catalog::Locale::En) => Some("Python runs with your own rights"),
            (Self::RunPython, catalog::Locale::Vi) => Some("Python chạy với quyền của bạn"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportValueKind {
    Path,
    Address,
    Binding,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImportBindingPreview {
    Literal {
        type_name: String,
        /// JSON display text with strings quoted and controls escaped.
        value: String,
    },
    Variable {
        id: Id,
        name: String,
    },
    Expression {
        /// Escaped text-parts expression.
        source: String,
    },
    Rules(IfRules),
    Script {
        first_line: String,
        line_count: usize,
        source: String,
        /// The structured inputs, results and timeout, excluding source.
        settings: Value,
    },
}

impl ImportBindingPreview {
    /// A plain-text preview and accessible name for a styled binding.
    /// A variable chip should include its ID as well as its display name.
    pub fn accessible_name(&self, locale: catalog::Locale) -> String {
        use catalog::Locale::{En, Vi};

        match self {
            Self::Literal { type_name, value } => {
                let label = match locale {
                    En => "Literal",
                    Vi => "Giá trị cố định",
                };
                format!("{label} ({type_name}) {value}")
            }
            Self::Variable { id, name } => {
                let label = match locale {
                    En => "Variable",
                    Vi => "Biến",
                };
                format!("{label} {name:?} [{}]", id.as_str())
            }
            Self::Expression { source } => {
                let label = match locale {
                    En => "Expression",
                    Vi => "Biểu thức",
                };
                format!("{label} {source}")
            }
            Self::Rules(rules) => {
                let label = match locale {
                    En => "Rules",
                    Vi => "Quy tắc",
                };
                format!("{label} {}", display_json(&rules.to_json()))
            }
            Self::Script {
                first_line: _,
                line_count,
                source,
                settings,
            } => {
                let (label, lines) = match (locale, line_count) {
                    (En, 1) => ("Script", "line"),
                    (En, _) => ("Script", "lines"),
                    (Vi, _) => ("Mã lệnh", "dòng"),
                };
                format!(
                    "{label} ({line_count} {lines}) {source} {}",
                    display_json(settings)
                )
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportValuePreview {
    pub field: String,
    pub kind: ImportValueKind,
    pub binding: ImportBindingPreview,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportStepPreview {
    pub workflow: Id,
    pub step: Id,
    pub parent: Option<BranchStep>,
    pub name: String,
    pub action: &'static str,
    pub version: u32,
    pub callee: Option<Id>,
    /// The containing loop that a Break or Continue affects.
    pub loop_target: Option<Id>,
    pub effects: &'static [ImportEffect],
    pub inputs: Vec<ImportValuePreview>,
    pub outputs: Vec<ImportValuePreview>,
    pub row_cells: Vec<RowCell>,
    /// Escaped Python or JavaScript source.
    pub source: Option<String>,
}

impl ImportStepPreview {
    pub fn row_cell_text(cell: &RowCell) -> String {
        let identity = display_json(&column_json(&cell.column));
        let item = cell.item.as_str();
        match cell.column.saved_name() {
            Some(name) => format!("{} {identity} → {item}", display_json(&json!(name))),
            None => format!("{identity} → {item}"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportDefaultPreview {
    pub input: Id,
    pub binding: ImportBindingPreview,
}

/// Use this value for both display and import. There is no constructor from
/// a path or setter for the reviewed bytes or their disclosure.
pub struct SubflowFilePreview {
    bytes: Box<[u8]>,
    id: Id,
    name: String,
    inputs: Vec<Variable>,
    outputs: Vec<Variable>,
    defaults: Vec<ImportDefaultPreview>,
    documents: Vec<ImportDocumentPreview>,
    steps: Vec<ImportStepPreview>,
    nested_subflows: usize,
    capabilities: SubflowFileCapabilities,
    setup: Vec<ImportSetup>,
}

struct ImportDocumentPreview {
    id: Id,
    name: String,
    variables: Vec<Variable>,
}

impl fmt::Debug for SubflowFilePreview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Do not print workflow literals, sign-in names or script source.
        formatter
            .debug_struct("SubflowFilePreview")
            .field("id", &self.id)
            .field("step_count", &self.step_count())
            .field("nested_subflows", &self.nested_subflows)
            .finish_non_exhaustive()
    }
}

impl SubflowFilePreview {
    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Read the first page for a folded field, then advance the same iterator
    /// for the rest. Page boundaries never remove or repeat a UTF-8 character.
    pub fn pages(mut text: &str) -> impl Iterator<Item = &str> {
        std::iter::from_fn(move || {
            if text.is_empty() {
                return None;
            }
            let (page, rest) = text.split_at(text.floor_char_boundary(512));
            text = rest;
            Some(page)
        })
    }

    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn inputs(&self) -> &[Variable] {
        &self.inputs
    }

    pub fn outputs(&self) -> &[Variable] {
        &self.outputs
    }

    pub fn defaults(&self) -> &[ImportDefaultPreview] {
        &self.defaults
    }

    /// The root followed by the nested definitions, with all their declarations.
    pub fn documents(&self) -> impl Iterator<Item = (&Id, &str, &[Variable])> {
        self.documents
            .iter()
            .map(|doc| (&doc.id, doc.name.as_str(), doc.variables.as_slice()))
    }

    pub fn steps(&self) -> &[ImportStepPreview] {
        &self.steps
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    pub fn nested_subflows(&self) -> usize {
        self.nested_subflows
    }

    pub fn capabilities(&self) -> SubflowFileCapabilities {
        self.capabilities
    }

    pub fn setup(&self) -> &[ImportSetup] {
        &self.setup
    }

    fn add_document<'a>(
        &mut self,
        document: &WorkflowDocument,
        name: &str,
        layout: &Value,
        label: impl Fn(&Id) -> Option<&'a str>,
    ) -> Result<(), ImportSubflowError> {
        check_name(name)?;
        for variable in document.variables() {
            check_name(&variable.name)?;
        }
        for group in layout["groups"].as_array().into_iter().flatten() {
            if let Some(name) = group["name"].as_str() {
                check_name(name)?;
            }
        }
        self.documents.push(ImportDocumentPreview {
            id: document.id().clone(),
            name: escape(name),
            variables: document.variables().iter().map(preview_variable).collect(),
        });
        let mut pending: Vec<_> = document
            .body()
            .iter()
            .rev()
            .map(|node| (node, None, None))
            .collect();
        while let Some((node, parent, loop_owner)) = pending.pop() {
            for (branch, arm) in node.arms().rev() {
                let parent = Some((node.id(), branch));
                let loop_owner = if branch == Branch::Body {
                    Some(node.id())
                } else {
                    loop_owner
                };
                pending.extend(arm.iter().rev().map(|child| (child, parent, loop_owner)));
            }
            let label = label(node.id());
            if let Some(label) = label {
                check_name(label)?;
            }
            let step = disclose(document, node, label, parent, loop_owner, &mut self.setup)?;
            self.capabilities.include(step.effects);
            self.steps.push(step);
        }
        Ok(())
    }
}

pub fn preview_subflow_file(bytes: &[u8]) -> Result<SubflowFilePreview, ImportSubflowError> {
    let source = read_file(bytes)?;
    let root = source.editor.document();
    let budget = super::ImportBudget::of(root);
    budget.check()?;
    let ports = |scope| {
        root.variables()
            .iter()
            .filter(move |var| var.scope == scope)
            .map(preview_variable)
    };
    let defaults = ports(Scope::Input)
        .filter_map(|port| root.saved_value(&port.id).map(|value| (port.id, value)))
        .map(|(input, value)| {
            let binding = v1::encode_call_input(&default_input(value)).map_err(wire_error)?;
            Ok(ImportDefaultPreview {
                input,
                binding: preview_binding(&binding, root.variables())?,
            })
        })
        .collect::<Result<_, ImportSubflowError>>()?;
    let mut preview = SubflowFilePreview {
        bytes: bytes.into(),
        id: root.id().clone(),
        name: escape(source.name()),
        inputs: ports(Scope::Input).collect(),
        outputs: ports(Scope::Output).collect(),
        defaults,
        documents: Vec::with_capacity(root.subflows().len() + 1),
        steps: Vec::with_capacity(budget.steps),
        nested_subflows: root.subflows().len(),
        capabilities: SubflowFileCapabilities::default(),
        setup: Vec::new(),
    };

    preview.add_document(root, source.name(), source.layout(), |id| {
        source.node_label(id)
    })?;
    for nested in root.subflows() {
        preview.add_document(&nested.document, &nested.name, &nested.look.layout, |id| {
            nested.look.nodes.get(id)?.get("label")?.as_str()
        })?;
    }
    Ok(preview)
}

fn disclose(
    document: &WorkflowDocument,
    node: &Node,
    label: Option<&str>,
    parent: Option<(&Id, Branch)>,
    loop_owner: Option<&Id>,
    setup: &mut Vec<ImportSetup>,
) -> Result<ImportStepPreview, ImportSubflowError> {
    let variables = document.variables();
    let mut step = ImportStepPreview {
        workflow: document.id().clone(),
        step: node.id().clone(),
        parent: parent.map(|(parent, branch)| BranchStep {
            parent: parent.clone(),
            branch,
        }),
        name: String::new(),
        action: "",
        version: 1,
        callee: None,
        loop_target: None,
        effects: &[],
        inputs: Vec::new(),
        outputs: Vec::new(),
        row_cells: Vec::new(),
        source: None,
    };
    let name = match node {
        Node::Action { id: _, action } => disclose_action(&mut step, action, variables, setup)?,
        Node::Call {
            id: _,
            subflow,
            inputs,
            outputs,
        } => {
            step.action = "control.call";
            step.callee = Some(subflow.clone());
            for (id, input) in inputs {
                let binding = v1::encode_call_input(input).map_err(wire_error)?;
                step.inputs
                    .push(disclose_binding(id.as_str(), &binding, None, variables)?);
            }
            step.outputs.extend(outputs.iter().map(|(port, dest)| {
                binding_field(port.as_str(), variable_binding(dest, variables))
            }));
            "Call"
        }
        Node::ForEach {
            id: _,
            items,
            item,
            cells,
            body: _,
        } => {
            step.action = "control.for_each";
            step.version = if cells.is_empty() { 1 } else { 2 };
            step.inputs
                .push(binding_field("items", variable_binding(items, variables)));
            step.outputs
                .push(binding_field("item", variable_binding(item, variables)));
            step.row_cells.clone_from(cells);
            "For Each"
        }
        Node::If {
            id: _,
            condition,
            then_body: _,
            else_body: _,
        } => {
            step.action = "control.if";
            step.inputs.push(binding_field(
                "condition",
                literal_binding("Boolean", &json!(condition)),
            ));
            "If"
        }
        Node::IfV2 {
            id: _,
            condition,
            then_body: _,
            else_body: _,
        } => {
            step.action = "control.if";
            step.version = 2;
            let condition = match condition {
                IfV2Condition::Literal(value) => literal_binding("Boolean", &json!(value)),
                IfV2Condition::Variable(id) => variable_binding(id, variables),
                IfV2Condition::Rules(rules) => ImportBindingPreview::Rules(rules.clone()),
            };
            step.inputs.push(binding_field("condition", condition));
            "If"
        }
        Node::Try {
            id: _,
            retry,
            body: _,
            catch_body: _,
        } => {
            step.action = "control.try";
            for (field, value) in [
                ("attempts", retry.attempts()),
                ("wait_seconds", retry.wait_seconds()),
            ] {
                step.inputs.push(binding_field(
                    field,
                    literal_binding("Integer", &json!(value)),
                ));
            }
            "Try"
        }
        Node::Control { id: _, kind } => {
            step.action = kind.catalog_id();
            match kind {
                Control::Stop => {
                    step.effects = &[ImportEffect::StopWorkflow];
                    "Stop"
                }
                Control::Continue => {
                    step.loop_target = loop_owner.cloned();
                    "Continue"
                }
                Control::Break => {
                    step.loop_target = loop_owner.cloned();
                    "Break"
                }
            }
        }
    };
    step.name = escape(label.unwrap_or(name));
    Ok(step)
}

fn disclose_action(
    step: &mut ImportStepPreview,
    action: &Action,
    variables: &[Variable],
    setup: &mut Vec<ImportSetup>,
) -> Result<&'static str, ImportSubflowError> {
    step.action = action.id();
    step.version = action.version();
    step.effects = effects(step.action, step.version)?;
    let entry = catalog::resolve(step.action, Some(step.version))
        .map_err(|_| ImportSubflowError::UnclassifiedAction)?;
    let Kind::Action(descriptor) = &entry.kind else {
        return Err(ImportSubflowError::UnclassifiedAction);
    };
    let (mut inputs, outputs) = match action {
        Action::Log { message } => {
            step.inputs.push(binding_field(
                "message",
                literal_binding("Text", &json!(message)),
            ));
            return Ok(entry.title.en);
        }
        Action::Catalog(_) => v1::encode_bindings(action),
    };
    let invalid = ImportSubflowError::InvalidFile;
    let inputs = inputs.as_object_mut().ok_or(invalid)?;
    if (step.action, step.version) == ("browser.launch", 1) && inputs.contains_key("profile") {
        return Err(ImportSubflowError::BrowserProfile);
    }
    for field in connection_fields(descriptor) {
        if let Some(binding) = inputs.remove(field) {
            setup.push(ImportSetup {
                subflow: step.workflow.clone(),
                step: step.step.clone(),
                action: step.action,
                field: format!("inputs.{field}"),
                display_sign_in: Some(preview_binding(&binding, variables)?),
            });
        }
    }
    if crate::script::is_script_step((step.action, step.version)) {
        let mut script = inputs.remove("script").ok_or(invalid)?;
        let settings = script
            .pointer_mut("/value/value")
            .and_then(Value::as_object_mut)
            .ok_or(invalid)?;
        let code = settings.remove("code").ok_or(invalid)?;
        let code = code.as_str().ok_or(invalid)?;
        step.source = Some(escape(code));
        step.inputs.push(binding_field(
            "script",
            ImportBindingPreview::Script {
                first_line: escape(code.lines().next().unwrap_or_default()),
                line_count: code.lines().count(),
                source: escape(code),
                settings: std::mem::take(settings).into(),
            },
        ));
    }
    for (field, binding) in inputs {
        let ty = descriptor
            .fields
            .iter()
            .find(|arg| arg.key == field)
            .map(|arg| &arg.ty);
        step.inputs
            .push(disclose_binding(field, binding, ty, variables)?);
    }
    for (field, destination) in outputs.as_object().ok_or(invalid)? {
        let id = Id::new(destination.as_str().ok_or(invalid)?).map_err(|_| invalid)?;
        step.outputs
            .push(binding_field(field, variable_binding(&id, variables)));
    }
    Ok(entry.title.en)
}

fn binding_field(field: &str, binding: ImportBindingPreview) -> ImportValuePreview {
    ImportValuePreview {
        field: escape(field),
        kind: ImportValueKind::Binding,
        binding,
    }
}

fn literal_binding(type_name: &str, value: &Value) -> ImportBindingPreview {
    ImportBindingPreview::Literal {
        type_name: type_name.to_owned(),
        value: display_json(value),
    }
}

fn variable_binding(id: &Id, variables: &[Variable]) -> ImportBindingPreview {
    let name = variables
        .iter()
        .find(|variable| &variable.id == id)
        .map_or(id.as_str(), |variable| variable.name.as_str());
    ImportBindingPreview::Variable {
        id: id.clone(),
        name: escape(name),
    }
}

fn disclose_binding(
    field: &str,
    binding: &Value,
    ty: Option<&FieldType>,
    variables: &[Variable],
) -> Result<ImportValuePreview, ImportSubflowError> {
    let kind = match (
        field,
        ty,
        binding.pointer("/value/type").and_then(Value::as_str),
    ) {
        ("host" | "address" | "url" | "origin" | "uri" | "endpoint", _, _) => {
            ImportValueKind::Address
        }
        ("path" | "source_path" | "destination_path" | "files" | "program", _, _)
        | (_, Some(FieldType::FilePath | FieldType::FolderPath), _)
        | (_, _, Some("FilePath" | "FolderPath")) => ImportValueKind::Path,
        _ => ImportValueKind::Binding,
    };
    Ok(ImportValuePreview {
        field: escape(field),
        kind,
        binding: preview_binding(binding, variables)?,
    })
}

fn preview_binding(
    binding: &Value,
    variables: &[Variable],
) -> Result<ImportBindingPreview, ImportSubflowError> {
    let invalid = ImportSubflowError::InvalidFile;
    Ok(match binding.get("kind").and_then(Value::as_str) {
        Some("literal") => {
            let typed = binding["value"].as_object().ok_or(invalid)?;
            let type_name = typed.get("type").and_then(Value::as_str).ok_or(invalid)?;
            let value = typed.get("value").ok_or(invalid)?;
            literal_binding(type_name, value)
        }
        Some("variable") => {
            let id = Id::new(binding["id"].as_str().ok_or(invalid)?).map_err(|_| invalid)?;
            variable_binding(&id, variables)
        }
        Some("text_parts") => ImportBindingPreview::Expression {
            source: display_json(binding),
        },
        _ => return Err(ImportSubflowError::UnsupportedContent),
    })
}

fn preview_variable(variable: &Variable) -> Variable {
    Variable {
        name: escape(&variable.name),
        ..variable.clone()
    }
}

fn display_json(value: &Value) -> String {
    // JSON already distinguishes a literal backslash from an escape.
    escape_controls(&value.to_string(), false)
}

fn unsafe_name_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}')
}

fn check_name(name: &str) -> Result<(), ImportSubflowError> {
    if name.chars().any(unsafe_name_char) {
        return Err(ImportSubflowError::UnsafeName);
    }
    Ok(())
}

fn escape(value: &str) -> String {
    escape_controls(value, true)
}

fn escape_controls(value: &str, backslashes: bool) -> String {
    let mut display = String::with_capacity(value.len());
    let mut chars = value.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        match c {
            '\n' => display.push_str("\\n"),
            '\r' => display.push_str("\\r"),
            '\t' => display.push_str("\\t"),
            '\\' if backslashes => display.push_str("\\\\"),
            // Rust's Unicode printable tables include default-ignorable and
            // grapheme-extending characters. Retain Vietnamese combining accents
            // on their base, then spell them out to disclose composition.
            c if vietnamese_mark(c) => {
                while chars.next_if(|(_, next)| vietnamese_mark(*next)).is_some() {}
                let end = chars.peek().map_or(value.len(), |(at, _)| *at);
                let marks = &value[start..end];
                display.push_str(marks);
                for mark in marks.chars() {
                    let _ = write!(display, "\\u{{{:x}}}", u32::from(mark));
                }
            }
            _ if c != ' '
                && (c.is_whitespace()
                    || matches!(
                        c,
                        '\u{115f}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}'
                    )
                    || (!matches!(c, '\\' | '\'' | '"')
                        && c.escape_debug().next() == Some('\\'))) =>
            {
                let _ = write!(display, "\\u{{{:x}}}", u32::from(c));
            }
            _ => display.push(c),
        }
    }
    display
}

fn vietnamese_mark(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{0303}' | '\u{0306}' | '\u{0309}' | '\u{031b}' | '\u{0323}'
    )
}
