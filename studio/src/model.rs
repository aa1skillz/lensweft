use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use lensweft_editor::workflow::{
    self, DraftEditError, OpenedWorkflow, ReadOnlyReason, ReadOnlyWorkflow, WorkflowDraft,
    WorkflowError,
};
use lensweft_editor::{
    Action, Binding, Bindings, Branch, BranchStep, Command, EditError, EditorSession,
    HistoryStateId, Id, Input, InsertionSlot, Node, Orientation, Scalar, Scope, Variable,
    WorkflowDocument,
};

#[cfg(test)]
use crate::catalog::LOG;
use crate::catalog::{Entry, LOG_NAME, LOG_VI, Locale, Msg, Pattern};
pub(super) const SAVED_DATE_WIRE_TOO_LARGE: Msg = Msg::Source(
    "The edit exceeds the saved workflow size limit.",
    "Thay đổi vượt quá giới hạn dung lượng quy trình đã lưu.",
);
pub const SAMPLE_MESSAGES: [&str; 3] = [
    "Intake received",
    "Record accepted",
    "Send to manual review",
];
const REQUIRED_MESSAGE: &str = "Enter a message before applying.";
const STALE_MESSAGE_EDIT: &str = "This step changed. Select it again.";
const DOCUMENT_NAME: &str = "Intake review";
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum View {
    #[default]
    Flowchart,
    Steps,
}

/// "For each item" when it goes over the rows of a table.
pub(crate) const ROWS_TITLE: Msg = Msg::Source("For each row", "Lặp từng hàng");
pub(crate) const STEP_ADDED: Msg = Msg::Source(
    "Step added · Ctrl+Z to undo",
    "Đã thêm bước · Ctrl+Z để hoàn tác",
);

#[derive(Clone, PartialEq, Eq)]
pub struct ActionTarget {
    pub node_id: Id,
    after: InsertionSlot,
    pub earlier: Option<InsertionSlot>,
    pub later: Option<InsertionSlot>,
    survivor: Option<Id>,
}

impl ActionTarget {
    pub fn accepts_gap(&self, slot: &InsertionSlot) -> bool {
        self.after.workflow == slot.workflow
            && self.after.revision == slot.revision
            // Any branch, but none inside the step itself.
            && slot.scope.iter().all(|step| step.parent != self.node_id)
            && slot.left.as_ref() != Some(&self.node_id)
            && slot.right.as_ref() != Some(&self.node_id)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct BindingTarget {
    workflow: Id,
    revision: u64,
    node_id: Id,
}

// Undo restores content while revision keeps advancing. Orientation is persisted
// independently of the semantic edit history.
#[derive(Clone, Copy, Eq, PartialEq)]
struct SavedPoint {
    state: HistoryStateId,
    orientation: Orientation,
}

impl SavedPoint {
    fn capture(editor: &EditorSession) -> Self {
        Self {
            state: editor.history_state(),
            orientation: editor.orientation(),
        }
    }
}

// Transient focus hints for one narrow Undo case, not workflow history.
struct DuplicateUndoFocus {
    before: HistoryStateId,
    after: HistoryStateId,
    source: Id,
    copy: Id,
    scope: Vec<BranchStep>,
}

// A revision owns the ordering, not the nodes. Resolve through the live
// document so this index cannot extend a node's lifetime past an edit.
struct NodeIndex {
    revision: u64,
    locations: HashMap<Id, NodeLocation>,
}

struct NodeLocation {
    parent: Rc<[(usize, Branch)]>,
    offset: usize,
}

impl NodeIndex {
    fn build(document: &WorkflowDocument) -> Self {
        fn visit(nodes: &[Node], path: &mut Vec<(usize, Branch)>, index: &mut NodeIndex) {
            let parent: Rc<[_]> = path.as_slice().into();
            for (offset, node) in nodes.iter().enumerate() {
                index.locations.insert(
                    node.id().clone(),
                    NodeLocation {
                        parent: parent.clone(),
                        offset,
                    },
                );
                for (arm, body) in node.arms() {
                    path.push((offset, arm));
                    visit(body, path, index);
                    path.pop();
                }
            }
        }
        let mut index = Self {
            revision: document.revision(),
            locations: HashMap::with_capacity(document.body().len()),
        };
        visit(document.body(), &mut Vec::new(), &mut index);
        index
    }
}

pub struct Draft {
    node_index: RefCell<Option<NodeIndex>>,
    workflow: WorkflowDraft,
    duplicate_undo_focus: Vec<DuplicateUndoFocus>,
    // None after uncertain publication.
    // Only a durable save can establish a new point in this draft.
    saved: Option<SavedPoint>,
    pub view: View,
    /// Local canvas choice. The file's authored layout stays untouched.
    pub(crate) canvas_direction: Option<Orientation>,
    pub selected: Option<Id>,
    pub(crate) additional_steps: HashSet<Id>,
    /// What the step that is being added makes for its results.
    new_values: Vec<Variable>,
    /// The saved step that is changed, where a step would be added.
    changed_step: Option<BindingTarget>,
    /// Steps that put away the ones inside them, in Steps only. Like the
    /// selection it is never part of the saved file or of Undo.
    pub(crate) folded: HashSet<Id>,
    /// A run stops before these steps. A step that is gone keeps its mark, so
    /// that Undo brings back both.
    pub(crate) marks: HashSet<Id>,
    /// The blocks that show as one card.
    pub(crate) folded_blocks: HashSet<Id>,
    // Session-only, scoped to this open document. Never part of SavedPoint or Undo.
    pub(crate) debugger_draft: Rc<()>,
    pub(crate) debugger_marks: (Option<u64>, HashSet<Id>),
    #[cfg(all(test, target_os = "linux"))]
    pub step: Option<crate::studio::csv_step::Session>,
}

pub enum Document {
    Editable(Box<Draft>),
    ReadOnly {
        path: PathBuf,
        workflow: ReadOnlyWorkflow,
    },
}

impl Document {
    pub fn open(path: PathBuf) -> Result<Self, WorkflowError> {
        let workflow = workflow::column_identity::saved::open_for_authoring(&path)?;
        Ok(Self::from_opened(path, workflow))
    }

    pub(crate) fn from_opened(path: PathBuf, workflow: OpenedWorkflow) -> Self {
        match workflow {
            OpenedWorkflow::Editable(workflow) => Self::Editable(Box::new(Draft::new(workflow))),
            OpenedWorkflow::ReadOnly(workflow) => Self::ReadOnly { path, workflow },
        }
    }

    pub fn editable(&self) -> Option<&Draft> {
        match self {
            Self::Editable(draft) => Some(draft),
            Self::ReadOnly { .. } => None,
        }
    }

    pub fn editable_mut(&mut self) -> Option<&mut Draft> {
        match self {
            Self::Editable(draft) => Some(draft),
            Self::ReadOnly { .. } => None,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Editable(draft) => draft.path(),
            Self::ReadOnly { path, .. } => Some(path.as_path()),
        }
    }

    pub fn title(&self) -> String {
        self.path()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                self.editable()
                    .map_or(DOCUMENT_NAME, |draft| draft.workflow.name())
                    .to_owned()
            })
    }
}

pub fn read_only_message(workflow: &ReadOnlyWorkflow, locale: Locale) -> String {
    match workflow.reason() {
        ReadOnlyReason::UnsupportedSchema(version) => locale.format(Pattern::ReadOnlySchema {
            version: version.to_string(),
        }),
        ReadOnlyReason::UnsupportedV1(reason) => locale.format(Pattern::ReadOnlyUnsupported {
            reason: reason.to_string(),
        }),
    }
}

// Opening the picker freezes the anchor identity, not the display language.
// Preserve authored labels byte-for-byte and defer all other titles to render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnchorTitle {
    Authored(String),
    Resource(Msg),
}

