//! Portable R3 workflow drafts for the headless editor.
//!
//! Opened drafts use the same editing and undo commands as in-memory drafts.
//! Workflows outside the editor's supported subset expose their original bytes
//! and a reason for read-only mode. Decode never activates workflow contents.

mod blocks;
pub mod browser;
pub mod column_identity;
pub mod deduplicate_binding;
mod duration;
pub mod excel_session;
pub mod excel_session_lifecycle;
mod file_path_list;
pub mod group_join;
mod if_duplicate;
pub mod if_rules;
mod import_subflow;
mod json;
pub mod json_pointer;
mod pdf_pages;
pub mod predicate;
pub mod selection;
pub mod sort_binding;
pub mod typed_join;
pub mod typed_table;
mod v1;
mod wait_milliseconds;
pub mod word_session;
pub mod word_session_lifecycle;

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use lensweft_publication::{publish, Mode, PublicationError};
use serde_json::{Number, Value};
use tempfile::NamedTempFile;

use crate::{Command, EditError, EditOrigin, EditorSession, Id, Orientation, Signature, Subflow};

pub use blocks::StepBlock;
pub use duration::{ConfirmTimeoutMillis, DurationLiteral, RequestInputTimeoutMillis};
pub use file_path_list::FilePathList;
pub use if_duplicate::DuplicateIfV2Error;
pub use import_subflow::{
    preview_subflow_file, ImportBindingPreview, ImportDefaultPreview, ImportEffect, ImportSetup,
    ImportStepPreview, ImportSubflowError, ImportSubflowTarget, ImportValueKind,
    ImportValuePreview, ImportedSubflow, SubflowFileCapabilities, SubflowFilePreview,
};
pub use pdf_pages::PdfPageList;
pub use wait_milliseconds::WaitDurationMillis;

// These exact authoring candidates are bounded configuration only. They are
// not admitted by generic workflow import or Catalog construction.
pub(crate) fn tabular_successor_requires_active_route(id: &str, version: u32) -> bool {
    matches!(
        (id, version),
        (
            "data.filter" | "data.validate" | "data.group" | "data.join" | "data.deduplicate",
            1
        ) | (
            "data.filter" | "data.group" | "data.map_columns" | "data.lookup",
            typed_table::TYPED_TABLE_VERSION
        ) | (
            "data.join",
            typed_join::TYPED_JOIN_VERSION | typed_join::COMPARE_VERSION
        )
    )
}

pub const SCHEMA_VERSION: u64 = 1;
pub const MAX_WORKFLOW_BYTES: usize = 2 * 1024 * 1024;
/// Maximum depth of a JSON value, counting the root as depth zero.
pub const MAX_JSON_DEPTH: usize = 64;

/// Bounded data value, not another workflow. Reuse the duplicate-aware
/// decoder and arbitrary-precision numbers, without exposing parser errors.
#[derive(Clone)]
pub struct JsonValue(Value);

#[derive(Debug, PartialEq, Eq)]
pub enum JsonError {
    Invalid,
    TooDeep,
    TooLarge,
}

/// Local authoring classification; does not include keys, source, or positions.
#[derive(Debug, PartialEq, Eq)]
pub enum JsonValueIssue {
    DuplicateObjectKey,
    Other(JsonError),
}

impl JsonValue {
    pub const MAX_BYTES: usize = 8192;

    pub fn parse(text: &str) -> Result<Self, JsonError> {
        Self::parse_bounded(text).map_err(Self::error)
    }

    /// Use the same duplicate-aware parser and bounds as the ordinary value API.
    pub fn parse_for_authoring(text: &str) -> Result<Self, JsonValueIssue> {
        // Keep the canonical parser unchanged; classify its closed internal reason.
        Self::parse_bounded(text).map_err(|error| match error {
            WorkflowError::Invalid("duplicate JSON object key") => {
                JsonValueIssue::DuplicateObjectKey
            }
            other => JsonValueIssue::Other(Self::error(other)),
        })
    }

    /// A single HTTP page. Uses the same depth and duplicate-key rules as Parse JSON.
    pub const MAX_WEB_PAGE_BYTES: usize = 1024 * 1024;

    pub fn parse_web_page(text: &str) -> Result<Self, JsonError> {
        Self::parse_with_limit(text, Self::MAX_WEB_PAGE_BYTES).map_err(Self::error)
    }

    fn parse_bounded(text: &str) -> Result<Self, WorkflowError> {
        Self::parse_with_limit(text, Self::MAX_BYTES)
    }

    fn parse_with_limit(text: &str, limit: usize) -> Result<Self, WorkflowError> {
        if text.len() > limit {
            return Err(WorkflowError::TooLarge);
        }
        json::parse(text.as_bytes()).map(Self)
    }

    fn error(error: WorkflowError) -> JsonError {
        match error {
            WorkflowError::TooLarge => JsonError::TooLarge,
            WorkflowError::TooDeep => JsonError::TooDeep,
            _ => JsonError::Invalid,
        }
    }

    /// Whether each whole number in here is at most this far from zero. Code with
    /// numbers of a limited size would round the others without a word, and such
    /// a number is often the ID of something.
    #[must_use]
    pub fn whole_numbers_within(&self, limit: u64) -> bool {
        fn within(value: &Value, limit: u64) -> bool {
            match value {
                Value::Number(number) => {
                    let text = number.to_string();
                    let whole = text.bytes().all(|b| b == b'-' || b.is_ascii_digit());
                    !whole || text.parse().is_ok_and(|n: i64| n.unsigned_abs() <= limit)
                }
                Value::Array(parts) => parts.iter().all(|part| within(part, limit)),
                Value::Object(fields) => fields.values().all(|part| within(part, limit)),
                _ => true,
            }
        }
        within(self.as_value(), limit)
    }

