//! Import a saved workflow through the same bounded projection as Studio Open.
use std::collections::{HashMap, HashSet};

use lensweft_catalog::{self as catalog, FieldType, Kind, Role};
use serde_json::Value;

use crate::{
    all_nodes, body_at, loop_edit, subflow, Action, Callees, Command, EditError, EditorSession, Id,
    Input, InsertionSlot, Node, SavedValue, Scope, Signature, Subflow, Variable, WorkflowDocument,
    MAX_SUBFLOWS,
};

use super::{
    blocks::BlockEdit, column_identity::saved::decode_for_run, v1, OpenedWorkflow, ReadOnlyReason,
    RecordedEdit, WorkflowDraft, WorkflowError,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportSubflowTarget {
    /// The existing subflow that receives the Call, or None for the root.
    pub owner: Option<Id>,
    /// The identity and revision belong to the open workflow. The branch path
    /// and sibling anchors are relative to the chosen owner.
    pub slot: InsertionSlot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportSubflowError {
    Target,
    InvalidFile,
    FileSize,
    FileDepth,
    UnsupportedVersion,
    UnsupportedContent,
    SubflowLimit,
    PlanLimit,
    WireSize,
    WireDepth,
    HistoryLimit,
    InvalidMerge,
}

impl ImportSubflowError {
    pub fn message(self, locale: catalog::Locale) -> &'static str {
        let (en, vi) = match self {
            Self::Target => (
                "The place for the call has changed. Choose it again.",
                "Vị trí gọi đã thay đổi. Hãy chọn lại.",
            ),
            Self::InvalidFile => (
                "The workflow file is invalid.",
                "Tệp quy trình không hợp lệ.",
            ),
            Self::FileSize => ("The workflow file is too large.", "Tệp quy trình quá lớn."),
            Self::FileDepth => (
                "The workflow file is nested too deeply.",
                "Tệp quy trình có quá nhiều cấp lồng nhau.",
            ),
            Self::UnsupportedVersion => (
                "This workflow file version is unsupported.",
                "Phiên bản tệp quy trình này chưa được hỗ trợ.",
            ),
            Self::UnsupportedContent => (
                "This file contains steps or settings that cannot be imported.",
                "Tệp có bước hoặc thiết lập chưa thể nhập.",
            ),
            Self::SubflowLimit => (
                "A workflow can contain at most 64 subflows.",
                "Một quy trình có thể chứa tối đa 64 quy trình con.",
            ),
            Self::PlanLimit => (
                "Adding this call would exceed the run's step or nesting limit.",
                "Thêm lời gọi này sẽ vượt giới hạn số bước hoặc cấp lồng nhau khi chạy.",
            ),
            Self::WireSize => (
                "The combined workflow would be too large to save.",
                "Quy trình sau khi ghép sẽ quá lớn để lưu.",
            ),
            Self::WireDepth => (
                "The combined workflow would be nested too deeply to save.",
                "Quy trình sau khi ghép sẽ có quá nhiều cấp lồng nhau để lưu.",
            ),
            Self::HistoryLimit => (
                "This workflow cannot record another edit.",
                "Quy trình này không thể ghi thêm thay đổi.",
            ),
            Self::InvalidMerge => (
                "The workflow could not be added at this place.",
                "Không thể thêm quy trình vào vị trí này.",
            ),
        };
        match locale {
            catalog::Locale::En => en,
            catalog::Locale::Vi => vi,
        }
    }
}

impl std::fmt::Display for ImportSubflowError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message(catalog::Locale::En))
    }
}

impl std::error::Error for ImportSubflowError {}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SubflowFileCapabilities {
    pub reads_files: bool,
    /// Includes deleting or moving files.
    pub writes_files: bool,
    pub calls_web_servers: bool,
    /// Includes steps that use or close a browser.
    pub opens_browser: bool,
    pub runs_python: bool,
    pub runs_javascript: bool,
    pub controls_excel_or_desktop: bool,
}