impl AnchorTitle {
    pub(crate) fn render(&self, locale: Locale) -> String {
        match self {
            Self::Authored(title) => title.clone(),
            Self::Resource(key) => locale.label(*key).to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GapLabel {
    Before(AnchorTitle),
    After(AnchorTitle),
    First,
}

#[derive(Clone)]
pub struct Target {
    pub slot: InsertionSlot,
    pub label: GapLabel,
    pub scope: Msg,
    /// Item name of the loop whose body this gap is in. It tells the gaps of
    /// nested loops apart.
    pub item: Option<String>,
}

impl Target {
    pub(crate) fn in_loop(&self) -> bool {
        self.slot
            .scope
            .iter()
            .any(|step| step.branch == Branch::Body)
    }

    // Key by structural path and left anchor, so focus can return to the same
    // location after an insertion adds a new gap to its right.
    pub fn key(&self) -> String {
        let mut key = String::from("insert");
        for step in &self.slot.scope {
            key.push('/');
            key.push_str(step.parent.as_str());
            key.push_str(match step.branch {
                Branch::Body => "/body",
                Branch::Then => "/then",
                Branch::Else => "/else",
                Branch::Try => "/try",
                Branch::Catch => "/catch",
            });
        }
        key.push('/');
        key.push_str(self.slot.left.as_ref().map_or("~", Id::as_str));
        key
    }

    /// After the last step, outside every branch and loop.
    pub fn ends_workflow(&self) -> bool {
        self.slot.scope.is_empty() && self.slot.right.is_none()
    }

    pub fn description(&self, locale: Locale) -> String {
        let label = match &self.label {
            GapLabel::Before(title) => locale.format(Pattern::BeforeAction {
                title: title.render(locale),
            }),
            GapLabel::After(title) => locale.format(Pattern::AfterAction {
                title: title.render(locale),
            }),
            GapLabel::First => locale.label(Msg::FirstAction).to_owned(),
        };
        let scope = locale.label(self.scope);
        match &self.item {
            Some(item) => format!("{label} · {scope} · {item}"),
            None => format!("{label} · {scope}"),
        }
    }
}

const UNCHANGED: &str = " Nothing was changed.";
const UNCHANGED_VI: &str = " Chưa có gì thay đổi.";

impl Draft {
    pub(crate) fn authored_name(&self) -> &str {
        self.workflow.name()
    }

    pub(crate) fn new(workflow: WorkflowDraft) -> Self {
        // A file opens with its blocks folded: its outline comes first.
        let folded_blocks = workflow.blocks().into_iter().map(|block| block.id);
        let folded_blocks = folded_blocks.collect();
        Self {
            node_index: RefCell::default(),
            saved: Some(SavedPoint::capture(workflow.editor())),
            workflow,
            duplicate_undo_focus: Vec::new(),
            view: View::Flowchart,
            canvas_direction: None,
            selected: None,
            additional_steps: HashSet::new(),
            new_values: Vec::new(),
            changed_step: None,
            folded: HashSet::new(),
            folded_blocks,
            marks: HashSet::new(),
            debugger_draft: Rc::new(()),
            debugger_marks: Default::default(),
            #[cfg(all(test, target_os = "linux"))]
            step: None,
        }
    }

    // A newly created workflow must prompt on replacement, even before
    // its first edit. The normal Save As path establishes its saved point.
    pub(crate) fn from_template(workflow: WorkflowDraft) -> Self {
        Self {
            saved: None,
            ..Self::new(workflow)
        }
    }

    pub fn sample() -> Self {
        let node = |key, message: &str| Node::Action {
            id: id(key),
            action: Action::Log {
                message: message.into(),
            },
        };
        let body = vec![
            node("intake", SAMPLE_MESSAGES[0]),
            Node::If {
                id: id("intake_valid"),
                condition: true,
                then_body: vec![node("accepted", SAMPLE_MESSAGES[1])],
                else_body: vec![node("review", SAMPLE_MESSAGES[2])],
            },
        ];
        let result = lensweft_editor::Variable {
            id: id("file_result"),
            name: "Result".into(),
            ty: lensweft_editor::Scalar::Text,
            scope: lensweft_editor::Scope::Local,
        };
        let exists = lensweft_editor::Variable {
            id: id("file_exists"),
            name: "Exists".into(),
            ty: lensweft_editor::Scalar::Boolean,
            scope: lensweft_editor::Scope::Local,
        };
        let rows = lensweft_editor::Variable {
            id: id("csv_rows"),
            name: "Rows".into(),
            ty: lensweft_editor::Scalar::DataTable,
            scope: lensweft_editor::Scope::Local,
        };
        let editor = EditorSession::new(
            WorkflowDocument::with_variables(
                id("intake_review"),
                0,
                body,
                vec![result, rows, exists],
            )
            .unwrap(),
        );
        let mut draft = Self::new(WorkflowDraft::new(DOCUMENT_NAME, editor));
        draft.selected = Some(id("intake"));
        draft
    }

    pub(super) fn portable_test_wire(&self) -> Result<Vec<u8>, WorkflowError> {
        self.workflow.to_bytes()
    }

    #[cfg(all(test, any(target_os = "linux", windows)))]
    pub fn workflow_bytes(&self) -> Vec<u8> {
        self.workflow.to_bytes().unwrap()
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn matches_wire(&self, bytes: &[u8]) -> bool {
        self.workflow.to_bytes().is_ok_and(|wire| wire == bytes)
    }

    pub(super) fn workflow_draft(&self) -> &WorkflowDraft {
        &self.workflow
    }

    /// One edit of the workflow with one Undo.
    pub(super) fn edit_steps(
        &mut self,
        command: lensweft_editor::Command,
    ) -> Result<(), DraftEditError> {
        self.workflow.dispatch_step_edit(command)
    }

    pub(crate) fn workflow_draft_mut(&mut self) -> &mut WorkflowDraft {
        &mut self.workflow
    }

    pub fn editor(&self) -> &EditorSession {
        self.workflow.editor()
    }

    pub fn document(&self) -> &WorkflowDocument {
        self.editor().document()
    }

    pub fn path(&self) -> Option<&Path> {
        self.workflow.path()
    }

    pub fn is_dirty(&self) -> bool {
        self.saved != Some(SavedPoint::capture(self.editor()))
    }

    pub fn save(&mut self) -> Result<(), WorkflowError> {
        let result = self.workflow.save();
        self.finish_save(result)
    }

    pub fn save_as(&mut self, path: &Path) -> Result<(), WorkflowError> {
        let result = self.workflow.save_as(path);
        self.finish_save(result)
    }

    fn finish_save(&mut self, result: Result<(), WorkflowError>) -> Result<(), WorkflowError> {
        match &result {
            Ok(()) => self.saved = Some(SavedPoint::capture(self.editor())),
            Err(WorkflowError::VisibleDurabilityUncertain(_)) => self.saved = None,
            Err(_) => {}
        }
        result
    }

    pub fn root(&self) -> Sequence<'_> {
        Sequence {
            draft: self,
            nodes: self.document().body(),
            scope: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn node_title(&self, node: &Node) -> &str {
        self.localized_title(node, Locale::En)
    }

    pub fn localized_title(&self, node: &Node, locale: Locale) -> &str {
        self.workflow
            .node_label(node.id())
            .or_else(|| self.called(node).map(|subflow| subflow.name.as_str()))
            .unwrap_or_else(|| locale.label(self.title_key(node)))
    }

    /// The subflow that this step runs.
    pub(super) fn called(&self, node: &Node) -> Option<&lensweft_editor::Subflow> {
        match node {
            Node::Call { subflow, .. } => self.document().subflow(subflow),
            _ => None,
        }
    }

    pub(crate) fn anchor_title(&self, node: &Node) -> AnchorTitle {
        let called = self.called(node).map(|subflow| subflow.name.as_str());
        match self.workflow.node_label(node.id()).or(called) {
            Some(title) => AnchorTitle::Authored(title.to_owned()),
            None => AnchorTitle::Resource(self.title_key(node)),
        }
    }

    pub(crate) fn title_key(&self, node: &Node) -> Msg {
        if let Node::Action {
            action: action @ Action::Catalog(_),
            ..
        } = node
        {
            let own = crate::catalog::registered_entry(action.id(), action.version())
                .filter(|entry| entry.has_own_form());
            if let Some(entry) = own.or_else(|| crate::catalog::binding_entry(action)) {
                return entry.title;
            }
            return lensweft_catalog::resolve(action.id(), Some(action.version()))
                .map_or(Msg::Source(action.id(), ""), |entry| {
                    crate::catalog::title(entry)
                });
        }
        if self.document().id().as_str() == "intake_review" {
            match node.id().as_str() {
                "intake" => return Msg::SampleIntake,
                "intake_valid" => return Msg::SampleValid,
                "accepted" => return Msg::SampleAccepted,
                "review" => return Msg::SampleReview,
                _ => {}
            }
        }
        match node {
            Node::Action { .. } => Msg::Source(LOG_NAME, LOG_VI),
            Node::ForEach { items, .. } => {
                let mut variables = self.document().variables().iter();
                match variables.any(|one| one.id == *items && one.ty == Scalar::DataTable) {
                    true => ROWS_TITLE,
                    false => crate::catalog::LOOP_TITLE,
                }
            }
            Node::Control { kind, .. } => lensweft_catalog::resolve(kind.catalog_id(), None)
                .map_or(Msg::Source(kind.catalog_id(), ""), |entry| {
                    crate::catalog::title(entry)
                }),
            Node::Try { .. } => Msg::Source("Try", "Thử"),
            Node::Call { .. } => Msg::Source("Run a subflow", "Chạy quy trình con"),
            Node::If { .. } | Node::IfV2 { .. } => Msg::ConditionTitle,
        }
    }

    pub fn select_view(&mut self, view: View) {
        self.view = view;
    }

    pub(crate) fn direction(&self) -> Orientation {
        self.canvas_direction
            .unwrap_or_else(|| self.editor().orientation())
    }

    pub fn orient(&mut self, orientation: Orientation) {
        self.canvas_direction = None;
        if self.editor().orientation() != orientation {
            self.workflow
                .dispatch(Command::SetOrientation(orientation))
                .expect("orientation is presentation state");
        }
        self.select_view(View::Flowchart);
    }

    pub fn insert(
        &mut self,
        target: &Target,
        entry: &Entry,
        message: &str,
    ) -> Result<(), &'static str> {
        self.insert_action(target, entry.bind(message)?)
    }

    pub fn insert_action(&mut self, target: &Target, action: Action) -> Result<(), &'static str> {
        self.insert_configured(&target.slot, action, None)
            .map_err(edit_message)
    }

    /// Submit the existing inert Text profiles with their persisted capacity diagnostic.
    pub(super) fn insert_opaque_system_text(
        &mut self,
        target: &Target,
        action: Action,
        locale: Locale,
    ) -> Result<(), &'static str> {
        let action_id = action.id();
        if !matches!(
            (action_id, action.version()),
            (
                crate::catalog::ENVIRONMENT_ID | crate::catalog::NOTIFY_ID,
                1
            )
        ) {
            return Err(edit_message(EditError::InvalidBinding));
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(|error| match error {
                DraftEditError::WireTooLarge => locale.label(bounded_authoring_error(error)),
                DraftEditError::Edit(error) if action_id == crate::catalog::NOTIFY_ID => {
                    edit_message(error)
                }
                DraftEditError::Edit(_) => locale.label(Msg::FormStale),
            })
    }

    /// Write a script or a formula step with the variables that it makes: a new
    /// one at the slot, or the saved one.
    pub(super) fn write_step(
        &mut self,
        step: (&'static str, u32),
        slot: Option<&InsertionSlot>,
        saved: Option<Id>,
        bindings: Bindings,
        variables: Vec<Variable>,
    ) -> Result<(), DraftEditError> {
        let revision = self.document().revision();
        let node_id = saved.unwrap_or_else(|| self.fresh_authored_id("read", revision));
        self.workflow.dispatch_with_diagnostic(Command::WriteStep {
            step,
            workflow: self.document().id().clone(),
            revision,
            slot: slot.cloned(),
            node_id: node_id.clone(),
            bindings,
            variables,
        })?;
        self.additional_steps.clear();
        self.selected = Some(node_id);
        Ok(())
    }

    pub(super) fn insert_wait_v2(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), DraftEditError> {
        if (action.id(), action.version())
            != (
                lensweft_catalog::SYSTEM_WAIT_ID,
                lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
            )
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
    }

    /// The selected destination is existing or exactly one staged JSON Local.
    /// Both paths retain the canonical document-size diagnostic and one edit.
    pub(super) fn insert_parse_json(&mut self, target: &Target, action: Action) -> Result<(), Msg> {
        if (action.id(), action.version()) != ("data.parse_json", 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Insert an existing Clipboard Read destination through the Editor's wire preflight.
    pub(super) fn insert_clipboard_read(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::CLIPBOARD_READ_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Insert the inert Clipboard Write description through the existing wire preflight.
    pub(super) fn insert_clipboard_write(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::CLIPBOARD_WRITE_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Existing declarations only; the Editor owns the persisted wire guard.
    /// Inert file transfer can only target an existing declaration.
    pub(super) fn insert_file_transfer(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if !matches!(
            (action.id(), action.version()),
            (
                crate::catalog::FILE_COPY_ID | crate::catalog::FILE_MOVE_ID,
                1
            )
        ) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Exact Request Input v2 authoring only. Never create a declaration here.
    pub(super) fn insert_request_input(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version())
            != (
                crate::catalog::SYSTEM_REQUEST_INPUT_ID,
                crate::catalog::SYSTEM_REQUEST_INPUT_VERSION,
            )
        {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Existing destination only through the canonical encoder, never the OS chooser.
    pub(super) fn insert_choose_file(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::SYSTEM_CHOOSE_FILE_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Existing destination only through the canonical encoder, never the OS chooser.
    pub(super) fn insert_choose_folder(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::SYSTEM_CHOOSE_FOLDER_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Exact File Info insertion reuses the persisted diagnostic, without any file access.
    pub(super) fn insert_file_info(&mut self, target: &Target, action: Action) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::FILE_INFO_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    pub(super) fn insert_excel_create_file(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::EXCEL_CREATE_FILE_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Existing writable DataTable only; no operand is accessed.
    pub(super) fn insert_excel_read_file(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (lensweft_editor::EXCEL_READ_FILE_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Existing writable destination only. The Editor owns the persisted wire guard.
    pub(super) fn insert_extract_json(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::EXTRACT_JSON_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Inert Extract Archive can only bind an already declared List.
    pub(super) fn insert_file_unzip(&mut self, target: &Target, action: Action) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::FILE_UNZIP_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Inert Create Folder can only target an existing declaration.
    pub(super) fn insert_file_mkdir(&mut self, target: &Target, action: Action) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::FILE_MKDIR_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Inert File List can only target an existing declaration.
    pub(super) fn insert_file_list(&mut self, target: &Target, action: Action) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::FILE_LIST_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    pub(super) fn insert_set_variable_text(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (lensweft_editor::SET_VARIABLE_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// The exact existing Record destination only, through the persisted Editor guard.
    pub(super) fn insert_system_session(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::SYSTEM_SESSION_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Existing-destination Text insertion only; do not create a Local here.
    pub(super) fn insert_existing_text_destination(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if !matches!(
            (action.id(), action.version()),
            (
                "text.replace" | "text.trim" | "text.split" | "text.sanitize_filename",
                1
            )
        ) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Exact Date Add Insert, existing destination only; use the canonical workflow encoder.
    pub(super) fn insert_date_add(&mut self, target: &Target, action: Action) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::DATE_ADD_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Initial Date Format with an existing destination. No Local is created here.
    pub(super) fn insert_date_format(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::DATE_FORMAT_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(bounded_authoring_error)
    }

    /// Existing destination only: stage Text Format through the canonical wire guard.
    pub(super) fn insert_format(&mut self, target: &Target, action: Action) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::FORMAT_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(|error| match error {
                DraftEditError::WireTooLarge => Msg::Source(
                    "This edit would exceed the workflow size limit. Remove some content and try again.",
                    "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                ),
                DraftEditError::Edit(_) => Msg::FormStale,
            })
    }

    pub(super) fn insert_regex(&mut self, target: &Target, action: Action) -> Result<(), Msg> {
        if (action.id(), action.version()) != (crate::catalog::REGEX_ID, 1) {
            return Err(Msg::FormStale);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(|error| match error {
                DraftEditError::WireTooLarge => Msg::Source(
                    "This edit would exceed the workflow size limit. Remove some content and try again.",
                    "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                ),
                DraftEditError::Edit(_) => Msg::FormStale,
            })
    }

    pub fn insert_action_with_local(
        &mut self,
        target: &Target,
        action: Action,
        variable: Variable,
    ) -> Result<(), DraftEditError> {
        self.insert_configured_with_diagnostic(&target.slot, action, Some(variable))
    }

    pub(super) fn insert_excel_session_action(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), DraftEditError> {
        if !lensweft_editor::workflow::excel_session::is_profile(action.id(), action.version()) {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
    }

    pub(super) fn insert_map_columns(
        &mut self,
        target: &Target,
        action: Action,
    ) -> Result<(), Msg> {
        if (action.id(), action.version()) != ("data.map_columns", 1) {
            return Err(Msg::BindingUnavailable);
        }
        self.insert_configured_with_diagnostic(&target.slot, action, None)
            .map_err(|error| match error {
                DraftEditError::WireTooLarge => Msg::Source(
                    "This edit would exceed the workflow size limit. Remove some content and try again.",
                    "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                ),
                DraftEditError::Edit(_) => Msg::FormStale,
            })
    }

    fn insert_configured(
        &mut self,
        slot: &InsertionSlot,
        action: Action,
        variable: Option<Variable>,
    ) -> Result<(), EditError> {
        self.insert_configured_with_diagnostic(slot, action, variable)
            .map_err(Into::into)
    }

    pub(super) fn insert_configured_with_diagnostic(
        &mut self,
        slot: &InsertionSlot,
        action: Action,
        variable: Option<Variable>,
    ) -> Result<(), DraftEditError> {
        if let Some(step) = self.changed_step.take() {
            let mut variables = std::mem::take(&mut self.new_values);
            variables.extend(variable);
            return self
                .workflow
                .dispatch_with_diagnostic(Command::ChangeAction {
                    workflow: step.workflow,
                    revision: step.revision,
                    node_id: step.node_id,
                    action,
                    variables,
                });
        }
        let prefix = if matches!(action, Action::Log { .. }) {
            "log"
        } else {
            "read"
        };
        let node_id = self.fresh_authored_id(prefix, self.document().revision());
        let slot = slot.clone();
        let mut variables = std::mem::take(&mut self.new_values);
        variables.extend(variable);
        let command = if !variables.is_empty() {
            Command::InsertActionWithLocals {
                slot,
                node_id: node_id.clone(),
                action,
                variables,
            }
        } else {
            Command::InsertAction {
                slot,
                node_id: node_id.clone(),
                action,
            }
        };
        self.workflow.dispatch_with_diagnostic(command)?;
        self.additional_steps.clear();
        self.selected = Some(node_id);
        Ok(())
    }

    pub fn add_local_variable(
        &mut self,
        workflow: Id,
        revision: u64,
        name: &str,
        ty: Scalar,
    ) -> Result<(), EditError> {
        let variable = self.local_variable(revision, name, ty);
        self.workflow.dispatch(Command::AddVariable {
            workflow,
            revision,
            variable,
        })
    }

    /// A new variable that a step fills, or one that each run asks for.
    pub(super) fn declare(
        &mut self,
        workflow: Id,
        revision: u64,
        name: &str,
        ty: Scalar,
        asked: bool,
    ) -> Result<(), DraftEditError> {
        if asked {
            return self.add_workflow_input_with_diagnostic(workflow, revision, name, ty);
        }
        self.add_local_variable(workflow, revision, name, ty)
            .map_err(DraftEditError::Edit)
    }

    // Nodes, declarations and the workflow reserve the same authored ID
    // namespace. This chooses a prospective ID; only Editor dispatch can
    // validate the current target and publish an edit.
    pub(super) fn fresh_authored_id(&self, prefix: &str, revision: u64) -> Id {
        let base = format!("{prefix}_{revision}");
        let mut candidate = id(&base);
        for suffix in 1.. {
            // The mark of a step that is gone is not for a new one.
            let free = !self.marks.contains(&candidate);
            if free && self.editor().can_allocate_declaration_id(&candidate) {
                break;
            }
            candidate = id(&format!("{base}_{suffix}"));
        }
        candidate
    }

    pub fn local_variable(&self, revision: u64, name: &str, ty: Scalar) -> Variable {
        Variable {
            id: self.fresh_authored_id("var", revision),
            name: name.trim().to_owned(),
            ty,
            scope: Scope::Local,
        }
    }

    /// One of several new values of a step: `nth` keeps their marks apart.
    pub(super) fn new_value(&self, ty: Scalar, nth: usize) -> Variable {
        let prefix = match nth {
            0 => "var".to_owned(),
            nth => format!("var{}", nth + 1),
        };
        Variable {
            id: self.fresh_authored_id(&prefix, self.document().revision()),
            ..self.local_variable(self.document().revision(), "", ty)
        }
    }

    /// Every value of the workflow and the new ones of the step that is being
    /// added.
    pub(super) fn values(&self) -> Vec<Variable> {
        [self.document().variables(), &self.new_values].concat()
    }

    /// What is added next becomes the settings of this saved step instead.
    pub(super) fn with_changed_step<T>(
        &mut self,
        step: Option<BindingTarget>,
        change: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.changed_step = step;
        let changed = change(self);
        self.changed_step = None;
        changed
    }

    /// The next step that is added makes these values, in the same edit.
    pub(super) fn with_new_values<T>(
        &mut self,
        new: Vec<Variable>,
        add: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.new_values = new;
        let added = add(self);
        self.new_values.clear();
        added
    }

    pub fn binding_target(&self) -> Option<BindingTarget> {
        Some(BindingTarget {
            workflow: self.document().id().clone(),
            revision: self.document().revision(),
            node_id: self.selected_node()?.id().clone(),
        })
    }

    pub(super) fn set_call_inputs(
        &mut self,
        target: &BindingTarget,
        inputs: BTreeMap<Id, Input>,
    ) -> Result<bool, Msg> {
        if !self.additional_steps.is_empty() || self.binding_target().as_ref() != Some(target) {
            return Err(Msg::FormStale);
        }
        let Some(Node::Call { outputs, .. }) = self.selected_node() else {
            return Err(Msg::FormStale);
        };
        self.workflow
            .dispatch_with_diagnostic(Command::SetCall {
                workflow: target.workflow.clone(),
                revision: target.revision,
                node_id: target.node_id.clone(),
                inputs,
                outputs: outputs.clone(),
            })
            .map_err(|error| match error {
                DraftEditError::Edit(
                    EditError::InvalidBinding | EditError::UnavailableBinding { .. },
                ) => Msg::BindingUnavailable,
                other => bounded_authoring_error(other),
            })?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn add_workflow_input_with_diagnostic(
        &mut self,
        workflow: Id,
        revision: u64,
        name: &str,
        ty: Scalar,
    ) -> Result<(), DraftEditError> {
        let variable_id = self.fresh_authored_id("input", revision);
        self.workflow
            .dispatch_with_diagnostic(Command::DeclareWorkflowInput {
                workflow,
                revision,
                variable: Variable {
                    id: variable_id,
                    name: name.trim().to_owned(),
                    ty,
                    scope: Scope::Input,
                },
            })
    }

    pub fn message_target(&self) -> Option<(BindingTarget, &str)> {
        let Node::Action {
            action: Action::Log { message },
            ..
        } = self.selected_node()?
        else {
            return None;
        };
        Some((self.binding_target()?, message))
    }

    pub fn set_message(
        &mut self,
        target: &BindingTarget,
        value: &str,
    ) -> Result<bool, &'static str> {
        let changed = self.set_binding(target, Binding::LogMessage(value.to_owned()))?;
        // A legacy blank can be loaded. Applying it unchanged is a model
        // no-op, but the form should stay open until repaired or cancelled.
        if !changed && value.trim().is_empty() {
            return Err(REQUIRED_MESSAGE);
        }
        Ok(changed)
    }

    pub fn set_binding(
        &mut self,
        target: &BindingTarget,
        binding: Binding,
    ) -> Result<bool, &'static str> {
        if self.selected.as_ref() != Some(&target.node_id) {
            return Err(STALE_MESSAGE_EDIT);
        }
        self.dispatch_binding(target, binding)
            .map_err(binding_edit_message)?;
        Ok(self.document().revision() != target.revision)
    }

    /// One whole-step edit with the real reason for a refusal.
    pub(super) fn set_saved_step(
        &mut self,
        target: &BindingTarget,
        binding: Binding,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target) {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(target, binding)
            .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    /// The approved lower creates the Local and rebinds the exact saved output
    /// atomically. Do not split this into a declaration followed by SetBinding.
    pub(super) fn set_saved_local_output(
        &mut self,
        target: &BindingTarget,
        entry: &crate::catalog::Entry,
        field: &lensweft_catalog::Field,
        variable: Variable,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (entry.id, entry.version))
            || !entry
                .fields()
                .any(|canonical| std::ptr::eq(canonical, field))
            || self.new_result_type(field) != Some(variable.ty)
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.workflow
            .dispatch_with_diagnostic(Command::SetBindingWithLocal {
                workflow: target.workflow.clone(),
                revision: target.revision,
                node_id: target.node_id.clone(),
                action: entry.id.into(),
                version: entry.version,
                output: field.key.into(),
                variable,
            })?;
        Ok(self.document().revision() != target.revision)
    }

    /// Report encoder capacity for the existing whole Split edit only.
    pub(super) fn set_saved_split_edit_all(
        &mut self,
        target: &BindingTarget,
        bindings: lensweft_editor::Bindings,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("text.split", 1))
        {
            return Err(Msg::FormStale);
        }
        let Action::Catalog(node) =
            Action::catalog("text.split", 1, bindings).map_err(|_| Msg::FormStale)?
        else {
            return Err(Msg::FormStale);
        };
        self.dispatch_binding(target, Binding::Catalog(node))
            .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    /// Preserve the Editor's real wire refusal, only for the existing saved
    /// Parse JSON Text literal. This does not enable a new source binding mode.
    pub(super) fn set_saved_parse_json_literal(
        &mut self,
        target: &BindingTarget,
        value: &str,
        locale: Locale,
    ) -> Result<bool, &'static str> {
        const ACTION: &str = "data.parse_json";
        use lensweft_editor::Input;

        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action: action @ Action::Catalog(step), .. })
                if (action.id(), action.version()) == (ACTION, 1)
                    && matches!(step.bindings().inputs.get("text"), Some(Input::Text(_))))
        {
            return Err(STALE_MESSAGE_EDIT);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: ACTION.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: "text".into(),
                    value: Some(Input::Text(value.into())),
                },
            },
        )
        .map_err(|error| match error {
            DraftEditError::WireTooLarge => locale.label(bounded_authoring_error(error)),
            error => binding_edit_message(error),
        })?;
        Ok(self.document().revision() != target.revision)
    }

    /// Keep the exact existing Extract Value/Path transaction diagnostic.
    /// This is not a saved output change, whole binding, or a new mode.
    pub(super) fn set_saved_extract_json_field(
        &mut self,
        target: &BindingTarget,
        binding: Binding,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (crate::catalog::EXTRACT_JSON_ID, 1))
        {
            return Err(DraftEditError::Edit(EditError::WrongWorkflow));
        }
        let Binding::Field {
            action,
            version,
            change,
        } = &binding
        else {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        };
        if (action.as_str(), *version) != (crate::catalog::EXTRACT_JSON_ID, 1)
            || !match change {
                lensweft_editor::Change::Input {
                    key,
                    value: Some(lensweft_editor::Input::Json(_)),
                } => key == "value",
                lensweft_editor::Change::Input {
                    key,
                    value: Some(lensweft_editor::Input::Text(_)),
                } => key == "path",
                _ => false,
            }
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(target, binding)?;
        Ok(self.document().revision() != target.revision)
    }

    /// Preserve the canonical Editor's refusal for existing Replace forms.
    pub(super) fn set_replace_binding(
        &mut self,
        target: &BindingTarget,
        binding: Binding,
    ) -> Result<bool, Msg> {
        self.set_replace_binding_with_diagnostic(target, binding)
            .map_err(bounded_authoring_error)
    }

    /// Keep the typed encoder refusal for the same exact Replace target.
    pub(super) fn set_replace_binding_with_diagnostic(
        &mut self,
        target: &BindingTarget,
        binding: Binding,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("text.replace", 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(target, binding)?;
        Ok(self.document().revision() != target.revision)
    }

    /// Existing exact Request Input v2 Single through the same codec and Undo transaction.
    pub(super) fn set_saved_request_input(
        &mut self,
        target: &BindingTarget,
        field: &lensweft_catalog::Field,
        change: lensweft_editor::Change,
    ) -> Result<bool, Msg> {
        use crate::catalog::{SYSTEM_REQUEST_INPUT_ID, SYSTEM_REQUEST_INPUT_VERSION};
        use lensweft_editor::{Change, Input};
        let [schema, timeout, values] =
            crate::catalog::request_input_v2_fields().ok_or(Msg::FormStale)?;
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (SYSTEM_REQUEST_INPUT_ID, SYSTEM_REQUEST_INPUT_VERSION))
        {
            return Err(Msg::FormStale);
        }
        let exact = match &change {
            Change::Input {
                key,
                value: Some(Input::Json(_)),
            } => std::ptr::eq(field, schema) && key == schema.key,
            Change::Input {
                key,
                value: Some(Input::Duration(duration)),
            } => {
                std::ptr::eq(field, timeout)
                    && key == timeout.key
                    && duration.request_input_timeout().is_some()
            }
            Change::Output {
                key,
                value: Some(_),
            } => std::ptr::eq(field, values) && key == values.key,
            _ => false,
        };
        if !exact {
            return Err(Msg::BindingUnavailable);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: SYSTEM_REQUEST_INPUT_ID.into(),
                version: SYSTEM_REQUEST_INPUT_VERSION,
                change,
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    fn dispatch_binding(
        &mut self,
        target: &BindingTarget,
        binding: Binding,
    ) -> Result<(), DraftEditError> {
        self.workflow.dispatch_with_diagnostic(Command::SetBinding {
            workflow: target.workflow.clone(),
            revision: target.revision,
            node_id: target.node_id.clone(),
            binding,
        })
    }

    /// Preserve the typed wire refusal for the existing Split v1 Parts destination.
    pub(super) fn set_saved_split_parts(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("text.split", 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "text.split".into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "parts".into(),
                    value: Some(destination),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_rename_binding(
        &mut self,
        target: &BindingTarget,
        change: lensweft_editor::Change,
    ) -> Result<bool, Msg> {
        let id = lensweft_catalog::FILE_RENAME_ID;
        let version = lensweft_catalog::FILE_RENAME_AUTHORING_VERSION;
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (id, version))
        {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: id.into(),
                version,
                change,
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    /// Preserve the real wire refusal on the two admitted Read Text v1 Single routes.
    pub(super) fn set_saved_read_text_binding(
        &mut self,
        target: &BindingTarget,
        change: lensweft_editor::Change,
    ) -> Result<bool, DraftEditError> {
        use lensweft_editor::{Change, Input};
        let exact_field = match &change {
            Change::Input {
                key,
                value: None | Some(Input::Text(_) | Input::Variable(_)),
            } => key == "encoding",
            Change::Output {
                key,
                value: Some(_),
            } => key == "text",
            _ => false,
        };
        if !exact_field
            || self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("file.read_text", 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "file.read_text".into(),
                version: 1,
                change,
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    /// Keep typed persisted diagnostics for the two existing saved FilePath Singles.
    pub(super) fn set_saved_legacy_file_path(
        &mut self,
        target: &BindingTarget,
        path: lensweft_editor::Input,
    ) -> Result<bool, DraftEditError> {
        if !matches!(
            &path,
            lensweft_editor::Input::FilePath(_) | lensweft_editor::Input::Variable(_)
        ) || self.binding_target().as_ref() != Some(target)
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        let Some(Node::Action { action, .. }) = self.selected_node() else {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        };
        let action = match (action.id(), action.version()) {
            ("file.exists", 1) => "file.exists",
            ("file.checksum", 1) => "file.checksum",
            _ => return Err(DraftEditError::Edit(EditError::InvalidBinding)),
        };
        self.dispatch_binding(
            target,
            Binding::Field {
                action: action.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: "path".into(),
                    value: Some(path),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    /// Retain the typed persisted diagnostic for the existing saved Trim Text output.
    pub(super) fn set_saved_trim_destination(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("text.trim", 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "text.trim".into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "text".into(),
                    value: Some(destination),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    /// Preserve the existing encoder refusal for the saved Sanitize output only.
    pub(super) fn set_saved_sanitize_name(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, DraftEditError> {
        const ACTION: &str = "text.sanitize_filename";
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action: action @ Action::Catalog(_), .. })
                if (action.id(), action.version()) == (ACTION, 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: ACTION.into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "name".into(),
                    value: Some(destination),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    /// Preserve the Editor's wire refusal for these exact saved file result Singles.
    pub(super) fn set_saved_file_result(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target) {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        let Some(Node::Action { action, .. }) = self.selected_node() else {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        };
        let (action, key) = match (action.id(), action.version()) {
            ("file.checksum", 1) => ("file.checksum", "sha256"),
            ("file.exists", 1) => ("file.exists", "exists"),
            _ => return Err(DraftEditError::Edit(EditError::InvalidBinding)),
        };
        self.dispatch_binding(
            target,
            Binding::Field {
                action: action.into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: key.into(),
                    value: Some(destination),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    /// Keep the canonical draft wire diagnostic for the saved CSV Read Singles.
    pub(super) fn set_saved_csv_read_capacity_binding(
        &mut self,
        target: &BindingTarget,
        change: lensweft_editor::Change,
    ) -> Result<bool, DraftEditError> {
        use lensweft_editor::{Change, Input};
        let exact_field = match &change {
            Change::Input {
                key,
                value: Some(Input::FilePath(_) | Input::Variable(_)),
            } if key == "path" => true,
            Change::Input {
                key,
                value: None | Some(Input::Text(_) | Input::Variable(_)),
            } => matches!(key.as_str(), "delimiter" | "encoding"),
            Change::Output {
                key,
                value: Some(_),
            } => key == "table",
            _ => false,
        };
        if !exact_field
            || self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("csv.read", 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "csv.read".into(),
                version: 1,
                change,
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_date_parse_input(
        &mut self,
        target: &BindingTarget,
        kind: crate::saved_date_parse::SavedDateParseInput,
        value: lensweft_editor::Input,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target) {
            return Err(Msg::FormStale);
        }
        let valid = if matches!(
            kind,
            crate::saved_date_parse::SavedDateParseInput::DateFormatValue
        ) {
            matches!(value, lensweft_editor::Input::Date(_))
        } else {
            matches!(
                value,
                lensweft_editor::Input::Text(_) | lensweft_editor::Input::Variable(_)
            )
        };
        if !valid {
            return Err(Msg::BindingUnavailable);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: kind.action_id().into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: kind.key().into(),
                    value: Some(value),
                },
            },
        )
        .map_err(|error| match error {
            DraftEditError::WireTooLarge => SAVED_DATE_WIRE_TOO_LARGE,
            DraftEditError::Edit(EditError::WrongWorkflow | EditError::StaleRevision { .. }) => {
                Msg::FormStale
            }
            DraftEditError::Edit(_) => Msg::BindingUnavailable,
        })?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_date_parse_destination(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target) {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "date.parse".into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "date".into(),
                    value: Some(destination),
                },
            },
        )
        .map_err(|error| match error {
            DraftEditError::WireTooLarge => SAVED_DATE_WIRE_TOO_LARGE,
            DraftEditError::Edit(EditError::WrongWorkflow | EditError::StaleRevision { .. }) => {
                Msg::FormStale
            }
            DraftEditError::Edit(_) => Msg::BindingUnavailable,
        })?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_regex_input(
        &mut self,
        target: &BindingTarget,
        key: &'static str,
        value: lensweft_editor::Input,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (crate::catalog::REGEX_ID, 1))
            || !matches!(key, "text" | "pattern")
            || !matches!(
                value,
                lensweft_editor::Input::Text(_) | lensweft_editor::Input::Variable(_)
            )
        {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: crate::catalog::REGEX_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: key.into(),
                    value: Some(value),
                },
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_regex_destination(
        &mut self,
        target: &BindingTarget,
        id: Id,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (crate::catalog::REGEX_ID, 1))
        {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: crate::catalog::REGEX_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "matches".into(),
                    value: Some(id),
                },
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_format_template(
        &mut self,
        target: &BindingTarget,
        value: lensweft_editor::Input,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (crate::catalog::FORMAT_ID, 1))
            || !matches!(
                value,
                lensweft_editor::Input::Text(_) | lensweft_editor::Input::Variable(_)
            )
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: crate::catalog::FORMAT_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: "template".into(),
                    value: Some(value),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_format_values(
        &mut self,
        target: &BindingTarget,
        id: Id,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (crate::catalog::FORMAT_ID, 1))
        {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: crate::catalog::FORMAT_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: "values".into(),
                    value: Some(lensweft_editor::Input::Variable(id)),
                },
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_format_destination(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (crate::catalog::FORMAT_ID, 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: crate::catalog::FORMAT_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "text".into(),
                    value: Some(destination),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_set_variable_text_literal(
        &mut self,
        target: &BindingTarget,
        value: String,
    ) -> Result<bool, DraftEditError> {
        const ACTION: &str = lensweft_editor::SET_VARIABLE_ID;
        let [field, _] = lensweft_editor::set_variable_text_fields()
            .ok_or(DraftEditError::Edit(EditError::InvalidBinding))?;
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (ACTION, 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: ACTION.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: field.key.into(),
                    value: Some(lensweft_editor::Input::Text(value)),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_set_variable_text_destination(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, Msg> {
        const ACTION: &str = lensweft_editor::SET_VARIABLE_ID;
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (ACTION, 1))
        {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: ACTION.into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "value".into(),
                    value: Some(destination),
                },
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_extract_json_destination(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("data.extract_json", 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "data.extract_json".into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "value".into(),
                    value: Some(destination),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    /// Rebind only the exact already-referenced Parse JSON v1 Text input.
    pub(super) fn set_saved_parse_json_source(
        &mut self,
        target: &BindingTarget,
        source: Id,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action: action @ Action::Catalog(step), .. })
                if (action.id(), action.version()) == ("data.parse_json", 1)
                    && matches!(step.bindings().inputs.get("text"), Some(lensweft_editor::Input::Variable(_))))
        {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "data.parse_json".into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: "text".into(),
                    value: Some(lensweft_editor::Input::Variable(source)),
                },
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_parse_json_destination(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("data.parse_json", 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "data.parse_json".into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "value".into(),
                    value: Some(destination),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_excel_read_binding(
        &mut self,
        target: &BindingTarget,
        change: lensweft_editor::Change,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (lensweft_editor::EXCEL_READ_FILE_ID, 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: lensweft_editor::EXCEL_READ_FILE_ID.into(),
                version: 1,
                change,
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_map_columns_destination(
        &mut self,
        target: &BindingTarget,
        destination: Id,
    ) -> Result<bool, Msg> {
        self.set_saved_map_columns_binding(
            target,
            lensweft_editor::Change::Output {
                key: "table".into(),
                value: Some(destination),
            },
        )
    }

    pub(super) fn set_saved_map_columns_source(
        &mut self,
        target: &BindingTarget,
        source: Id,
    ) -> Result<bool, Msg> {
        self.set_saved_map_columns_binding(
            target,
            lensweft_editor::Change::Input {
                key: "table".into(),
                value: Some(lensweft_editor::Input::Variable(source)),
            },
        )
    }

    pub(super) fn set_saved_map_columns_mapping(
        &mut self,
        target: &BindingTarget,
        mapping: Id,
    ) -> Result<bool, Msg> {
        self.set_saved_map_columns_binding(
            target,
            lensweft_editor::Change::Input {
                key: "mapping".into(),
                value: Some(lensweft_editor::Input::Variable(mapping)),
            },
        )
    }

    fn set_saved_map_columns_binding(
        &mut self,
        target: &BindingTarget,
        change: lensweft_editor::Change,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target) {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "data.map_columns".into(),
                version: 1,
                change,
            },
        )
        .map_err(|error| match error {
            DraftEditError::WireTooLarge => Msg::Source(
                "The edit exceeds the saved workflow size limit.",
                "Thay đổi vượt quá giới hạn dung lượng quy trình đã lưu.",
            ),
            DraftEditError::Edit(EditError::WrongWorkflow | EditError::StaleRevision { .. }) => {
                Msg::FormStale
            }
            DraftEditError::Edit(_) => Msg::BindingUnavailable,
        })?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_list_input(
        &mut self,
        target: &BindingTarget,
        change: lensweft_editor::Change,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("file.list", 1))
            || !matches!(&change, lensweft_editor::Change::Input { key, value }
                if (key == "pattern" && matches!(value, None | Some(lensweft_editor::Input::Text(_) | lensweft_editor::Input::Variable(_))))
                   || (key == "folder" && matches!(value, Some(lensweft_editor::Input::FolderPath(_) | lensweft_editor::Input::Variable(_)))))
        {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "file.list".into(),
                version: 1,
                change,
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_transfer_input(
        &mut self,
        target: &BindingTarget,
        id: &str,
        version: u32,
        change: lensweft_editor::Change,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!((id, version), ("file.copy" | "file.move", 1))
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (id, version))
            || !matches!(&change, lensweft_editor::Change::Input { key, value: Some(lensweft_editor::Input::FilePath(_) | lensweft_editor::Input::Variable(_)) }
                if key == "source" || key == "destination")
        {
            return Err(Msg::FormStale);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: id.into(),
                version,
                change,
            },
        )
        .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_write_text_all(
        &mut self,
        target: &BindingTarget,
        candidate: Action,
    ) -> Result<bool, Msg> {
        if self.binding_target().as_ref() != Some(target)
            || (candidate.id(), candidate.version()) != (lensweft_editor::FILE_WRITE_TEXT_ID, 1)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (lensweft_editor::FILE_WRITE_TEXT_ID, 1))
        {
            return Err(Msg::FormStale);
        }
        let Action::Catalog(node) = candidate else {
            return Err(Msg::FormStale);
        };
        self.dispatch_binding(target, Binding::Catalog(node))
            .map_err(bounded_authoring_error)?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_write_text_operand(
        &mut self,
        target: &BindingTarget,
        value: lensweft_editor::Input,
    ) -> Result<bool, DraftEditError> {
        let [_, text, _, _, _] = lensweft_editor::file_write_text_authoring_fields()
            .ok_or(DraftEditError::Edit(EditError::InvalidBinding))?;
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (lensweft_editor::FILE_WRITE_TEXT_ID, 1))
            || !matches!(
                value,
                lensweft_editor::Input::Text(_) | lensweft_editor::Input::Variable(_)
            )
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: lensweft_editor::FILE_WRITE_TEXT_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: text.key.into(),
                    value: Some(value),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_write_text_output(
        &mut self,
        target: &BindingTarget,
        id: Id,
    ) -> Result<bool, DraftEditError> {
        let [_, _, _, _, output] = lensweft_editor::file_write_text_authoring_fields()
            .ok_or(DraftEditError::Edit(EditError::InvalidBinding))?;
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (lensweft_editor::FILE_WRITE_TEXT_ID, 1))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: lensweft_editor::FILE_WRITE_TEXT_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: output.key.into(),
                    value: Some(id),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_write_text_encoding(
        &mut self,
        target: &BindingTarget,
        value: Option<lensweft_editor::Input>,
    ) -> Result<bool, DraftEditError> {
        use lensweft_editor::Input;
        let [_, _, _, encoding, _] = lensweft_editor::file_write_text_authoring_fields()
            .ok_or(DraftEditError::Edit(EditError::InvalidBinding))?;
        if self.binding_target().as_ref() != Some(target)
            || (value.is_some()
                && !matches!(&value, Some(Input::Text(text))
                if text == lensweft_catalog::FILE_WRITE_TEXT_UTF8))
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        let Some(Node::Action {
            action: action @ Action::Catalog(step),
            ..
        }) = self.selected_node()
        else {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        };
        if (action.id(), action.version()) != (lensweft_editor::FILE_WRITE_TEXT_ID, 1) {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        if step.bindings().inputs.get(encoding.key) == value.as_ref() {
            return Ok(false);
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: lensweft_editor::FILE_WRITE_TEXT_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: encoding.key.into(),
                    value,
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_write_text_path(
        &mut self,
        target: &BindingTarget,
        value: lensweft_editor::Input,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(self.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == (lensweft_editor::FILE_WRITE_TEXT_ID, 1))
            || !matches!(
                value,
                lensweft_editor::Input::FilePath(_) | lensweft_editor::Input::Variable(_)
            )
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: lensweft_editor::FILE_WRITE_TEXT_ID.into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: "path".into(),
                    value: Some(value),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_info_path(
        &mut self,
        target: &BindingTarget,
        value: lensweft_editor::Input,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target)
            || !matches!(
                value,
                lensweft_editor::Input::FilePath(_) | lensweft_editor::Input::Variable(_)
            )
        {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "file.info".into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: "path".into(),
                    value: Some(value),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub(super) fn set_saved_file_info_record(
        &mut self,
        target: &BindingTarget,
        record: Id,
    ) -> Result<bool, DraftEditError> {
        if self.binding_target().as_ref() != Some(target) {
            return Err(DraftEditError::Edit(EditError::InvalidBinding));
        }
        self.dispatch_binding(
            target,
            Binding::Field {
                action: "file.info".into(),
                version: 1,
                change: lensweft_editor::Change::Output {
                    key: "info".into(),
                    value: Some(record),
                },
            },
        )?;
        Ok(self.document().revision() != target.revision)
    }

    pub fn action_target(&self) -> Option<ActionTarget> {
        self.action_target_for(self.selected.as_ref()?)
    }

    pub fn action_target_for(&self, node_id: &Id) -> Option<ActionTarget> {
        let (sequence, i) = self.root().locate(node_id)?;
        let nodes = sequence.nodes;
        if !Self::supports_step_edits(&nodes[i]) {
            return None;
        }
        let previous = i.checked_sub(1);
        let next = nodes.get(i + 1);
        Some(ActionTarget {
            node_id: node_id.clone(),
            after: sequence.target(i + 1).slot,
            // Both gaps are in the original sequence, before removing the source.
            earlier: previous.map(|j| sequence.target(j).slot),
            later: next.map(|_| sequence.target(i + 2).slot),
            survivor: next
                .or_else(|| previous.map(|j| &nodes[j]))
                .map(|node| node.id().clone())
                .or_else(|| sequence.scope.last().map(|step| step.parent.clone())),
        })
    }

    fn check_action(&self, target: &ActionTarget) -> Result<(), DraftEditError> {
        if self.action_target().as_ref() != Some(target) {
            return Err(DraftEditError::Edit(EditError::InvalidAnchors));
        }
        Ok(())
    }

    /// Why an edit would be refused. Nothing was tried yet, so nothing is told
    /// of what stayed as it was.
    pub(super) fn refusal_before(&self, error: DraftEditError, locale: Locale) -> String {
        let words = self.step_edit_message(error, locale);
        [UNCHANGED, UNCHANGED_VI]
            .iter()
            .find_map(|end| words.strip_suffix(end))
            .unwrap_or(&words)
            .to_owned()
    }

    pub(super) fn step_edit_message(&self, error: DraftEditError, locale: Locale) -> String {
        let (node, variable) = match error {
            DraftEditError::Edit(EditError::UnavailableBinding { node, variable }) => {
                (node, variable)
            }
            DraftEditError::WireTooLarge => {
                return locale
                    .label(Msg::Source(
                        "The edit exceeds the saved workflow size limit.",
                        "Thay đổi vượt quá giới hạn dung lượng quy trình đã lưu.",
                    ))
                    .to_owned();
            }
            DraftEditError::Edit(
                EditError::StaleRevision { .. }
                | EditError::InvalidScope
                | EditError::InvalidAnchors,
            ) => {
                return locale
                    .label(Msg::Source(
                        "That place in the workflow has changed. Choose a + again.",
                        "Vị trí đó trong quy trình đã thay đổi. Hãy chọn lại dấu +.",
                    ))
                    .to_owned();
            }
            _ => {
                return locale
                    .label(Msg::Source(
                        "This step could not be edited. Draft unchanged.",
                        "Không thể chỉnh sửa bước này. Bản nháp không thay đổi.",
                    ))
                    .to_owned();
            }
        };
        let variable = self.variable_name(&variable).unwrap_or(variable.as_str());
        let consumer = find_node(self.document().body(), &node)
            .map(|node| self.localized_title(node, locale))
            .unwrap_or(node.as_str());
        if locale == Locale::Vi {
            format!("Bước «{consumer}» cần «{variable}» từ một bước ở trước nó.{UNCHANGED_VI}")
        } else {
            format!("“{consumer}” needs “{variable}” from a step before it.{UNCHANGED}")
        }
    }

    /// Whether the step with this ID is a loop rather than an If or an action.
    pub(super) fn is_loop(&self, id: &Id) -> bool {
        matches!(
            find_node(self.document().body(), id),
            Some(Node::ForEach { .. })
        )
    }

    pub(super) fn supports_step_edits(node: &Node) -> bool {
        matches!(
            node,
            Node::Action { .. }
                | Node::ForEach { .. }
                | Node::IfV2 { .. }
                | Node::Try { .. }
                | Node::Call { .. }
        )
    }

    fn container_copy(&self, target: &ActionTarget) -> Option<(Id, Command)> {
        fn collect<'a>(node: &'a Node, nodes: &mut Vec<&'a Id>) {
            nodes.push(node.id());
            for child in node.arms().flat_map(|(_, nodes)| nodes) {
                collect(child, nodes);
            }
        }

        let source = self.selected_node()?;
        if let Node::Call {
            subflow,
            inputs,
            outputs,
            ..
        } = source
        {
            let copy = self.fresh_authored_id("call", target.after.revision);
            let command = Command::InsertCall {
                slot: target.after.clone(),
                node_id: copy.clone(),
                subflow: subflow.clone(),
                inputs: inputs.clone(),
                outputs: outputs.clone(),
            };
            return Some((copy, command));
        }
        let declarations = self.editor().container_copy_declarations(source.id())?;
        let mut ids = Vec::new();
        collect(source, &mut ids);
        let revision = target.after.revision;
        let nodes: Vec<_> = ids
            .into_iter()
            .enumerate()
            .map(|(n, old)| {
                let fresh = self.fresh_authored_id(&format!("copy{n}"), revision);
                (old.clone(), fresh)
            })
            .collect();
        let mut names = Vec::new();
        let locals = declarations
            .into_iter()
            .enumerate()
            .map(|(n, source)| {
                let name = self.free_name(&source.name, &names);
                names.push(name.clone());
                let local = Variable {
                    id: self.fresh_authored_id(&format!("item{n}"), revision),
                    name,
                    ..source.clone()
                };
                (source.id.clone(), local)
            })
            .collect();
        let copy = nodes[0].1.clone();
        let slot = target.after.clone();
        let node_id = target.node_id.clone();
        let command = match source {
            Node::ForEach { .. } => Command::DuplicateForEach {
                slot,
                node_id,
                nodes,
                items: locals,
            },
            Node::Try { .. } => Command::DuplicateTry {
                slot,
                node_id,
                nodes,
                items: locals,
            },
            Node::IfV2 { .. } => Command::DuplicateIfV2 {
                slot,
                node_id,
                nodes,
                locals,
            },
            _ => return None,
        };
        Some((copy, command))
    }

    /// `name` itself, or the first free "name 2", "name 3" and so on. An
    /// imported name can have outer spaces, which a new name must not have.
    pub(super) fn free_name(&self, name: &str, taken: &[String]) -> String {
        let name = name.trim();
        let used = |candidate: &str| {
            let folded = candidate.to_lowercase();
            self.document()
                .variables()
                .iter()
                .map(|v| v.name.trim())
                .chain(taken.iter().map(String::as_str))
                .any(|other| other.to_lowercase() == folded)
        };
        let stem = name
            .rsplit_once(' ')
            .filter(|(_, n)| matches!(n.len(), 1..=2) && n.bytes().all(|b| b.is_ascii_digit()))
            .map_or(name, |(stem, _)| stem);
        if !used(name) {
            return name.to_owned();
        }
        (2..)
            .map(|n| format!("{stem} {n}"))
            .find(|candidate| !used(candidate))
            .expect("an unused name")
    }

    /// Name of the variable with this ID, for a caption.
    pub(super) fn variable_name(&self, id: &Id) -> Option<&str> {
        self.document()
            .variables()
            .iter()
            .find(|v| &v.id == id)
            .map(|v| v.name.as_str())
    }

    pub fn move_action(
        &mut self,
        target: &ActionTarget,
        slot: &InsertionSlot,
    ) -> Result<(), DraftEditError> {
        self.check_action(target)?;
        let (node_id, slot) = (target.node_id.clone(), slot.clone());
        let command = match self.selected_node() {
            _ if target.after.scope != slot.scope => Command::MoveSteps {
                slot,
                nodes: vec![node_id],
            },
            Some(Node::ForEach { .. }) => Command::MoveForEach { slot, node_id },
            Some(Node::IfV2 { .. }) => Command::MoveIfV2 { slot, node_id },
            Some(Node::Try { .. }) => Command::MoveTry { slot, node_id },
            _ => Command::MoveAction { slot, node_id },
        };
        self.workflow.dispatch_step_edit(command)
    }

    /// Copy one authored step after itself in the same scope. Containers
    /// supply new IDs for their descendants and private declarations.
    pub fn duplicate_action(&mut self, target: &ActionTarget) -> Result<(), DraftEditError> {
        self.check_action(target)?;
        let container_copy = self.container_copy(target);
        let action = match self.selected_node() {
            Some(Node::Action { action, .. }) => Some(action.clone()),
            Some(Node::Call { .. }) => None,
            _ if container_copy.is_some() => None,
            _ => return Err(DraftEditError::Edit(EditError::InvalidAnchors)),
        };
        // Only preserve the source when it was the single action in a branch.
        // Do not choose among siblings, an enclosing condition, or root nodes.
        let sole_branch_source = !target.after.scope.is_empty()
            && self
                .root()
                .locate(&target.node_id)
                .is_some_and(|(sequence, _)| sequence.nodes.len() == 1);
        let before = self.editor().history_state();
        if let Some(action) = action {
            self.insert_configured(&target.after, action, None)
                .map_err(DraftEditError::Edit)?;
        } else if let Some((copy, command)) = container_copy {
            self.workflow.dispatch_step_edit(command)?;
            self.additional_steps.clear();
            self.selected = Some(copy);
        }
        if sole_branch_source && let Some(copy) = self.selected.clone() {
            self.duplicate_undo_focus.push(DuplicateUndoFocus {
                before,
                after: self.editor().history_state(),
                source: target.node_id.clone(),
                copy,
                scope: target.after.scope.clone(),
            });
        }
        Ok(())
    }

    pub fn delete_action(&mut self, target: &ActionTarget) -> Result<(), DraftEditError> {
        self.check_action(target)?;
        let (workflow, revision) = (target.after.workflow.clone(), target.after.revision);
        let (scope, node_id) = (target.after.scope.clone(), target.node_id.clone());
        let command = match self.selected_node() {
            Some(Node::ForEach { .. }) => Command::DeleteForEach {
                workflow,
                revision,
                scope,
                node_id,
            },
            Some(Node::Try { .. }) => Command::DeleteTry {
                workflow,
                revision,
                scope,
                node_id,
            },
            Some(Node::IfV2 { .. }) => Command::DeleteIfV2 {
                workflow,
                revision,
                scope,
                node_id,
            },
            _ => Command::DeleteAction {
                workflow,
                revision,
                scope,
                node_id,
            },
        };
        self.workflow.dispatch_step_edit(command)?;
        // A container takes its descendants with it, selected steps included.
        let body = self.workflow.editor().document().body();
        self.additional_steps
            .retain(|id| find_node(body, id).is_some());
        self.selected = self
            .take_additional_step()
            .or_else(|| target.survivor.clone());
        Ok(())
    }

    pub(super) fn can_redo_if_edit(&self) -> bool {
        self.workflow.can_redo()
    }

    pub(super) fn redo_if_edit(&mut self) -> Result<(), DraftEditError> {
        let survivor = self.action_target().and_then(|target| target.survivor);
        self.workflow.redo()?;
        let body = self.workflow.editor().document().body();
        self.additional_steps
            .retain(|id| find_node(body, id).is_some());
        if self.selected_node().is_none() {
            self.selected = self.take_additional_step().or(survivor);
        }
        Ok(())
    }

    pub(crate) fn take_additional_step(&mut self) -> Option<Id> {
        let id = self
            .additional_steps
            .iter()
            .min_by_key(|id| id.as_str())
            .cloned()?;
        self.additional_steps.take(&id)
    }

    pub fn undo(&mut self) -> Result<(), &'static str> {
        let before_undo = self.editor().history_state();
        self.workflow
            .dispatch(Command::Undo)
            .map_err(edit_message)?;
        let duplicate = if self
            .duplicate_undo_focus
            .last()
            .is_some_and(|entry| entry.after == before_undo)
        {
            self.duplicate_undo_focus.pop()
        } else {
            None
        };
        let body = self.workflow.editor().document().body();
        self.additional_steps
            .retain(|id| find_node(body, id).is_some());
        if self.selected_node().is_none() {
            self.selected = self.take_additional_step().or_else(|| {
                duplicate
                    .filter(|entry| {
                        self.selected.as_ref() == Some(&entry.copy)
                            && self.editor().history_state() == entry.before
                            && self
                                .root()
                                .locate(&entry.source)
                                .is_some_and(|(sequence, _)| {
                                    sequence.scope == entry.scope && sequence.nodes.len() == 1
                                })
                    })
                    .map(|entry| entry.source)
            });
        }
        Ok(())
    }

    pub fn selected_node(&self) -> Option<&Node> {
        self.node(self.selected.as_ref()?)
    }

    /// The type of a new value that this result of the selected step can go to.
    pub(super) fn new_result_type(&self, field: &lensweft_catalog::Field) -> Option<Scalar> {
        // An input can have the same key as the result.
        if field.role != lensweft_catalog::Role::Output {
            return None;
        }
        match self.selected_node()? {
            Node::Action { action, .. } => action.new_result_type(field.key),
            _ => None,
        }
    }

    pub fn node(&self, id: &Id) -> Option<&Node> {
        let document = self.document();
        let mut index = self.node_index.borrow_mut();
        if index
            .as_ref()
            .is_none_or(|i| i.revision != document.revision())
        {
            *index = Some(NodeIndex::build(document));
        }
        let location = index.as_ref()?.locations.get(id)?;
        let mut body = document.body();
        for &(at, branch) in location.parent.iter() {
            body = body.get(at)?.branch(branch)?;
        }
        body.get(location.offset).filter(|node| node.id() == id)
    }

    /// The first or last gap in the node's own sequence, before any removal.
    /// Do not fall back to the root if a focused node disappeared.
    pub fn sequence_edge(&self, anchor: &Id, at_end: bool) -> Option<InsertionSlot> {
        let (sequence, _) = self.root().locate(anchor)?;
        let gap = if at_end { sequence.nodes.len() } else { 0 };
        Some(sequence.target(gap).slot)
    }

    /// The place of the chosen step, with what the steps before it made.
    pub(super) fn target_of_selection(&self) -> Option<Target> {
        let (sequence, index) = self.root().locate(self.selected.as_ref()?)?;
        Some(sequence.target(index))
    }

    pub fn target_after_selection(&self) -> Target {
        let root = self.root();
        // After a folded block, not after its first step inside it.
        let block = { self.selected.as_ref() }.and_then(|id| self.folded_block_of(id));
        let last = block.as_ref().and_then(|block| block.steps.last());
        last.or(self.selected.as_ref())
            .and_then(|selected| {
                self.root()
                    .locate(selected)
                    .map(|(seq, i)| seq.target(i + 1))
            })
            .unwrap_or_else(|| root.target(root.nodes.len()))
    }

    pub fn drop_target(&self, target: Target, started_at: u64) -> Result<Target, Msg> {
        if started_at != self.document().revision() || started_at != target.slot.revision {
            return Err(Msg::Source(
                "That spot changed. Drag the step again.",
                "Vị trí đó đã đổi. Hãy kéo lại bước.",
            ));
        }
        Ok(target)
    }
}

fn id(value: &str) -> Id {
    Id::new(value).expect("valid Studio node ID")
}

pub(super) fn bounded_authoring_error(error: DraftEditError) -> Msg {
    match error {
        DraftEditError::WireTooLarge => Msg::Source(
            "This edit would exceed the workflow size limit. Remove some content and try again.",
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        ),
        DraftEditError::Edit(EditError::ExcelSession(issue)) => {
            use lensweft_editor::workflow::excel_session_lifecycle::ExcelSessionIssue;
            match issue {
                ExcelSessionIssue::MissingPriorCreate { .. } => Msg::Source(
                    "Select a workbook session created earlier in this workflow.",
                    "Chọn phiên sổ làm việc đã được tạo trước đó trong quy trình này.",
                ),
                ExcelSessionIssue::UseAfterClose { .. }
                | ExcelSessionIssue::DuplicateClose { .. } => Msg::Source(
                    "This workbook session is already closed. Choose one that is still open.",
                    "Phiên sổ làm việc này đã đóng. Hãy chọn một phiên còn mở.",
                ),
                ExcelSessionIssue::DuplicateCreate { .. } => Msg::Source(
                    "Create a new local workbook session. This one already has a Create step.",
                    "Tạo phiên sổ làm việc cục bộ mới. Phiên này đã có bước Tạo.",
                ),
                ExcelSessionIssue::NestedStep { .. } => Msg::Source(
                    "Keep symbolic Excel steps in the main workflow sequence.",
                    "Đặt các bước Excel tượng trưng trong luồng chính của quy trình.",
                ),
                _ => Msg::Source(
                    "Review the Excel step’s required fields and local session.",
                    "Kiểm tra các trường bắt buộc và phiên cục bộ của bước Excel.",
                ),
            }
        }
        DraftEditError::Edit(EditError::TextLimit { .. }) => {
            Msg::Source("This text is too long.", "Đoạn chữ này quá dài.")
        }
        DraftEditError::Edit(_) => Msg::FormStale,
    }
}

fn binding_edit_message(error: DraftEditError) -> &'static str {
    match EditError::from(error) {
        EditError::InvalidBinding => REQUIRED_MESSAGE,
        EditError::WrongWorkflow | EditError::StaleRevision { .. } => STALE_MESSAGE_EDIT,
        error => edit_message(error),
    }
}

fn edit_message(error: EditError) -> &'static str {
    match error {
        EditError::StaleRevision { .. } | EditError::InvalidScope | EditError::InvalidAnchors => {
            "That place in the workflow has changed. Choose a + again."
        }
        EditError::NothingToUndo => "There are no edits to undo.",
        _ => "The editor rejected this action. The draft was kept as-is.",
    }
}

fn find_node<'a>(nodes: &'a [Node], id: &Id) -> Option<&'a Node> {
    for node in nodes {
        if node.id() == id {
            return Some(node);
        }
        if let Some(found) = node.arms().find_map(|(_, nodes)| find_node(nodes, id)) {
            return Some(found);
        }
    }
    None
}

/// What a call runs, for its card and its properties.
/// How many steps the subflow has that this one runs.
pub(crate) fn called_steps(draft: &Draft, node: &Node) -> usize {
    fn steps(nodes: &[Node]) -> usize {
        let inside = nodes.iter().flat_map(Node::arms);
        nodes.len() + inside.map(|(_, nodes)| steps(nodes)).sum::<usize>()
    }
    let subflow = draft.called(node);
    subflow.map_or(0, |subflow| steps(subflow.document.body()))
}

pub(crate) fn call_words(draft: &Draft, node: &Node, locale: Locale) -> String {
    match (locale, called_steps(draft, node)) {
        (Locale::En, 1) => "Subflow · 1 step".into(),
        (Locale::En, count) => format!("Subflow · {count} steps"),
        (Locale::Vi, count) => format!("Quy trình con · {count} bước"),
    }
}

pub fn node_detail(node: &Node) -> &str {
    match node {
        Node::Action {
            action: Action::Log { message },
            ..
        } => message,
        Node::Action {
            action: action @ Action::Catalog(_),
            ..
        } => action.id(),
        Node::If {
            condition: true, ..
        } => "Condition · True",
        Node::ForEach { .. } => "control.for_each",
        Node::Try { .. } => "control.try",
        Node::Control { kind, .. } => kind.catalog_id(),
        Node::Call { .. } => "control.call",
        Node::If { .. } => "Condition · False",
        Node::IfV2 {
            condition: lensweft_editor::IfV2Condition::Literal(true),
            ..
        } => "Condition · True",
        Node::IfV2 {
            condition: lensweft_editor::IfV2Condition::Literal(false),
            ..
        } => "Condition · False",
        Node::IfV2 {
            condition: lensweft_editor::IfV2Condition::Variable(_),
            ..
        } => "Condition · Boolean data item",
        Node::IfV2 {
            condition: lensweft_editor::IfV2Condition::Rules(_),
            ..
        } => "Condition · Rules",
    }
}

pub(crate) const TRY_ARM: Msg = Msg::Source("Try", "Thử");
pub(crate) const CATCH_ARM: Msg = Msg::Source("If it fails", "Nếu bị lỗi");

/// How often a Try runs its steps, in words.
pub(super) fn retry_words(retry: lensweft_editor::Retry, locale: Locale) -> String {
    let (attempts, wait) = (retry.attempts(), retry.wait_seconds());
    match (locale, attempts, wait) {
        (Locale::En, 1, _) => "Once".to_owned(),
        (Locale::Vi, 1, _) => "Một lần".to_owned(),
        (Locale::En, _, 0) => format!("Up to {attempts} times"),
        (Locale::Vi, _, 0) => format!("Tối đa {attempts} lần"),
        (Locale::En, ..) => format!("Up to {attempts} times, {wait} s apart"),
        (Locale::Vi, ..) => format!("Tối đa {attempts} lần, cách nhau {wait} giây"),
    }
}

pub struct Sequence<'a> {
    draft: &'a Draft,
    pub nodes: &'a [Node],
    pub scope: Vec<BranchStep>,
}

impl<'a> Sequence<'a> {
    pub fn branch(&self, id: &Id, branch: Branch, nodes: &'a [Node]) -> Self {
        let mut scope = self.scope.clone();
        scope.push(BranchStep {
            parent: id.clone(),
            branch,
        });
        Self {
            draft: self.draft,
            nodes,
            scope,
        }
    }

    pub fn name(&self) -> Msg {
        match self.scope.last().map(|step| step.branch) {
            Some(Branch::Body) => Msg::Source("Loop body", "Thân vòng lặp"),
            Some(Branch::Then) => Msg::ThenBranch,
            Some(Branch::Else) => Msg::ElseBranch,
            Some(Branch::Try) => TRY_ARM,
            Some(Branch::Catch) => CATCH_ARM,
            None => Msg::DraftMain,
        }
    }

    pub(crate) fn locate(self, selected: &Id) -> Option<(Self, usize)> {
        for (index, node) in self.nodes.iter().enumerate() {
            if node.id() == selected {
                return Some((self, index));
            }
            if let Some(target) = node
                .arms()
                .find_map(|(arm, nodes)| self.branch(node.id(), arm, nodes).locate(selected))
            {
                return Some(target);
            }
        }
        None
    }

    pub fn target(&self, gap: usize) -> Target {
        let left = gap.checked_sub(1).and_then(|i| self.nodes.get(i));
        let right = self.nodes.get(gap);
        let label = match (left, right) {
            (_, Some(node)) => GapLabel::Before(self.draft.anchor_title(node)),
            (Some(node), None) => GapLabel::After(self.draft.anchor_title(node)),
            (None, None) => GapLabel::First,
        };
        Target {
            slot: InsertionSlot {
                workflow: self.draft.document().id().clone(),
                revision: self.draft.document().revision(),
                scope: self.scope.clone(),
                left: left.map(|n| n.id().clone()),
                right: right.map(|n| n.id().clone()),
            },
            label,
            scope: self.name(),
            item: self.item_name(),
        }
    }

    fn item_name(&self) -> Option<String> {
        let step = self
            .scope
            .last()
            .filter(|step| step.branch == Branch::Body)?;
        let Node::ForEach { item, .. } = self.draft.node(&step.parent)? else {
            return None;
        };
        self.draft.variable_name(item).map(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const STUDIO: &[u8] =
        include_bytes!("../../crates/lensweft-editor/tests/fixtures/studio-v1.lwflow");
    const ADVANCED: &[u8] =
        include_bytes!("../../crates/lensweft-editor/tests/fixtures/advanced-v1.lwflow");
    const FUTURE: &[u8] =
        include_bytes!("../../crates/lensweft-editor/tests/fixtures/future.lwflow");

    #[test]
    fn canvas_node_index_follows_both_arms_across_insert_and_undo() {
        let mut draft = Draft::sample();
        let check = |draft: &Draft| {
            for key in ["intake", "intake_valid", "accepted", "review", "missing"] {
                let wanted = id(key);
                assert_eq!(
                    draft.node(&wanted),
                    find_node(draft.document().body(), &wanted)
                );
            }
        };
        check(&draft);
        let first = draft.root().target(0);
        draft
            .insert_action(
                &first,
                Action::Log {
                    message: "First".into(),
                },
            )
            .unwrap();
        check(&draft);
        draft.undo().unwrap();
        check(&draft);
    }

    #[test]
    fn authored_id_allocation_reuses_workflow_declaration_and_nested_node_reservations() {
        let variable = |key: &str| Variable {
            id: id(key),
            name: key.into(),
            ty: Scalar::Text,
            scope: Scope::Local,
        };
        let log = |key: &str| Node::Action {
            id: id(key),
            action: Action::Log {
                message: "Existing inert Log".into(),
            },
        };
        let original_nodes = vec![Node::If {
            id: id("decision"),
            condition: true,
            then_body: vec![log("log_7_2")],
            else_body: vec![log("input_8"), log("var_9_1")],
        }];
        let original_vars = vec![
            variable("log_7_1"),
            variable("input_8_1"),
            variable("var_9"),
        ];
        let mut draft = Draft::new(WorkflowDraft::new(
            "ID namespace",
            EditorSession::new(
                WorkflowDocument::with_variables(
                    id("log_7"),
                    7,
                    original_nodes.clone(),
                    original_vars.clone(),
                )
                .unwrap(),
            ),
        ));

        let target = draft.root().target(1);
        let action = Action::Log {
            message: "New inert Log".into(),
        };
        draft.insert_action(&target, action.clone()).unwrap();
        assert_eq!(draft.selected_node().unwrap().id(), &id("log_7_3"));
        draft
            .add_workflow_input_with_diagnostic(id("log_7"), 8, "Input", Scalar::Text)
            .unwrap();
        assert_eq!(
            draft.local_variable(9, "Local", Scalar::Text).id,
            id("var_9_2")
        );
        draft
            .add_local_variable(id("log_7"), 9, "Local", Scalar::Text)
            .unwrap();
        let variables = draft.document().variables();
        assert_eq!(variables[3].id, id("input_8_2"));
        assert_eq!(variables[3].scope, Scope::Input);
        assert_eq!(variables[4].id, id("var_9_2"));
        assert_eq!(variables[4].scope, Scope::Local);
        assert_eq!(draft.editor().undo_depth(), 3);
        assert_eq!(draft.document().revision(), 10);

        let saved = draft.workflow.to_bytes().unwrap();
        assert!(draft.insert_action(&target, action).is_err());
        assert_eq!(
            draft.declare(id("log_7"), 8, "Retired input", Scalar::Text, true),
            Err(DraftEditError::Edit(EditError::StaleRevision {
                expected: 8,
                actual: 10
            }))
        );
        assert_eq!(draft.workflow.to_bytes().unwrap(), saved);
        assert_eq!(draft.editor().undo_depth(), 3);
        let OpenedWorkflow::Editable(reopened) = workflow::decode(&saved).unwrap() else {
            panic!("valid authored IDs must remain editable");
        };
        assert_eq!(reopened.to_bytes().unwrap(), saved);

        for remaining in (0..3).rev() {
            draft.undo().unwrap();
            assert_eq!(draft.editor().undo_depth(), remaining);
        }
        assert_eq!(draft.document().body(), original_nodes);
        assert_eq!(draft.document().variables(), original_vars);
    }

    #[test]
    fn gap_titles_switch_in_place_without_translating_workflow_data() {
        let draft = Draft::sample();
        let root = draft.root();
        let before = root.target(0);
        let after = root.target(root.nodes.len());
        assert_eq!(before.description(Locale::En), "Before Log intake · Main");
        assert_eq!(
            before.description(Locale::Vi),
            "Trước Ghi nhật ký tiếp nhận · Luồng chính"
        );
        assert_eq!(
            after.description(Locale::Vi),
            "Sau Bản ghi có hợp lệ không? · Luồng chính"
        );
        assert_eq!(
            after.description(Locale::En),
            "After Is the record valid? · Main"
        );
        assert_eq!(before.key(), root.target(0).key());
        assert!(!draft.is_dirty());
    }

    #[test]
    fn uncertain_acknowledgement_marks_a_clean_draft_dirty_until_save() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("clean.lwflow");
        fs::write(&source, STUDIO).unwrap();
        let mut document = Document::open(source.clone()).unwrap();
        let draft = document.editable_mut().unwrap();
        assert!(!draft.is_dirty());
        let uncertain = WorkflowError::VisibleDurabilityUncertain(std::io::Error::other(
            "lost acknowledgement",
        ));
        assert!(draft.finish_save(Err(uncertain)).is_err());
        assert!(draft.is_dirty());
        let slot = draft.root().target(0);
        draft.insert(&slot, &LOG, "temporary").unwrap();
        draft.undo().unwrap();
        draft.orient(Orientation::Vertical);
        draft.orient(Orientation::Horizontal);
        assert!(matches!(
            draft.save_as(&source),
            Err(WorkflowError::DestinationExists)
        ));
        assert!(draft.is_dirty());
        draft.save().unwrap();
        assert!(!draft.is_dirty());
    }

    #[test]
    fn saved_history_prefix_is_clean_until_undo_discards_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Cà phê.lwflow");
        let mut draft = Draft::sample();
        let slot = draft.target_after_selection();
        draft.insert(&slot, &LOG, "saved").unwrap();
        draft.orient(Orientation::Horizontal);
        draft.save_as(&path).unwrap();
        let saved = draft.document().clone();
        let point = draft.editor().history_state();
        draft.orient(Orientation::Vertical);
        assert!(draft.is_dirty());
        assert_eq!(draft.editor().history_state(), point);
        assert_eq!(draft.document(), &saved);
        draft.orient(Orientation::Horizontal);
        assert!(!draft.is_dirty());
        let (target, _) = draft.message_target().unwrap();
        assert!(!draft.set_message(&target, "saved").unwrap());
        assert!(!draft.is_dirty());
        assert!(draft.set_message(&target, "edited").unwrap());
        assert!(draft.is_dirty());
        draft.select_view(View::Steps);
        draft.undo().unwrap();
        assert_eq!(draft.editor().history_state(), point);
        assert_eq!(draft.document().body(), saved.body());
        assert_eq!(draft.document().revision(), saved.revision() + 2);
        assert!(draft.editor().can_undo());
        assert!(!draft.is_dirty());
        assert!(draft.set_message(&target, "stale").is_err());
        assert!(draft.insert(&slot, &LOG, "stale").is_err());
        assert!(!draft.is_dirty());

        draft.undo().unwrap();
        assert!(draft.is_dirty());
        let slot = draft.target_after_selection();
        draft.insert(&slot, &LOG, "other branch").unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_ne!(draft.editor().history_state(), point);
        assert_eq!(draft.document().revision(), saved.revision() + 4);
        assert!(draft.is_dirty());
        draft.save().unwrap();
        assert!(!draft.is_dirty());
        let next = draft.root().target(0);
        draft.insert(&next, &LOG, "temporary").unwrap();
        draft.undo().unwrap();
        assert!(!draft.is_dirty());

        let reopened = Document::open(path).unwrap();
        let reopened = reopened.editable().unwrap();
        assert!(!reopened.is_dirty());
        assert!(!reopened.editor().can_undo());
        assert_eq!(reopened.editor().orientation(), Orientation::Horizontal);
        assert_eq!(reopened.document().body(), draft.document().body());
        assert_eq!(
            reopened.document().revision() + 2,
            draft.document().revision()
        );
    }

    #[test]
    fn rejected_publications_preserve_the_previous_point_and_external_guard() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.lwflow");
        let mut draft = Draft::sample();
        draft.save_as(&path).unwrap();
        let (target, _) = draft.message_target().unwrap();
        draft.set_message(&target, "changed").unwrap();
        fs::write(&path, b"external").unwrap();
        assert!(matches!(draft.save(), Err(WorkflowError::ExternalChange)));
        assert!(matches!(
            draft.save_as(&path),
            Err(WorkflowError::DestinationExists)
        ));
        assert!(
            draft
                .save_as(&dir.path().join("missing/copy.lwflow"))
                .is_err()
        );
        assert!(draft.is_dirty());
        draft.undo().unwrap();
        assert!(!draft.is_dirty());
        assert!(matches!(draft.save(), Err(WorkflowError::ExternalChange)));
        assert!(!draft.is_dirty());
        assert_eq!(fs::read(path).unwrap(), b"external");
    }

    #[test]
    fn exhausted_revision_cannot_move_the_saved_point_or_pop_history() {
        let sample = Draft::sample();
        let doc = WorkflowDocument::new(id("max"), u64::MAX - 1, sample.document().body().to_vec())
            .unwrap();
        let mut draft = Draft::new(WorkflowDraft::new("Max", EditorSession::new(doc)));
        draft.selected = Some(id("intake"));
        let (target, _) = draft.message_target().unwrap();
        draft.set_message(&target, "last").unwrap();
        let dir = tempfile::tempdir().unwrap();
        draft.save_as(&dir.path().join("max.lwflow")).unwrap();
        let (target, _) = draft.message_target().unwrap();
        assert!(!draft.set_message(&target, "last").unwrap());
        assert!(draft.set_message(&target, "overflow").is_err());
        assert!(
            draft
                .insert(&draft.root().target(0), &LOG, "overflow")
                .is_err()
        );
        assert!(draft.undo().is_err());
        assert_eq!(draft.document().revision(), u64::MAX);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert!(!draft.is_dirty());
    }

    #[test]
    fn log_whitespace_survives_insertion_edit_save_and_reopen() {
        let first = "  hi\n";
        let second = "  Xin chào\r\nCà phê ☕\n\t";
        for (first, second) in [(first, second), (second, first)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("message.lwflow");
            let mut draft = Draft::sample();
            let slot = draft.root().target(0);
            let original = draft.document().clone();
            let blank = " \t\n\u{a0}";
            assert!(draft.insert(&slot, &LOG, blank).is_err());
            assert_eq!(draft.document(), &original);
            assert!(!draft.editor().can_undo());

            draft.insert(&slot, &LOG, first).unwrap();
            let (target, message) = draft.message_target().unwrap();
            assert_eq!(message, first);
            draft.save_as(&path).unwrap();
            let check_disk = |expected: &str| {
                let reopened = Document::open(path.clone()).unwrap();
                let node = &reopened.editable().unwrap().document().body()[0];
                assert_eq!(node.id(), &target.node_id);
                assert_eq!(node_detail(node).as_bytes(), expected.as_bytes());
            };
            check_disk(first);
            let inserted = draft.document().clone();
            assert!(draft.set_message(&target, blank).is_err());
            assert_eq!(draft.document(), &inserted);
            assert!(!draft.is_dirty());
            assert!(draft.set_message(&target, second).unwrap());
            draft.save().unwrap();
            check_disk(second);
            draft.undo().unwrap();
            assert_eq!(draft.document().body(), inserted.body());
            draft.undo().unwrap();
            assert_eq!(draft.document().body(), original.body());
            assert!(!draft.editor().can_undo());
        }
    }

    #[test]
    fn opened_workflow_round_trips_through_the_studio_session() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Cà phê.lwflow");
        let copy = dir.path().join("Copy.lwflow");
        fs::write(&source, STUDIO).unwrap();
        let mut document = Document::open(source.clone()).unwrap();
        assert_eq!(document.title(), "Cà phê.lwflow");
        let draft = document.editable_mut().unwrap();
        let original_layout = draft.workflow.layout().clone();
        let original = draft.document().clone();
        assert_eq!(draft.editor().orientation(), Orientation::Horizontal);
        assert!(!draft.is_dirty());
        draft.select_view(View::Steps);
        assert!(!draft.is_dirty());
        let root = draft.root();
        let Node::If { id, then_body, .. } = &root.nodes[0] else {
            panic!("expected a branch in the fixture");
        };
        assert_eq!(draft.node_title(&root.nodes[0]), "Kiểm tra");
        let gap = root.target(0);
        assert_eq!(gap.description(Locale::En), "Before Kiểm tra · Main");
        assert_eq!(gap.description(Locale::Vi), "Trước Kiểm tra · Luồng chính");
        let target = root.branch(id, Branch::Then, then_body).target(1);
        draft.insert(&target, &LOG, "Thêm vào nhánh ☕").unwrap();
        draft.orient(Orientation::Vertical);
        assert!(draft.is_dirty());
        draft.save_as(&copy).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(fs::read(source).unwrap(), STUDIO);
        assert!(draft.editor().can_undo());

        let reopened = Document::open(copy.clone()).unwrap();
        assert_eq!(reopened.title(), "Copy.lwflow");
        let reopened = reopened.editable().unwrap();
        assert_eq!(reopened.document(), draft.document());
        assert_eq!(reopened.workflow.name(), "Kiểm tra Studio");
        assert_eq!(
            reopened.workflow.node_label(&super::id("left")),
            Some("Branch start")
        );
        assert_eq!(reopened.editor().orientation(), Orientation::Vertical);
        for key in ["positions", "horizontal_positions", "groups", "preset"] {
            assert_eq!(reopened.workflow.layout()[key], original_layout[key]);
        }
        assert!(!reopened.editor().can_undo());
        draft.undo().unwrap();
        assert!(draft.is_dirty());
        draft.save().unwrap();
        let reopened = Document::open(copy).unwrap();
        assert_eq!(
            reopened.editable().unwrap().document().body(),
            original.body()
        );
    }

    #[test]
    fn failed_writes_keep_the_path_edits_and_disk_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.lwflow");
        let occupied = dir.path().join("occupied.lwflow");
        let recovery = dir.path().join("recovery.lwflow");
        let mut draft = Draft::sample();
        assert!(matches!(draft.save(), Err(WorkflowError::NeedsPath)));
        draft.save_as(&source).unwrap();
        let saved_path = draft.path().unwrap().to_owned();
        let target = draft.target_after_selection();
        draft.insert(&target, &LOG, "Keep this insertion").unwrap();
        let edited = draft.document().clone();
        fs::write(&source, b"external revision").unwrap();
        fs::write(&occupied, FUTURE).unwrap();

        assert!(matches!(draft.save(), Err(WorkflowError::ExternalChange)));
        assert!(matches!(
            draft.save_as(&occupied),
            Err(WorkflowError::DestinationExists)
        ));
        assert_eq!(fs::read(source).unwrap(), b"external revision");
        assert_eq!(fs::read(occupied).unwrap(), FUTURE);
        assert_eq!(draft.path(), Some(saved_path.as_path()));
        assert_eq!(draft.document(), &edited);
        assert!(draft.editor().can_undo());
        assert!(draft.is_dirty());
        draft.save_as(&recovery).unwrap();
        assert!(!draft.is_dirty());
        assert_eq!(
            Document::open(recovery)
                .unwrap()
                .editable()
                .unwrap()
                .document(),
            &edited
        );
    }

    #[test]
    fn unsupported_workflows_have_no_editor_and_keep_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("unsupported.lwflow");
        for (bytes, message) in [
            (ADVANCED, "variables, resources or subflows"),
            (FUTURE, "schema 2"),
        ] {
            fs::write(&source, bytes).unwrap();
            let mut document = Document::open(source.clone()).unwrap();
            assert_eq!(document.title(), "unsupported.lwflow");
            assert!(document.editable_mut().is_none());
            let Document::ReadOnly { workflow, .. } = document else {
                panic!("expected a read-only workflow");
            };
            assert!(read_only_message(&workflow, Locale::En).contains(message));
            assert_eq!(workflow.original_bytes(), bytes);
            assert_eq!(fs::read(&source).unwrap(), bytes);
        }
    }

    #[test]
    fn insertion_handles_ids_already_present_in_opened_documents() {
        let fixture = std::str::from_utf8(STUDIO)
            .unwrap()
            .replace("\"left\"", "\"log_9007199254740993\"");
        let OpenedWorkflow::Editable(workflow) = workflow::decode(fixture.as_bytes()).unwrap()
        else {
            panic!("expected the changed fixture to be editable");
        };
        let mut draft = Draft::new(workflow);
        draft
            .insert(&draft.root().target(1), &LOG, "New log")
            .unwrap();
        assert_eq!(
            draft.selected_node().unwrap().id().as_str(),
            "log_9007199254740993_1"
        );
    }

    #[test]
    fn branch_insertion_crosses_views_and_undoes_once() {
        let mut draft = Draft::sample();
        let original = draft.document().clone();
        let root = draft.root();
        let Node::If { id, then_body, .. } = &root.nodes[1] else {
            panic!("expected sample branch");
        };
        let target = root.branch(id, Branch::Then, then_body).target(0);
        draft.orient(Orientation::Horizontal);
        draft.select_view(View::Steps);
        assert_eq!(draft.document(), &original);
        assert!(draft.insert(&target, &LOG, "   ").is_err());
        assert!(!draft.editor().can_undo());

        draft.insert(&target, &LOG, "Đã kiểm tra").unwrap();
        assert_eq!(draft.document().revision(), 1);
        assert_eq!(node_detail(draft.selected_node().unwrap()), "Đã kiểm tra");
        let Node::If { then_body, .. } = &draft.document().body()[1] else {
            panic!("expected sample branch");
        };
        assert_eq!(then_body[0].id(), draft.selected.as_ref().unwrap());
        assert_eq!(then_body[1].id().as_str(), "accepted");
        assert!(draft.insert(&target, &LOG, "Stale configuration").is_err());
        let pending_else = |draft: &Draft| {
            let root = draft.root();
            let Node::If { id, else_body, .. } = &root.nodes[1] else {
                panic!("sample branch")
            };
            root.branch(id, Branch::Else, else_body).target(0)
        };
        let pending = pending_else(&draft);
        draft.select_view(View::Flowchart);
        draft.undo().unwrap();
        assert_eq!(draft.document().body(), original.body());
        assert_eq!(draft.document().revision(), 2);
        let restored = draft.document().clone();
        assert!(draft.insert(&pending, &LOG, "stale").is_err());
        assert_eq!(draft.document(), &restored);
        assert!(!draft.editor().can_undo());
        draft.insert(&pending_else(&draft), &LOG, "fresh").unwrap();
        draft.undo().unwrap();
        assert_eq!(draft.document().body(), original.body());
        assert_eq!(draft.editor().orientation(), Orientation::Horizontal);
        assert!(draft.is_dirty());
        assert!(!draft.editor().can_undo());
        draft.orient(Orientation::Vertical);
        assert!(!draft.is_dirty());
        assert_eq!(draft.document().revision(), 4);
    }

    #[test]
    fn pending_property_cannot_follow_selection_or_a_new_revision() {
        let mut draft = Draft::sample();
        let (target, _) = draft.message_target().unwrap();
        let original = draft.document().clone();
        assert!(draft.binding_target().as_ref() == Some(&target));
        let other = BindingTarget {
            workflow: id("other"),
            ..target.clone()
        };
        assert!(draft.binding_target().as_ref() != Some(&other));
        draft.selected = Some(id("accepted"));
        assert!(draft.binding_target().as_ref() != Some(&target));
        assert!(draft.set_message(&target, "wrong node").is_err());
        assert_eq!(draft.document(), &original);
        assert!(!draft.is_dirty());
        draft.selected = Some(id("intake_valid"));
        assert!(draft.message_target().is_none());
        draft.selected = Some(id("intake"));
        assert!(draft.set_message(&target, "new").unwrap());
        draft.undo().unwrap();
        assert!(draft.binding_target().as_ref() != Some(&target));
        assert!(draft.set_message(&target, "late").is_err());
        assert_eq!(draft.document().body(), original.body());
        assert_eq!(draft.document().revision(), original.revision() + 2);
        assert_eq!(draft.selected, Some(id("intake")));
        assert!(!draft.editor().can_undo());
    }

    #[test]
    fn stale_drag_cannot_open_a_fresh_slot_after_undo() {
        let mut draft = Draft::sample();
        let target = draft.root().target(1);
        draft.insert(&target, &LOG, "Temporary").unwrap();
        let started_at = draft.document().revision();
        draft.undo().unwrap();
        let target = draft.root().target(1);
        assert!(draft.drop_target(target.clone(), started_at).is_err());
        assert_eq!(draft.document().revision(), 2);
        assert!(!draft.editor().can_undo());
        assert!(draft.drop_target(target, 2).is_ok());
    }

    #[test]
    fn structural_gaps_and_stale_intents_preserve_identity() {
        let mut d = Draft::sample();
        let initial = d.document().clone();
        let target = d.action_target().unwrap();
        assert!(target.earlier.is_none());
        for i in [0, 1] {
            d.move_action(&target, &d.root().target(i).slot).unwrap();
            assert_eq!(d.document(), &initial);
            assert!(!d.editor().can_undo() && !d.is_dirty());
        }
        let later = target.later.as_ref().unwrap();
        let mut foreign = target.clone();
        foreign.after.workflow = id("another_workflow");
        assert!(d.delete_action(&foreign).is_err());
        assert!(d.move_action(&foreign, later).is_err());
        d.selected = Some(id("accepted"));
        assert!(d.delete_action(&target).is_err());
        assert!(d.move_action(&target, later).is_err());
        // A step leaves its branch for the place that is named, in one edit.
        let mut other = Draft::sample();
        other.selected = Some(id("accepted"));
        let branch = other.action_target().unwrap();
        other.move_action(&branch, later).unwrap();
        assert_eq!(
            other.document().body().last().unwrap().id(),
            &branch.node_id
        );
        other.undo().unwrap();
        assert_eq!(other.document().body(), initial.body());
        d.selected = Some(id("intake"));
        d.move_action(&target, later).unwrap();
        assert_eq!(d.document().body()[1].id(), &target.node_id);
        assert_eq!(d.selected.as_ref(), Some(&target.node_id));
        d.select_view(View::Steps);
        d.undo().unwrap();
        assert_eq!(d.document().body(), initial.body());
        assert!(d.move_action(&target, later).is_err());
        assert!(d.delete_action(&target).is_err());
        assert_eq!(d.document().revision(), 2);
        assert!(!d.editor().can_undo() && !d.is_dirty());
    }

    #[test]
    fn structural_nested_delete_selects_sibling_then_parent() {
        for branch in [Branch::Then, Branch::Else] {
            let mut d = Draft::sample();
            let mut body = d.document().body().to_vec();
            let inner = body.pop().unwrap();
            body.push(Node::If {
                id: id("outer"),
                condition: true,
                then_body: vec![inner],
                else_body: vec![],
            });
            d = Draft::new(WorkflowDraft::new(
                DOCUMENT_NAME,
                EditorSession::new(WorkflowDocument::new(id("nested"), 0, body).unwrap()),
            ));
            let child = id(if branch == Branch::Then {
                "accepted"
            } else {
                "review"
            });
            d.selected = Some(child.clone());
            let before = d.document().clone();
            d.insert(&d.target_after_selection(), &LOG, "second")
                .unwrap();
            let t = d.action_target().unwrap();
            assert_eq!(t.after.scope.len(), 2);
            assert_eq!(t.after.scope[1].branch, branch);
            d.move_action(&t, t.earlier.as_ref().unwrap()).unwrap();
            let moved = d.action_target().unwrap();
            assert_eq!(moved.after.right, Some(child.clone()));
            d.delete_action(&moved).unwrap();
            assert_eq!(d.selected, Some(child));
            d.delete_action(&d.action_target().unwrap()).unwrap();
            assert_eq!(d.selected, Some(id("intake_valid")));
            assert!(d.action_target().is_none());
            for _ in 0..4 {
                d.undo().unwrap();
            }
            assert_eq!(d.document().body(), before.body());
            assert!(!d.editor().can_undo() && !d.is_dirty());
        }
    }
}