    pub fn as_value(&self) -> &Value {
        &self.0
    }
}

/// Bounded, inert JSON for explicitly admitted directed authoring fields.
/// The workflow codec retains the value and numeric spelling, not formatting.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JsonLiteral {
    value: Value,
    depth: usize,
    bytes: usize,
}

/// Closed authoring feedback for Extract JSON, without source, offsets or values.
#[derive(Debug, PartialEq, Eq)]
pub enum JsonLiteralIssue {
    Validation(JsonError),
    DuplicateObjectKey,
    InexactNumberSpelling,
}

impl JsonLiteral {
    pub fn parse(text: &str) -> Result<Self, JsonError> {
        Self::parse_with_issue(text).map_err(|issue| match issue {
            JsonLiteralIssue::Validation(error) => error,
            JsonLiteralIssue::DuplicateObjectKey | JsonLiteralIssue::InexactNumberSpelling => {
                JsonError::Invalid
            }
        })
    }

    /// Same parser, admission and lexical guard as parse; only report a typed reason.
    pub fn parse_with_issue(text: &str) -> Result<Self, JsonLiteralIssue> {
        use JsonLiteralIssue::{DuplicateObjectKey, InexactNumberSpelling, Validation};

        if text.len() > MAX_WORKFLOW_BYTES {
            return Err(Validation(JsonError::TooLarge));
        }
        let value = json::parse_literal(text.as_bytes()).map_err(|error| match error {
            json::ParseError::DuplicateObjectKey => DuplicateObjectKey,
            json::ParseError::InexactNumberSpelling => InexactNumberSpelling,
            json::ParseError::Workflow(WorkflowError::TooDeep) => Validation(JsonError::TooDeep),
            json::ParseError::Workflow(_) => Validation(JsonError::Invalid),
        })?;
        Self::from_projected(value).map_err(Validation)
    }

    pub fn as_value(&self) -> &Value {
        &self.value
    }

    pub(crate) const fn compact_wire_bytes(&self) -> usize {
        self.bytes
    }

    // Import has already used the action-specific duplicate-aware decoder.
    pub(crate) fn from_projected(value: Value) -> Result<Self, JsonError> {
        fn depth(value: &Value) -> usize {
            match value {
                Value::Array(items) => items.iter().map(depth).max().map_or(0, |n| n + 1),
                Value::Object(items) => items.values().map(depth).max().map_or(0, |n| n + 1),
                _ => 0,
            }
        }

        let depth = depth(&value);
        // Root document -> body -> action -> inputs -> binding -> tagged value -> payload.
        if depth > MAX_JSON_DEPTH - 6 {
            return Err(JsonError::TooDeep);
        }
        let bytes = serde_json::to_vec(&value)
            .map_err(|_| JsonError::Invalid)?
            .len();
        if bytes > MAX_WORKFLOW_BYTES {
            return Err(JsonError::TooLarge);
        }
        Ok(Self {
            value,
            depth,
            bytes,
        })
    }
}

pub(crate) fn validate_extract_wire(editor: &EditorSession) -> Result<(), EditError> {
    v1::encode(editor, &v1::Metadata::new(String::new()))
        .map(|_| ())
        .map_err(|_| EditError::InvalidBinding)
}

pub(crate) fn split_subflow_look(
    look: &crate::subflow::Look,
    ids: &[Id],
) -> (crate::subflow::Look, crate::subflow::Look) {
    v1::Metadata::split_look(look, ids)
}

static SAVE_LOCK: Mutex<()> = Mutex::new(());

pub enum OpenedWorkflow {
    Editable(WorkflowDraft),
    ReadOnly(ReadOnlyWorkflow),
}

#[derive(Debug, Eq, PartialEq)]
pub enum ReadOnlyReason {
    UnsupportedSchema(Number),
    UnsupportedV1(&'static str),
}

pub struct ReadOnlyWorkflow {
    reason: ReadOnlyReason,
    bytes: Vec<u8>,
}

impl ReadOnlyWorkflow {
    pub fn reason(&self) -> &ReadOnlyReason {
        &self.reason
    }

    /// Preserve unsupported content verbatim without adopting a new source.
    pub fn save_copy(&self, path: &Path) -> Result<(), WorkflowError> {
        let path = absolute_destination(path)?;
        let staged = stage(&path, self.original_bytes())?;
        record_publication(publish(staged, &path, Mode::CreateNew), || {}).map_err(|error| {
            match error {
                WorkflowError::Io(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    WorkflowError::DestinationExists
                }
                other => other,
            }
        })
    }