impl SubflowFileCapabilities {
    fn include(&mut self, action: &catalog::Action) -> Result<(), ImportSubflowError> {
        for capability in action.capabilities {
            match *capability {
                "file.read" => self.reads_files = true,
                "file.write" | "file.delete" => self.writes_files = true,
                "network.request" => self.calls_web_servers = true,
                "browser.control" | "browser.inspect" | "browser.navigate" | "browser.session" => {
                    self.opens_browser = true;
                }
                "browser.script" => {
                    self.opens_browser = true;
                    self.runs_javascript = true;
                }
                "script.python" => self.runs_python = true,
                "script.javascript" => self.runs_javascript = true,
                "office.excel" | "office.word" | "desktop.control" | "desktop.input"
                | "desktop.inspect" | "process.launch" | "process.stop" | "process.inspect"
                | "screen.capture" | "clipboard.read" | "clipboard.write" => {
                    self.controls_excel_or_desktop = true;
                }
                "queue.enqueue" | "queue.read" | "system.inspect" | "user.prompt"
                | "user.notify" => {}
                // New capabilities need a deliberate disclosure decision.
                _ => return Err(ImportSubflowError::UnsupportedContent),
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportSetup {
    /// The containing document ID (the source workflow ID before import).
    pub subflow: Id,
    pub step: Id,
    pub action: &'static str,
    /// Exact wire field removed from that step, with no account ID or value.
    pub field: String,
}

impl ImportSetup {
    pub fn message(&self, locale: catalog::Locale) -> &'static str {
        match locale {
            catalog::Locale::En => "The saved connection was removed. Set it up for this step.",
            catalog::Locale::Vi => "Đã bỏ kết nối đã lưu. Hãy thiết lập lại kết nối cho bước này.",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubflowFilePreview {
    pub name: String,
    pub inputs: Vec<Variable>,
    pub outputs: Vec<Variable>,
    /// Authored steps, including controls and calls, counted once per document.
    pub step_count: usize,
    pub nested_subflows: usize,
    pub capabilities: SubflowFileCapabilities,
    /// Fields that will be removed and will need setup in the new workflow.
    pub setup: Vec<ImportSetup>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportedSubflow {
    pub subflow: Id,
    pub call: Id,
    /// Fields removed in this edit, identified by the new document and step IDs.
    pub setup: Vec<ImportSetup>,
}

pub fn preview_subflow_file(bytes: &[u8]) -> Result<SubflowFilePreview, ImportSubflowError> {
    let source = read_file(bytes)?;
    inspect(&source)
}

fn read_file(bytes: &[u8]) -> Result<WorkflowDraft, ImportSubflowError> {
    match decode_for_run(bytes).map_err(|error| match error {
        WorkflowError::TooLarge => ImportSubflowError::FileSize,
        WorkflowError::TooDeep => ImportSubflowError::FileDepth,
        _ => ImportSubflowError::InvalidFile,
    })? {
        OpenedWorkflow::Editable(draft) => Ok(draft),
        OpenedWorkflow::ReadOnly(draft) => Err(match draft.reason() {
            ReadOnlyReason::UnsupportedSchema(_) => ImportSubflowError::UnsupportedVersion,
            ReadOnlyReason::UnsupportedV1(v1::SUBFLOW_COUNT) => ImportSubflowError::SubflowLimit,
            ReadOnlyReason::UnsupportedV1(_) => ImportSubflowError::UnsupportedContent,
        }),
    }
}

fn documents(root: &WorkflowDocument) -> impl Iterator<Item = &WorkflowDocument> {
    root.subflows()
        .iter()
        .map(|one| &one.document)
        .chain([root])
}

fn inspect(source: &WorkflowDraft) -> Result<SubflowFilePreview, ImportSubflowError> {
    let root = source.editor.document();
    let ports = |scope| {
        root.variables()
            .iter()
            .filter(move |var| var.scope == scope)
            .cloned()
    };
    let mut preview = SubflowFilePreview {
        name: source.name().to_owned(),
        inputs: ports(Scope::Input).collect(),
        outputs: ports(Scope::Output).collect(),
        step_count: 0,
        nested_subflows: root.subflows().len(),
        capabilities: SubflowFileCapabilities::default(),
        setup: Vec::new(),
    };
    for document in documents(root) {
        for node in all_nodes(document.body()) {
            preview.step_count += 1;
            if let Node::Action { id, action } = node {
                let descriptor = descriptor(action)?;
                preview.capabilities.include(descriptor)?;
                if let Action::Catalog(action) = action {
                    for field in connection_fields(descriptor) {
                        if action.bindings.inputs.contains_key(field) {
                            preview.setup.push(ImportSetup {
                                subflow: document.id().clone(),
                                step: id.clone(),
                                action: action.id,
                                field: format!("inputs.{field}"),
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(preview)
}

fn descriptor(action: &Action) -> Result<&'static catalog::Action, ImportSubflowError> {
    match catalog::resolve(action.id(), Some(action.version())).map(|entry| &entry.kind) {
        Ok(Kind::Action(descriptor)) => Ok(descriptor),
        Ok(Kind::Control(_)) | Err(_) => Err(ImportSubflowError::UnsupportedContent),
    }
}

fn connection_fields(action: &catalog::Action) -> impl Iterator<Item = &'static str> {
    action.fields.iter().filter_map(|field| {
        (field.role == Role::CredentialInput
            || (field.role == Role::Input
                && (field.ty == FieldType::CredentialRef || field.key == "connection")))
            .then_some(field.key)
    })
}

impl WorkflowDraft {
    /// Add the workflow and one Call as a single undoable edit. Outputs remain
    /// unmapped, and an Input without a saved default is an ordinary empty
    /// Call argument.
    pub fn import_subflow_file(
        &mut self,
        target: &ImportSubflowTarget,
        bytes: &[u8],
    ) -> Result<ImportedSubflow, ImportSubflowError> {
        self.editor
            .check_target(&target.slot.workflow, target.slot.revision)
            .map_err(|_| ImportSubflowError::Target)?;
        let source = read_file(bytes)?;
        let root = self.editor.document();
        let incoming = source.editor.document();
        if root.subflows().len() + incoming.subflows().len() + 1 > MAX_SUBFLOWS {
            return Err(ImportSubflowError::SubflowLimit);
        }

        let mut preview = inspect(&source)?;
        let mut ids = ImportIds::new(self, &source);
        let mut variables = HashMap::new();
        let mut subflow_ids = HashMap::new();
        let mut nodes = HashMap::new();
        for document in documents(incoming) {
            subflow_ids.insert(document.id().clone(), ids.fresh()?);
            for var in document.variables() {
                variables.insert(var.id.clone(), ids.fresh()?);
            }
            for node in all_nodes(document.body()) {
                nodes.insert(node.id().clone(), ids.fresh()?);
            }
        }

        let subflow = mapped(&subflow_ids, incoming.id())?;
        let call = ids.fresh()?;
        let inputs = incoming
            .variables()
            .iter()
            .filter_map(|var| {
                incoming
                    .saved_value(&var.id)
                    .map(|value| Ok((mapped(&variables, &var.id)?, default_input(value))))
            })
            .collect::<Result<_, ImportSubflowError>>()?;
        let mut names = Names::new(root);
        let name = names.unique(source.name(), incoming.id());
        let mut copy = CopyDocuments {
            ids: &mut ids,
            subflows: &subflow_ids,
            nodes: &nodes,
            variables: &variables,
            node_refs: nodes.iter().collect(),
            variable_refs: variables.iter().collect(),
            known: Vec::new(),
        };
        let mut subflows = Vec::with_capacity(incoming.subflows().len() + 1);
        for nested in incoming.subflows() {
            let name = names.unique(&nested.name, nested.document.id());
            subflows.push(copy.subflow(name, &nested.document, nested.look.clone())?);
        }
        subflows.push(copy.subflow(name, incoming, source.metadata.look())?);

        for setup in &mut preview.setup {
            setup.subflow = mapped(&subflow_ids, &setup.subflow)?;
            setup.step = mapped(&nodes, &setup.step)?;
        }
        ImportEdit {
            owner: target.owner.clone(),
            command: Command::InsertCall {
                slot: target.slot.clone(),
                node_id: call.clone(),
                subflow: subflow.clone(),
                inputs,
                outputs: Default::default(),
            },
            subflows,
        }
        .apply(self)?;
        Ok(ImportedSubflow {
            subflow,
            call,
            setup: preview.setup,
        })
    }
}

fn default_input(value: &SavedValue) -> Input {
    match value {
        SavedValue::Text(value) => Input::Text(value.clone()),
        SavedValue::Integer(value) => Input::Integer(*value),
        SavedValue::Boolean(value) => Input::Boolean(*value),
        SavedValue::Date(value) => Input::Date(*value),
    }
}

#[derive(Clone, Debug)]
pub(super) struct ImportEdit {
    owner: Option<Id>,
    command: Command,
    subflows: Vec<Subflow>,
}

impl ImportEdit {
    pub(super) fn replay(mut self, draft: &mut WorkflowDraft) -> Result<(), ImportSubflowError> {
        self.command.retarget(draft.editor.document().revision());
        self.apply(draft)
    }

    fn apply(self, draft: &mut WorkflowDraft) -> Result<(), ImportSubflowError> {
        let Command::InsertCall {
            slot,
            node_id,
            subflow,
            inputs,
            outputs,
        } = &self.command
        else {
            return Err(ImportSubflowError::InvalidMerge);
        };
        let mut root = draft.editor.document().clone();
        let mut wanted = std::mem::take(&mut root.subflows);
        let (caller, saved_look) = match &self.owner {
            Some(owner) => {
                let caller = wanted
                    .iter_mut()
                    .find(|one| one.document.id() == owner)
                    .ok_or(ImportSubflowError::Target)?;
                let look = v1::Metadata::of_subflow(caller);
                (&mut caller.document, Some((&mut caller.look, look)))
            }
            None => (&mut root, None),
        };

        let metadata = saved_look
            .as_ref()
            .map_or(draft.metadata.as_ref(), |(_, meta)| meta);
        let blocks = BlockEdit::of(&self.command, &metadata.layout, caller.body())
            .map_err(|_| ImportSubflowError::InvalidMerge)?;
        let definition = self
            .subflows
            .last()
            .ok_or(ImportSubflowError::InvalidMerge)?;
        caller
            .callable
            .push(Signature::of(&definition.document).map_err(merge_error)?);
        let body =
            body_at(&mut caller.body, &slot.scope).map_err(|_| ImportSubflowError::Target)?;
        let index = slot
            .index_in(body)
            .map_err(|_| ImportSubflowError::Target)?;
        body.insert(
            index,
            Node::Call {
                id: node_id.clone(),
                subflow: subflow.clone(),
                inputs: inputs.clone(),
                outputs: outputs.clone(),
            },
        );
        let mut projected_root = None;
        if let Some(blocks) = &blocks {
            if let Some((look, mut meta)) = saved_look {
                blocks.apply(&mut meta, caller.body());
                *look = meta.look();
            } else {
                let mut meta = draft.metadata.without_nodes(&[]);
                blocks.apply(&mut meta, caller.body());
                projected_root = Some(meta);
            }
        }

        wanted.extend(self.subflows.iter().cloned());
        let mut candidate = root.with_subflows(wanted).map_err(merge_error)?;
        let owner_fits = self.owner.as_ref().is_none_or(|id| {
            candidate
                .subflow(id)
                .is_some_and(|owner| subflow::within_plan_limit(&candidate, owner.document.body()))
        });
        if !owner_fits || !subflow::within_plan_limit(&candidate, candidate.body()) {
            return Err(ImportSubflowError::PlanLimit);
        }
        candidate.revision = draft.editor.next_revision().map_err(merge_error)?;
        let candidate = EditorSession::new(candidate);
        let bytes = v1::encode(
            &candidate,
            projected_root.as_ref().unwrap_or(&draft.metadata),
        )
        .map_err(wire_error)?;
        let OpenedWorkflow::Editable(reopened) = decode_for_run(&bytes).map_err(wire_error)? else {
            return Err(ImportSubflowError::InvalidMerge);
        };
        if reopened.editor.document() != candidate.document() {
            return Err(ImportSubflowError::InvalidMerge);
        }

        draft
            .editor
            .record_document(candidate.document)
            .map_err(merge_error)?;
        let state = draft.editor.history_state();
        if let Some(blocks) = blocks.filter(|_| self.owner.is_none()) {
            draft
                .metadata
                .regroup(state, &blocks, draft.editor.document().body());
        }
        draft.history.redo_edits.clear();
        draft.history.redo_base = None;
        draft
            .history
            .applied_edits
            .push((state, RecordedEdit::Import(Box::new(self))));
        Ok(())
    }
}

fn merge_error(error: EditError) -> ImportSubflowError {
    match error {
        EditError::RevisionExhausted | EditError::HistoryExhausted => {
            ImportSubflowError::HistoryLimit
        }
        _ => ImportSubflowError::InvalidMerge,
    }
}

fn wire_error(error: WorkflowError) -> ImportSubflowError {
    match error {
        WorkflowError::TooLarge => ImportSubflowError::WireSize,
        WorkflowError::TooDeep => ImportSubflowError::WireDepth,
        _ => ImportSubflowError::InvalidMerge,
    }
}

struct CopyDocuments<'a> {
    ids: &'a mut ImportIds,
    subflows: &'a HashMap<Id, Id>,
    nodes: &'a HashMap<Id, Id>,
    variables: &'a HashMap<Id, Id>,
    node_refs: HashMap<&'a Id, &'a Id>,
    variable_refs: HashMap<&'a Id, &'a Id>,
    known: Vec<Signature>,
}

impl CopyDocuments<'_> {
    fn subflow(
        &mut self,
        name: String,
        source: &WorkflowDocument,
        look: subflow::Look,
    ) -> Result<Subflow, ImportSubflowError> {
        let variables = source
            .variables()
            .iter()
            .cloned()
            .map(|mut var| {
                var.id = mapped(self.variables, &var.id)?;
                Ok(var)
            })
            .collect::<Result<Vec<_>, ImportSubflowError>>()?;

        let mut body = source.body().to_vec();
        for node in &mut body {
            self.remap_node(node)?;
        }
        let document = WorkflowDocument::from_projected(
            mapped(self.subflows, source.id())?,
            Subflow::REVISION,
            body,
            variables,
            Callees::Before(self.known.clone()),
            true,
        )
        .map_err(merge_error)?;
        self.known
            .push(Signature::of(&document).map_err(merge_error)?);
        Ok(Subflow {
            name,
            document,
            look: self.look(look)?,
        })
    }

    fn remap_node(&self, node: &mut Node) -> Result<(), ImportSubflowError> {
        loop_edit::rename_occurrence(
            node,
            &self.node_refs,
            &self.variable_refs,
            &self.variable_refs,
            true,
        )
        .map_err(merge_error)?;
        match node {
            Node::Call {
                subflow,
                inputs,
                outputs,
                ..
            } => {
                *subflow = mapped(self.subflows, subflow)?;
                // The caller-side values were already rebound by rename_occurrence.
                *inputs = std::mem::take(inputs)
                    .into_iter()
                    .map(|(port, input)| Ok((mapped(self.variables, &port)?, input)))
                    .collect::<Result<_, ImportSubflowError>>()?;
                *outputs = std::mem::take(outputs)
                    .into_iter()
                    .map(|(port, output)| Ok((mapped(self.variables, &port)?, output)))
                    .collect::<Result<_, ImportSubflowError>>()?;
            }
            Node::Action { action, .. } => {
                let descriptor = descriptor(action)?;
                if let Action::Catalog(action) = action {
                    for field in connection_fields(descriptor) {
                        action.bindings.inputs.remove(field);
                    }
                }
            }
            Node::Control { .. }
            | Node::ForEach { .. }
            | Node::If { .. }
            | Node::IfV2 { .. }
            | Node::Try { .. } => {}
        }

        for branch in crate::Branch::ALL {
            if let Some(children) = node.branch_mut(branch) {
                for child in children {
                    self.remap_node(child)?;
                }
            }
        }
        Ok(())
    }

    fn look(&mut self, mut look: subflow::Look) -> Result<subflow::Look, ImportSubflowError> {
        look.nodes = look
            .nodes
            .into_iter()
            .map(|(id, fields)| Ok((mapped(self.nodes, &id)?, fields)))
            .collect::<Result<_, ImportSubflowError>>()?;
        for field in v1::POSITION_MAPS {
            if let Some(positions) = look.layout.get_mut(field).and_then(Value::as_object_mut) {
                *positions = std::mem::take(positions)
                    .into_iter()
                    .map(|(id, point)| {
                        let id = Id::new(&id).map_err(merge_error)?;
                        Ok((mapped(self.nodes, &id)?.as_str().to_owned(), point))
                    })
                    .collect::<Result<_, ImportSubflowError>>()?;
            }
        }
        if let Some(groups) = look.layout.get_mut("groups").and_then(Value::as_array_mut) {
            for group in groups {
                group["id"] = Value::from(self.ids.fresh()?.as_str());
                let members = group["members"]
                    .as_array_mut()
                    .ok_or(ImportSubflowError::InvalidFile)?;
                for member in members {
                    let id = Id::new(member.as_str().ok_or(ImportSubflowError::InvalidFile)?)
                        .map_err(merge_error)?;
                    *member = Value::from(mapped(self.nodes, &id)?.as_str());
                }
            }
        }
        Ok(look)
    }
}

fn mapped(ids: &HashMap<Id, Id>, old: &Id) -> Result<Id, ImportSubflowError> {
    ids.get(old)
        .cloned()
        .ok_or(ImportSubflowError::InvalidMerge)
}

struct ImportIds {
    taken: HashSet<Id>,
    prefix: String,
    next: usize,
}

impl ImportIds {
    fn new(dest: &WorkflowDraft, source: &WorkflowDraft) -> Self {
        let mut taken = dest.editor.removed_declarations.clone();
        for draft in [dest, source] {
            let root = draft.editor.document();
            for document in documents(root) {
                taken.insert(document.id().clone());
                taken.extend(document.variables().iter().map(|var| var.id.clone()));
                taken.extend(all_nodes(document.body()).map(|node| node.id().clone()));
            }
            let layouts = root.subflows().iter().map(|one| &one.look.layout);
            for layout in layouts.chain([draft.layout()]) {
                let groups = layout.get("groups").and_then(Value::as_array);
                taken.extend(
                    groups
                        .into_iter()
                        .flatten()
                        .filter_map(|group| Id::new(group.get("id")?.as_str()?).ok()),
                );
            }
        }
        Self {
            taken,
            prefix: format!("import-{}", dest.editor.last_issued.0),
            next: 0,
        }
    }

    fn fresh(&mut self) -> Result<Id, ImportSubflowError> {
        loop {
            self.next = self
                .next
                .checked_add(1)
                .ok_or(ImportSubflowError::InvalidMerge)?;
            let candidate =
                Id::new(&format!("{}-{}", self.prefix, self.next)).map_err(merge_error)?;
            if self.taken.insert(candidate.clone()) {
                return Ok(candidate);
            }
        }
    }
}

struct Names(HashSet<String>);

impl Names {
    fn new(root: &WorkflowDocument) -> Self {
        Self(
            root.subflows()
                .iter()
                .map(|one| one.name.trim().to_lowercase())
                .collect(),
        )
    }

    fn unique(&mut self, name: &str, id: &Id) -> String {
        let name = name.trim();
        let name = if name.is_empty() || name.chars().any(char::is_control) {
            id.as_str()
        } else {
            name
        };
        let mut candidate = name.to_owned();
        for number in 2.. {
            if self.0.insert(candidate.to_lowercase()) {
                break;
            }
            candidate = format!("{name} ({number})");
        }
        candidate
    }
}

#[cfg(test)]
mod tests;
