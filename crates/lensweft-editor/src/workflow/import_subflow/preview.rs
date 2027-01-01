//! Read-only disclosure for the same immutable bytes the edit consumes.
use std::fmt::{self, Write};

use lensweft_catalog::{self as catalog, FieldType, Kind};
use serde_json::Value;

use crate::{Control, Id, Node, Scope, Variable, WorkflowDocument};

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
        /// Complete text-parts expression with controls escaped.
        source: String,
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
    pub name: String,
    pub action: &'static str,
    pub version: u32,
    pub callee: Option<Id>,
    pub effects: &'static [ImportEffect],
    pub inputs: Vec<ImportValuePreview>,
    /// Complete saved Python or JavaScript source, escaped for display.
    pub source: Option<String>,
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
    steps: Vec<ImportStepPreview>,
    nested_subflows: usize,
    capabilities: SubflowFileCapabilities,
    setup: Vec<ImportSetup>,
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
        let mut pending: Vec<_> = document.body().iter().rev().collect();
        while let Some(node) = pending.pop() {
            pending.extend(node.arms().rev().flat_map(|(_, arm)| arm.iter().rev()));
            let label = label(node.id());
            if let Some(label) = label {
                check_name(label)?;
            }
            let step = disclose(document, node, label, &mut self.setup)?;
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
            .cloned()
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
        name: source.name().to_owned(),
        inputs: ports(Scope::Input).collect(),
        outputs: ports(Scope::Output).collect(),
        defaults,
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
    setup: &mut Vec<ImportSetup>,
) -> Result<ImportStepPreview, ImportSubflowError> {
    let workflow = document.id();
    let variables = document.variables();
    let mut step = ImportStepPreview {
        workflow: workflow.clone(),
        step: node.id().clone(),
        name: String::new(),
        action: "",
        version: 1,
        callee: None,
        effects: &[],
        inputs: Vec::new(),
        source: None,
    };
    let name = match node {
        Node::Action { action, .. } => {
            step.action = action.id();
            step.version = action.version();
            step.effects = effects(step.action, step.version)?;
            let entry = catalog::resolve(step.action, Some(step.version))
                .map_err(|_| ImportSubflowError::UnclassifiedAction)?;
            let Kind::Action(descriptor) = &entry.kind else {
                return Err(ImportSubflowError::UnclassifiedAction);
            };
            let (mut inputs, _) = v1::encode_bindings(action);
            let inputs = inputs
                .as_object_mut()
                .ok_or(ImportSubflowError::InvalidFile)?;
            if (step.action, step.version) == ("browser.launch", 1)
                && inputs.contains_key("profile")
            {
                return Err(ImportSubflowError::BrowserProfile);
            }
            for field in connection_fields(descriptor) {
                if let Some(binding) = inputs.remove(field) {
                    setup.push(ImportSetup {
                        subflow: workflow.clone(),
                        step: step.step.clone(),
                        action: step.action,
                        field: format!("inputs.{field}"),
                        display_sign_in: Some(preview_binding(&binding, variables)?),
                    });
                }
            }
            if crate::script::is_script_step((step.action, step.version)) {
                let config = inputs
                    .get_mut("script")
                    .and_then(|script| script.pointer_mut("/value/value"))
                    .and_then(Value::as_object_mut)
                    .ok_or(ImportSubflowError::InvalidFile)?;
                let code = config
                    .remove("code")
                    .ok_or(ImportSubflowError::InvalidFile)?;
                step.source = Some(escape(
                    code.as_str().ok_or(ImportSubflowError::InvalidFile)?,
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
            entry.title.en
        }
        Node::Call {
            subflow, inputs, ..
        } => {
            step.action = "control.call";
            step.callee = Some(subflow.clone());
            for (id, input) in inputs {
                let binding = v1::encode_call_input(input).map_err(wire_error)?;
                step.inputs
                    .push(disclose_binding(id.as_str(), &binding, None, variables)?);
            }
            "Call"
        }
        Node::ForEach { cells, .. } => {
            step.action = "control.for_each";
            step.version = if cells.is_empty() { 1 } else { 2 };
            "For Each"
        }
        Node::If { .. } => {
            step.action = "control.if";
            "If"
        }
        Node::IfV2 { .. } => {
            step.action = "control.if";
            step.version = 2;
            "If"
        }
        Node::Try { .. } => {
            step.action = "control.try";
            "Try"
        }
        Node::Control { kind, .. } => {
            step.action = kind.catalog_id();
            match kind {
                Control::Stop => {
                    step.effects = &[ImportEffect::StopWorkflow];
                    "Stop"
                }
                Control::Continue => "Continue",
                Control::Break => "Break",
            }
        }
    };
    step.name = label.unwrap_or(name).to_owned();
    Ok(step)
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
            ImportBindingPreview::Literal {
                type_name: type_name.to_owned(),
                value: escape_controls(&value.to_string(), false),
            }
        }
        Some("variable") => {
            let saved_id = binding["id"].as_str().ok_or(invalid)?;
            let id = Id::new(saved_id).map_err(|_| invalid)?;
            let name = variables
                .iter()
                .find(|variable| variable.id == id)
                .map_or(saved_id, |variable| variable.name.as_str())
                .to_owned();
            ImportBindingPreview::Variable { id, name }
        }
        Some("text_parts") => ImportBindingPreview::Expression {
            source: escape_controls(&binding.to_string(), false),
        },
        _ => return Err(ImportSubflowError::UnsupportedContent),
    })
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
    for c in value.chars() {
        match c {
            '\n' => display.push_str("\\n"),
            '\r' => display.push_str("\\r"),
            '\t' => display.push_str("\\t"),
            '\\' if backslashes => display.push_str("\\\\"),
            _ if unsafe_name_char(c) => {
                let _ = write!(display, "\\u{{{:x}}}", u32::from(c));
            }
            _ => display.push(c),
        }
    }
    display
}