    pub fn original_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Authoring-only diagnostics; the workflow wire and legacy dispatch stay unchanged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DraftEditError {
    Edit(EditError),
    /// The actual persistence encoder refused the candidate before publication.
    WireTooLarge,
}

impl From<DraftEditError> for EditError {
    fn from(error: DraftEditError) -> Self {
        match error {
            DraftEditError::Edit(error) => error,
            DraftEditError::WireTooLarge => EditError::InvalidBinding,
        }
    }
}

/// A table form has already authenticated its live columns. Only history may
/// replay that exact edit, with no reusable token or public command for it.
#[derive(Clone, Debug)]
struct CompareEdit {
    target: column_identity::authoring_provider::TypedTableTarget,
    incumbent: Option<crate::Action>,
    action: crate::Action,
    declare: Vec<crate::Variable>,
}

#[derive(Clone, Debug)]
enum RecordedEdit {
    Command(Box<Command>),
    Compare(Box<CompareEdit>),
    Import(Box<import_subflow::ImportEdit>),
}

/// Dispatched edits that Undo can hand to Redo, newest last.
#[derive(Clone, Debug, Default)]
struct EditHistory {
    applied_edits: Vec<(crate::HistoryStateId, RecordedEdit)>,
    redo_edits: Vec<RedoEdit>,
    redo_base: Option<crate::HistoryStateId>,
}

#[derive(Clone, Debug)]
struct RedoEdit {
    command: RecordedEdit,
    // Only this replay can reclaim IDs retired by its own Undo.
    reservations: Vec<Id>,
    declarations: std::collections::HashMap<Id, std::sync::Arc<()>>,
}

/// Immutable input to the normal encoder, without history or source file data.
pub struct WireSnapshot {
    document: crate::WorkflowDocument,
    metadata: v1::Metadata,
}

impl WireSnapshot {
    pub fn matches(&self, draft: &WorkflowDraft) -> bool {
        &self.document == draft.editor.document() && self.metadata.same_wire_fields(&draft.metadata)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, WorkflowError> {
        v1::encode(&EditorSession::new(self.document.clone()), &self.metadata)
    }
}

pub struct WorkflowDraft {
    editor: Box<EditorSession>,
    metadata: Box<v1::Metadata>,
    source: Option<Source>,
    history: Box<EditHistory>,
    native_sort_define: column_identity::authoring_provider::NativeSortDefineState,
}

struct Source {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl WorkflowDraft {
    pub fn new(name: impl Into<String>, editor: EditorSession) -> Self {
        let mut metadata = v1::Metadata::new(name.into());
        if editor.orientation() != Orientation::default() {
            metadata.set_orientation(editor.orientation());
        }
        Self {
            editor: Box::new(editor),
            metadata: Box::new(metadata),
            source: None,
            history: Box::default(),
            native_sort_define: Default::default(),
        }
    }

    pub fn editor(&self) -> &EditorSession {
        &self.editor
    }

    /// A subflow as a workflow of its own to edit. It has no file: `as_subflow`
    /// gives it back for `Command::SetSubflows`.
    pub fn open_subflow(&self, id: &Id) -> Option<Self> {
        let document = self.editor.document();
        let subflow = document.subflow(id)?;
        let opened = subflow.document.opened(document.callable_in(id));
        let mut editor = EditorSession::new(opened);
        let siblings = document
            .subflows()
            .iter()
            .map(|one| &one.document)
            .filter(|one| one.id() != id);
        let outside = std::iter::once(document).chain(siblings);
        editor.parent_ids = std::sync::Arc::new(
            outside
                .flat_map(|one| {
                    let steps = crate::all_nodes(one.body()).map(crate::Node::id);
                    let variables = one.variables().iter().map(|variable| &variable.id);
                    std::iter::once(one.id()).chain(steps).chain(variables)
                })
                .cloned()
                .collect(),
        );
        editor
            .removed_declarations
            .extend(self.editor.removed_declarations.iter().cloned());
        editor.orientation = v1::orientation(&subflow.look.layout);
        Some(Self {
            editor: Box::new(editor),
            metadata: Box::new(v1::Metadata::of_subflow(subflow)),
            source: None,
            history: Box::default(),
            native_sort_define: Default::default(),
        })
    }

    /// This draft as a subflow with its name, its layout and the names of its steps.
    pub fn as_subflow(&self) -> Subflow {
        Subflow {
            name: self.metadata.name.clone(),
            document: self.editor.document().clone(),
            look: self.metadata.look(),
        }
    }

    /// A copy to try an edit on: the same workflow with no file, no history
    /// and no live columns.
    fn detached(&self) -> Self {
        Self {
            editor: Box::new(self.editor.detached()),
            metadata: self.metadata.clone(),
            source: None,
            history: Box::default(),
            native_sort_define: Default::default(),
        }
    }

    /// Report open symbolic authoring resources. This never opens a workbook
    /// and does not block serialization or reopening of a valid draft.
    pub fn excel_session_summary(
        &self,
    ) -> Result<excel_session_lifecycle::ExcelSessionSummary, EditError> {
        excel_session_lifecycle::check_excel_sessions(self.editor.document())
            .map_err(EditError::ExcelSession)
    }

    pub fn preview_subflow(
        &self,
        selection: &crate::SubflowSelection,
    ) -> Result<crate::SubflowInterface, EditError> {
        let mut candidate = self.detached();
        candidate.dispatch(Command::ExtractSubflow(selection.clone()))?;
        selection.interface(candidate.editor.document())
    }

    pub fn dispatch(&mut self, command: Command) -> Result<(), EditError> {
        self.dispatch_with_diagnostic(command).map_err(Into::into)
    }

    pub fn dispatch_with_diagnostic(&mut self, command: Command) -> Result<(), DraftEditError> {
        self.dispatch_edit(command, false, EditOrigin::Draft)
    }

    /// Preserve the unavailable binding's exact variable and consumer IDs.
    pub fn dispatch_step_edit(&mut self, command: Command) -> Result<(), DraftEditError> {
        self.dispatch_edit(command, true, EditOrigin::Draft)
    }

    /// Whether the steps would take this edit, tried on a copy. Nothing changes,
    /// and only the edit itself can tell that the file would get too large.
    pub fn would_take(&self, command: Command) -> Result<(), DraftEditError> {
        // Paste must also survive reopening with the current subflow ports
        // and copied metadata. Other edits can still shape an incomplete draft.
        if let Command::ExtractSubflow(selection) = &command {
            return self
                .preview_subflow(selection)
                .map(|_| ())
                .map_err(DraftEditError::Edit);
        }
        if matches!(command, Command::InsertSteps { .. }) {
            return match self.detached().dispatch_step_edit(command) {
                Err(DraftEditError::WireTooLarge) => Ok(()),
                result => result,
            };
        }
        self.editor
            .detached()
            .dispatch_with_authoring_wire(command, EditOrigin::Draft, true, |_| Ok(()))
            .map_err(DraftEditError::Edit)
    }

    fn dispatch_edit(
        &mut self,
        command: Command,
        binding_detail: bool,
        origin: EditOrigin,
    ) -> Result<(), DraftEditError> {
        let before = self.editor.history_state();
        // Every dispatched edit can be redone, so undoing a plain step or a
        // loop never discards the redo of an If undone before it.
        let replay = (command != Command::Undo).then(|| command.clone());
        let renamed = match &command {
            Command::RenameStep { node_id, label, .. } => {
                let label = label
                    .as_deref()
                    .map(str::trim)
                    .filter(|label| !label.is_empty());
                if self.metadata.node_label(node_id) == label {
                    return Ok(());
                }
                Some((node_id.clone(), label.map(str::to_owned)))
            }
            _ => None,
        };
        let mut copied_metadata = match &command {
            Command::DuplicateIfV2 { nodes, locals, .. } => {
                let fresh: std::collections::HashSet<_> = nodes
                    .iter()
                    .map(|(_, id)| id)
                    .chain(locals.iter().map(|(_, var)| &var.id))
                    .collect();
                let retired = self.editor.undo.iter().any(|(_, entry)| match entry {
                    crate::UndoEntry::Deletion { node, locals, .. } => {
                        crate::all_nodes(std::slice::from_ref(node))
                            .any(|node| fresh.contains(node.id()))
                            || locals.iter().any(|(_, var, _)| fresh.contains(&var.id))
                    }
                    _ => false,
                });
                let group_collision = self
                    .layout()
                    .get("groups")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|group| group.get("id").and_then(Value::as_str))
                    .any(|group| fresh.iter().any(|id| id.as_str() == group));
                if retired || group_collision {
                    return Err(DraftEditError::Edit(EditError::InvalidBinding));
                }
                Some(self.metadata.with_copied_nodes(nodes))
            }
            Command::InsertSteps { steps, nodes, .. } => {
                let taken = |fresh: &Id| {
                    let groups = self.layout().get("groups").and_then(Value::as_array);
                    let mut groups = groups.into_iter().flatten();
                    groups.any(|group| group["id"].as_str() == Some(fresh.as_str()))
                };
                if nodes.iter().any(|(_, fresh)| taken(fresh)) {
                    return Err(DraftEditError::Edit(EditError::InvalidBinding));
                }
                Some(self.metadata.with_labels(&steps.labels, nodes))
            }
            _ => None,
        };
        let copied = matches!(&command, Command::InsertSteps { .. });
        let extracting = matches!(&command, Command::ExtractSubflow(_));
        let previous = self.editor.orientation();
        let undo = matches!(command, Command::Undo).then(|| self.editor.history_state());
        let mut projected_metadata =
            { renamed.as_ref() }.map(|(id, label)| self.metadata.with_label(id, label.as_deref()));
        let mut extracted_look = None;
        let deleted = match &command {
            Command::ExtractSubflow(selection) if selection.owner.is_none() => {
                self.editor
                    .check_target(&selection.workflow, selection.revision)
                    .map_err(DraftEditError::Edit)?;
                let ids = selection
                    .moved_ids(self.editor.document())
                    .map_err(DraftEditError::Edit)?;
                if self
                    .layout()
                    .get("groups")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .any(|group| group["id"].as_str() == Some(selection.call.as_str()))
                {
                    return Err(DraftEditError::Edit(EditError::ExtractSubflow(
                        crate::SubflowRefusal::Identity(selection.call.clone()),
                    )));
                }
                extracted_look =
                    Some((selection.subflow.clone(), self.metadata.extract_look(&ids)));
                projected_metadata = Some(self.metadata.without_nodes(&ids));
                Some(ids)
            }
            Command::DeleteAction { node_id, .. } => Some(vec![node_id.clone()]),
            Command::DeleteSteps { scope, nodes, .. } => {
                let ids = self
                    .editor
                    .steps_with_children(scope, nodes)
                    .map_err(DraftEditError::Edit)?;
                projected_metadata = Some(self.metadata.without_nodes(&ids));
                Some(ids)
            }
            Command::DeleteIfV2 {
                workflow,
                revision,
                scope,
                node_id,
            }
            | Command::DeleteForEach {
                workflow,
                revision,
                scope,
                node_id,
            }
            | Command::DeleteTry {
                workflow,
                revision,
                scope,
                node_id,
            } => {
                let ids = self
                    .editor
                    .container_deletion_ids(workflow, *revision, scope, node_id)
                    .map_err(DraftEditError::Edit)?;
                // Check the exact eventual wire, not stale layout references
                // to the subtree. History and the live metadata stay untouched.
                projected_metadata = Some(self.metadata.without_nodes(&ids));
                Some(ids)
            }
            _ => None,
        };
        if let Some(state) = undo {
            let mut restored = self.metadata.as_ref().clone();
            restored.undo_regroup(state);
            restored.restore_node(state);
            restored.undo_rename(state);
            projected_metadata = Some(restored);
        }
        let blocks = blocks::BlockEdit::of(&command, self.layout(), self.editor.document().body())
            .map_err(DraftEditError::Edit)?;
        if blocks
            .as_ref()
            .is_some_and(blocks::BlockEdit::changes_nothing)
        {
            return Ok(());
        }
        // Keep only the declarations this Undo takes out of the workflow.
        // This includes implicit locals created by structural edits.
        let reserved_before = undo.map(|_| {
            // Removed ports keep their token for Undo, but cannot grant
            // replay rights to an unrelated edit.
            let variables = &self.editor.document.variables;
            let active = variables
                .by_id
                .keys()
                .map(|id| (id.clone(), variables.declaration_tokens[id].clone()))
                .collect::<std::collections::HashMap<_, _>>();
            (self.editor.removed_declarations.clone(), active)
        });
        let metadata = projected_metadata
            .as_ref()
            .or(copied_metadata.as_ref())
            .unwrap_or(&self.metadata);
        // Preserve the existing depth-only authoring contract for these ordinary
        // Inserts; still count the full wire when size and depth both overflow.
        let text_insert_capacity = matches!(
            &command,
            Command::InsertAction { action, slot, .. }
                if crate::text_insert_preflights_capacity_only(action)
                    // Loops have no such older contract: refuse what Save would refuse.
                    && slot.scope.iter().all(|step| {
                        matches!(step.branch, crate::Branch::Then | crate::Branch::Else)
                    })
        );
        let mut wire_too_large = false;
        self.editor
            .dispatch_with_authoring_wire(command, origin, binding_detail, |candidate| {
                if let Some((id, look)) = extracted_look {
                    let subflow = candidate
                        .document
                        .subflow_mut(&id)
                        .expect("extraction installed its subflow");
                    subflow.look = look;
                }
                let regrouped = blocks.as_ref().map(|edit| {
                    let mut metadata = metadata.without_nodes(&[]);
                    edit.apply(&mut metadata, candidate.document().body());
                    metadata
                });
                let metadata = regrouped.as_ref().unwrap_or(metadata);
                let checked = if undo.is_some() {
                    v1::check_undo_capacity(candidate, metadata)
                } else if text_insert_capacity {
                    v1::check_text_insert_capacity(candidate, metadata)
                } else {
                    v1::encode(candidate, metadata).and_then(|bytes| {
                        // Copies can name something that is gone by now. What
                        // Open would not take is not put in either.
                        if copied {
                            let document = candidate.document();
                            let scope = if document.is_subflow() {
                                ProjectionScope::Subflow(document.callable())
                            } else {
                                ProjectionScope::Workflow
                            };
                            let opened = decode_in_scope(bytes, None, true, scope)?;
                            let OpenedWorkflow::Editable(opened) = opened else {
                                return Err(WorkflowError::Invalid("a copied step"));
                            };
                            if opened.editor.document() != candidate.document() {
                                return Err(WorkflowError::Invalid("a copied step"));
                            }
                        }
                        Ok(())
                    })
                };
                checked.map_err(|error| {
                    wire_too_large = matches!(error, WorkflowError::TooLarge);
                    EditError::InvalidBinding
                })
            })
            .map_err(|error| {
                if wire_too_large && !extracting {
                    DraftEditError::WireTooLarge
                } else {
                    DraftEditError::Edit(error)
                }
            })?;
        if let Some(ids) = deleted {
            self.metadata
                .remove_nodes(self.editor.history_state(), &ids);
        } else if let Some(state) = undo {
            self.metadata.undo_regroup(state);
            self.metadata.restore_node(state);
            self.metadata.undo_rename(state);
        }
        let after = self.editor.history_state();
        if let Some((id, label)) = &renamed {
            self.metadata.rename(after, id, label.as_deref());
        }
        if let Some(edit) = blocks.as_ref().filter(|_| after != before) {
            self.metadata
                .regroup(after, edit, self.editor.document().body());
        }
        if let Some(projected) = copied_metadata.take() {
            self.metadata.adopt_node_fields(projected);
        }
        if let (Some(state), Some((reserved_before, mut declarations))) = (undo, reserved_before) {
            if self
                .history
                .applied_edits
                .last()
                .is_some_and(|(edited, _)| *edited == state)
            {
                let (_, command) = self.history.applied_edits.pop().expect("matched edit");
                if let RecordedEdit::Command(command) = &command {
                    if let Command::DuplicateIfV2 { nodes, .. }
                    | Command::InsertSteps { nodes, .. } = command.as_ref()
                    {
                        self.metadata.forget_copied_node_fields(nodes);
                    }
                }
                if self.history.redo_base != Some(before) {
                    self.history.redo_edits.clear();
                }
                let reservations = self
                    .editor
                    .removed_declarations
                    .difference(&reserved_before)
                    .cloned()
                    .collect();
                declarations.retain(|id, _| !self.editor.document.variables.by_id.contains_key(id));
                self.history.redo_edits.push(RedoEdit {
                    command,
                    reservations,
                    declarations,
                });
                self.history.redo_base = Some(after);
            } else {
                self.history.redo_edits.clear();
                self.history.redo_base = None;
            }
        } else if after != before {
            self.history.redo_edits.clear();
            self.history.redo_base = None;
            if let Some(command) = replay {
                self.history
                    .applied_edits
                    .push((after, RecordedEdit::Command(Box::new(command))));
            }
        }
        if self.editor.orientation() != previous {
            self.metadata.set_orientation(self.editor.orientation());
        }
        Ok(())
    }

    /// These steps in `scope` or inside it, to put copies of them somewhere with
    /// [`Command::InsertSteps`].
    pub fn copy_steps(
        &self,
        scope: &[crate::BranchStep],
        nodes: &[Id],
    ) -> Result<crate::CopiedSteps, EditError> {
        let ids = self.editor.steps_with_children(scope, nodes)?;
        let labels = self.metadata.labels_of(ids.iter());
        let mut steps = self.editor.copy_steps(scope, nodes, labels)?;
        let taken: std::collections::HashSet<_> = ids.iter().collect();
        steps.blocks = self.blocks();
        let whole = |block: &StepBlock| block.steps.iter().all(|id| taken.contains(id));
        steps.blocks.retain(whole);
        Ok(steps)
    }

    /// Take already authored steps from a staging draft with the same workflow
    /// ID. Their local table outputs need fresh declarations in the live draft.
    pub fn copy_staged_table_steps(&self, nodes: &[Id]) -> Result<crate::CopiedSteps, EditError> {
        let mut steps = self.copy_steps(&[], nodes)?;
        steps.new_tables = true;
        Ok(steps)
    }

    /// The steps that the user put together under a name, one after the other.
    pub fn blocks(&self) -> Vec<StepBlock> {
        blocks::blocks(self.layout(), self.editor.document().body())
    }

    pub fn can_redo(&self) -> bool {
        self.history.redo_base == Some(self.editor.history_state())
            && !self.history.redo_edits.is_empty()
    }

    /// Replay the most recently undone edit against the current revision.
    pub fn redo(&mut self) -> Result<(), DraftEditError> {
        if !self.can_redo() {
            return Err(DraftEditError::Edit(EditError::InvalidScope));
        }
        let mut pending = std::mem::take(&mut self.history.redo_edits);
        let edit = pending.pop().expect("available redo");
        // Copy after Undo can reserve another ID while replaying an
        // earlier deletion. Reclaim it only for its recorded declaration.
        let mut released = Vec::new();
        for id in edit.reservations.iter().chain(edit.declarations.keys()) {
            if self.editor.removed_declarations.remove(id) {
                released.push(id.clone());
            }
        }
        let result = match edit.command.clone() {
            RecordedEdit::Command(mut command) => {
                command.retarget(self.editor.document().revision());
                self.dispatch_edit(*command, true, EditOrigin::Redo)
            }
            RecordedEdit::Compare(compare) => compare.replay(self),
            RecordedEdit::Import(import) => import.replay(self).map_err(|error| match error {
                ImportSubflowError::WireSize => DraftEditError::WireTooLarge,
                _ => DraftEditError::Edit(EditError::InvalidBinding),
            }),
        };
        if let Err(error) = result {
            self.editor.removed_declarations.extend(released);
            pending.push(edit);
            self.history.redo_edits = pending;
            return Err(error);
        }
        self.editor
            .document
            .variables
            .declaration_tokens
            .extend(edit.declarations);
        self.history.redo_base = Some(self.editor.history_state());
        self.history.redo_edits = pending;
        Ok(())
    }

    pub fn name(&self) -> &str {
        &self.metadata.name
    }

    pub fn node_label(&self, id: &Id) -> Option<&str> {
        self.metadata.node_label(id)
    }

    /// Current R3 layout metadata. An omitted orientation defaults to vertical.
    pub fn layout(&self) -> &Value {
        &self.metadata.layout
    }

    pub fn path(&self) -> Option<&Path> {
        self.source.as_ref().map(|source| source.path.as_path())
    }

    /// Exact comparison baseline from Open or the last visible publication.
    pub fn source_bytes(&self) -> Option<&[u8]> {
        self.source.as_ref().map(|source| source.bytes.as_slice())
    }

    pub fn wire_snapshot(&self) -> WireSnapshot {
        WireSnapshot {
            document: self.editor.document().clone(),
            metadata: self.metadata.without_nodes(&[]),
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, WorkflowError> {
        v1::encode(&self.editor, &self.metadata)
    }

    /// Replace the opened file only if its bytes still match the last open or
    /// save. Concurrent saves in this process are serialized. Other programs
    /// can still race between the comparison and the atomic rename.
    pub fn save(&mut self) -> Result<(), WorkflowError> {
        self.save_with(publish)
    }

    fn save_with(
        &mut self,
        publish_stage: impl FnOnce(NamedTempFile, &Path, Mode) -> Result<(), PublicationError>,
    ) -> Result<(), WorkflowError> {
        let source = self.source.as_mut().ok_or(WorkflowError::NeedsPath)?;
        let bytes = v1::encode(&self.editor, &self.metadata)?;
        let staged = stage(&source.path, &bytes)?;
        let _guard = SAVE_LOCK
            .lock()
            .map_err(|_| io::Error::other("save lock poisoned"))?;
        match read_regular(&source.path) {
            Ok(current) if current == source.bytes => {}
            Ok(_) | Err(WorkflowError::TooLarge | WorkflowError::NotRegularFile) => {
                return Err(WorkflowError::ExternalChange);
            }
            Err(WorkflowError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                return Err(WorkflowError::ExternalChange);
            }
            Err(error) => return Err(error),
        }
        record_publication(publish_stage(staged, &source.path, Mode::Replace), || {
            source.bytes = bytes
        })
    }

    /// Once visible, the new path becomes the comparison baseline for Save,
    /// including when the final durability acknowledgement fails.
    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<(), WorkflowError> {
        self.save_as_with(path.as_ref(), publish)
    }

    fn save_as_with(
        &mut self,
        path: &Path,
        publish_stage: impl FnOnce(NamedTempFile, &Path, Mode) -> Result<(), PublicationError>,
    ) -> Result<(), WorkflowError> {
        let path = absolute_destination(path)?;
        let bytes = self.to_bytes()?;
        let staged = stage(&path, &bytes)?;
        let _guard = SAVE_LOCK
            .lock()
            .map_err(|_| io::Error::other("save lock poisoned"))?;
        record_publication(publish_stage(staged, &path, Mode::CreateNew), || {
            self.source = Some(Source { path, bytes })
        })
        .map_err(|error| match error {
            WorkflowError::Io(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                WorkflowError::DestinationExists
            }
            other => other,
        })
    }
}

// Only a visible publication advances the draft's path and comparison bytes.
fn record_publication(
    result: Result<(), PublicationError>,
    on_visible: impl FnOnce(),
) -> Result<(), WorkflowError> {
    let acknowledgement = match result {
        Ok(()) => Ok(()),
        Err(PublicationError::BeforePublication(e)) => return Err(WorkflowError::Io(e)),
        Err(PublicationError::VisibleDurabilityUncertain(e)) => {
            Err(WorkflowError::VisibleDurabilityUncertain(e))
        }
    };
    on_visible();
    acknowledgement
}

#[derive(Debug)]
pub enum WorkflowError {
    Io(io::Error),
    VisibleDurabilityUncertain(io::Error),
    InvalidJson(serde_json::Error),
    Invalid(&'static str),
    TooLarge,
    TooDeep,
    NotRegularFile,
    NeedsPath,
    DestinationExists,
    ExternalChange,
}

impl fmt::Display for WorkflowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VisibleDurabilityUncertain(error) => write!(
                f,
                "workflow is visible but durability is uncertain: {error}"
            ),
            Self::Io(error) => write!(f, "workflow file I/O failed: {error}"),
            Self::InvalidJson(error) => write!(f, "invalid workflow JSON: {error}"),
            Self::Invalid(reason) => write!(f, "invalid workflow: {reason}"),
            Self::TooLarge => write!(f, "workflow exceeds {MAX_WORKFLOW_BYTES} bytes"),
            Self::TooDeep => write!(f, "workflow exceeds {MAX_JSON_DEPTH} JSON levels"),
            Self::NotRegularFile => f.write_str("workflow path must be a regular file"),
            Self::NeedsPath => f.write_str("choose a path with Save As"),
            Self::DestinationExists => f.write_str("Save As destination already exists"),
            Self::ExternalChange => f.write_str("workflow file changed since open or save"),
        }
    }
}

impl std::error::Error for WorkflowError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) | Self::VisibleDurabilityUncertain(error) => Some(error),
            Self::InvalidJson(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for WorkflowError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for WorkflowError {
    fn from(error: serde_json::Error) -> Self {
        Self::InvalidJson(error)
    }
}

/// Open a bounded local .lwflow file. Only an editable result can be saved.
pub fn open(path: impl AsRef<Path>) -> Result<OpenedWorkflow, WorkflowError> {
    let path = absolute_destination(path.as_ref())?;
    let bytes = read_regular(&path)?;
    decode_owned(bytes, Some(path), false)
}

/// Import workflow bytes without a save path. Call Save As to create a draft file.
pub fn decode(bytes: &[u8]) -> Result<OpenedWorkflow, WorkflowError> {
    if bytes.len() > MAX_WORKFLOW_BYTES {
        return Err(WorkflowError::TooLarge);
    }
    decode_owned(bytes.to_vec(), None, false)
}

fn decode_owned(
    bytes: Vec<u8>,
    path: Option<PathBuf>,
    table_forms: bool,
) -> Result<OpenedWorkflow, WorkflowError> {
    decode_in_scope(bytes, path, table_forms, ProjectionScope::Workflow)
}

/// An editor may encode a child draft in a workflow envelope to check wire
/// limits. Only that internal round trip borrows the parent's signatures.
enum ProjectionScope<'a> {
    Workflow,
    Subflow(&'a [Signature]),
}

fn decode_in_scope(
    bytes: Vec<u8>,
    path: Option<PathBuf>,
    table_forms: bool,
    scope: ProjectionScope<'_>,
) -> Result<OpenedWorkflow, WorkflowError> {
    let (document, respelled) = match json::parse_workflow(&bytes) {
        // A sound file with a typed number that Save would respell (`1E3`).
        Err(json::ParseError::InexactNumberSpelling) => (json::parse(&bytes)?, true),
        parsed => (parsed.map_err(json::ParseError::into_workflow)?, false),
    };
    let version = document
        .get("schema_version")
        .and_then(Value::as_number)
        .filter(|version| {
            version.as_str().bytes().all(|byte| byte.is_ascii_digit()) && version.as_str() != "0"
        })
        .ok_or(WorkflowError::Invalid("expected a positive schema_version"))?;

    let reason = if version.as_u64() == Some(SCHEMA_VERSION) {
        match v1::project(&document, table_forms, scope) {
            Ok(_) if respelled => ReadOnlyReason::UnsupportedV1("number literal spelling"),
            Ok((editor, metadata)) => {
                return Ok(OpenedWorkflow::Editable(WorkflowDraft {
                    editor: Box::new(editor),
                    metadata: Box::new(metadata),
                    source: path.map(|path| Source { path, bytes }),
                    history: Box::default(),
                    native_sort_define: Default::default(),
                }));
            }
            Err(v1::ProjectionError::Invalid(reason)) => {
                return Err(WorkflowError::Invalid(reason));
            }
            Err(v1::ProjectionError::Unsupported(reason)) => ReadOnlyReason::UnsupportedV1(reason),
        }
    } else {
        ReadOnlyReason::UnsupportedSchema(version.clone())
    };
    Ok(OpenedWorkflow::ReadOnly(ReadOnlyWorkflow { reason, bytes }))
}

fn absolute_destination(path: &Path) -> Result<PathBuf, WorkflowError> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing workflow file name"))?;
    let parent = path.parent().filter(|path| !path.as_os_str().is_empty());
    Ok(fs::canonicalize(parent.unwrap_or(Path::new(".")))?.join(name))
}

/// Read bounded workflow bytes without interpreting or rewriting them.
pub fn read_regular(path: &Path) -> Result<Vec<u8>, WorkflowError> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(WorkflowError::NotRegularFile);
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(WorkflowError::NotRegularFile);
    }
    if metadata.len() > MAX_WORKFLOW_BYTES as u64 {
        return Err(WorkflowError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_WORKFLOW_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_WORKFLOW_BYTES {
        return Err(WorkflowError::TooLarge);
    }
    Ok(bytes)
}

fn stage(path: &Path, bytes: &[u8]) -> Result<NamedTempFile, WorkflowError> {
    let parent = path.parent().expect("absolute workflow path");
    let mut staged = NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    Ok(staged)
}

#[cfg(test)]
mod publication_tests {
    use super::*;

    #[test]
    fn lost_save_acknowledgement_tracks_visible_bytes_for_guarded_retry() {
        for save_as in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let original = dir.path().join("Cà phê.lwflow");
            let copy = dir.path().join("saved copy.lwflow");
            let fixture = include_bytes!("../tests/fixtures/studio-v1.lwflow");
            fs::write(&original, fixture).unwrap();
            let OpenedWorkflow::Editable(mut draft) = open(&original).unwrap() else {
                panic!()
            };
            let document = draft.editor().document();
            draft
                .dispatch(Command::InsertAction {
                    slot: crate::InsertionSlot {
                        workflow: document.id().clone(),
                        revision: document.revision(),
                        scope: vec![],
                        left: document.body().last().map(|node| node.id().clone()),
                        right: None,
                    },
                    node_id: Id::new("inserted").unwrap(),
                    action: crate::Action::Log {
                        message: "saved".into(),
                    },
                })
                .unwrap();
            let fail_before = |_: NamedTempFile, _: &Path, _: Mode| {
                Err(PublicationError::BeforePublication(io::Error::other(
                    "injected flush failure",
                )))
            };
            let result = if save_as {
                draft.save_as_with(&copy, fail_before)
            } else {
                draft.save_with(fail_before)
            };
            assert!(matches!(result, Err(WorkflowError::Io(_))));
            assert_eq!(draft.path().unwrap(), fs::canonicalize(&original).unwrap());
            assert_eq!(fs::read(&original).unwrap(), fixture);
            assert!(!copy.exists());

            let lose_ack = |stage: NamedTempFile, path: &Path, mode| {
                publish(stage, path, mode)?;
                Err(PublicationError::VisibleDurabilityUncertain(
                    io::Error::other("injected lost acknowledgement"),
                ))
            };
            let result = if save_as {
                draft.save_as_with(&copy, lose_ack)
            } else {
                draft.save_with(lose_ack)
            };
            assert!(matches!(
                result,
                Err(WorkflowError::VisibleDurabilityUncertain(_))
            ));
            let visible = if save_as { &copy } else { &original };
            assert_eq!(draft.path().unwrap(), fs::canonicalize(visible).unwrap());
            assert_eq!(fs::read(visible).unwrap(), draft.to_bytes().unwrap());
            if save_as {
                assert!(matches!(
                    draft.save_as(&copy),
                    Err(WorkflowError::DestinationExists)
                ));
                assert_eq!(fs::read(&original).unwrap(), fixture);
            }
            draft.dispatch(Command::Undo).unwrap();
            draft.save().unwrap();
            assert_eq!(fs::read(visible).unwrap(), draft.to_bytes().unwrap());
            fs::write(visible, b"external edit").unwrap();
            assert!(matches!(draft.save(), Err(WorkflowError::ExternalChange)));
            assert_eq!(fs::read(visible).unwrap(), b"external edit");
        }
    }

    #[cfg(windows)]
    #[test]
    fn save_refused_by_windows_delete_sharing_retries_after_handle_closes() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("locked.lwflow");
        let fixture = include_bytes!("../tests/fixtures/studio-v1.lwflow");
        fs::write(&path, fixture).unwrap();
        let OpenedWorkflow::Editable(mut draft) = open(&path).unwrap() else {
            panic!()
        };
        draft
            .dispatch(Command::SetOrientation(Orientation::Vertical))
            .unwrap();
        // FILE_SHARE_READ | FILE_SHARE_WRITE, deny delete/rename while held.
        let held = File::options()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        assert!(matches!(draft.save(), Err(WorkflowError::Io(_))));
        assert_eq!(fs::read(&path).unwrap(), fixture);
        drop(held);
        draft.save().unwrap();
        assert_eq!(fs::read(path).unwrap(), draft.to_bytes().unwrap());
    }
}
#[cfg(test)]
#[test]
fn extract_literal_issues_distinguish_refusals_without_changing_legacy_wire() {
    assert_eq!(
        JsonLiteral::parse_with_issue(r#"{"nested":[{"private":1,"private":2}]}"#),
        Err(JsonLiteralIssue::DuplicateObjectKey)
    );
    for invalid in ["1E3", "1e3", r#"{"nested":[1E-2]}"#] {
        assert_eq!(
            JsonLiteral::parse_with_issue(invalid),
            Err(JsonLiteralIssue::InexactNumberSpelling)
        );
        assert_eq!(JsonLiteral::parse(invalid), Err(JsonError::Invalid));
        assert!(JsonValue::parse(invalid).is_ok());
    }
    assert_eq!(
        JsonLiteral::parse(r#"{"x":1,"x":2}"#),
        Err(JsonError::Invalid)
    );
    assert_eq!(
        JsonLiteral::parse_with_issue("01"),
        Err(JsonLiteralIssue::Validation(JsonError::Invalid))
    );
    let deep = format!(
        "{}null{}",
        "[".repeat(MAX_JSON_DEPTH),
        "]".repeat(MAX_JSON_DEPTH),
    );
    assert_eq!(
        JsonLiteral::parse_with_issue(&deep),
        Err(JsonLiteralIssue::Validation(JsonError::TooDeep))
    );
    assert_eq!(
        JsonLiteral::parse_with_issue(&" ".repeat(MAX_WORKFLOW_BYTES + 1)),
        Err(JsonLiteralIssue::Validation(JsonError::TooLarge))
    );
    let exact = r#"{"n":1e+3,"z":-0,"text":"1E3"}"#;
    let literal = JsonLiteral::parse_with_issue(exact).unwrap();
    assert_eq!(literal, JsonLiteral::parse(exact).unwrap());
    assert_eq!(literal.as_value()["n"].to_string(), "1e+3");
    assert_eq!(literal.as_value()["z"].to_string(), "-0");
    assert_eq!(literal.as_value()["text"].as_str(), Some("1E3"));
    assert_eq!(
        JsonValue::parse_for_authoring(r#"{"x":1,"x":2}"#).err(),
        Some(JsonValueIssue::DuplicateObjectKey)
    );
}
