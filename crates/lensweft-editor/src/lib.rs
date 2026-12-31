//! Headless slice of the R3 structural editing, binding and undo contract.
//!
//! Models ordered root, if/else and loop sequences, with catalog-checked action bindings.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

mod action;
mod control;
pub use control::Control;
mod date;
mod edit_fields;
pub use edit_fields::{DirectedFieldRole, FieldEdit, MAX_SHARED_FIELD_EDITS};
mod extract_subflow;
mod groups;
pub use groups::{CopiedSteps, MAX_STEPS_AT_ONCE};
mod if_structure;
mod if_v2;
mod loop_edit;
mod message;
pub use message::{MessagePart, MAX_MESSAGE_PARTS};
mod prior_text;
mod saved_local;
mod saved_value;
mod subflow;
mod up_to;
mod used_by;
pub use action::{
    excel_create_file_path_valid, excel_create_file_sheet_valid, excel_create_file_v1_fields,
    excel_read_file_v1_fields, file_copy_authoring_fields, file_list_authoring_fields,
    file_mkdir_authoring_fields, file_move_authoring_fields, file_unzip_authoring_fields,
    file_write_text_authoring_fields, request_input_schema_valid, set_variable_scalar_fields,
    set_variable_scalar_type, set_variable_text_fields, system_choose_file_authoring_fields,
    system_choose_folder_authoring_field, Bindings, CatalogAction, Change, Input, Scalar, Scope,
    TextField, Variable, EXCEL_READ_FILE_ID, FILE_WRITE_TEXT_ID, SET_VARIABLE_ID,
    SET_VARIABLE_SCALAR_VERSION, SET_VARIABLE_TEXT_MAX_BYTES, SYSTEM_CHOOSE_FILE_ID,
    SYSTEM_CHOOSE_FOLDER_ID,
};
pub use date::Date;
pub use if_v2::{IfV2Condition, IfV2Target};
pub use used_by::{PortCaller, SubflowPort};
pub mod date_ops;
pub mod formula;
pub mod list_text;
pub mod numeric_draft;
pub mod recipe;
pub mod scalar_ops;
pub mod script;
pub mod web_table;

pub use extract_subflow::{ExtractedPort, SubflowInterface, SubflowRefusal, SubflowSelection};
pub use prior_text::{PriorSourceAdvisory, PriorSourceAvailability, PriorTextTarget};
pub use saved_local::saved_local_output_type;
pub use saved_value::SavedValue;
pub use subflow::{Signature, Subflow, MAX_SUBFLOWS};
pub use workflow::browser::{Locator as BrowserLocator, TargetRef};
pub mod workflow;

/// Structural nesting cap. Saved payloads also obey the JSON depth bound.
pub const MAX_CONTROL_DEPTH: usize = 32;

/// Canonical types that the exact Workflow Input declaration command admits.
/// Preserve existing ordering and append the civil Date input.
/// This list is authoring metadata, not a grant to bind or execute any Action.
pub const WORKFLOW_INPUT_TYPES: [Scalar; 7] = [
    Scalar::Text,
    Scalar::FilePath,
    Scalar::DataTable,
    Scalar::Record,
    Scalar::Boolean,
    Scalar::Integer,
    Scalar::Date,
];

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Id(String);

impl Id {
    pub fn new(value: &str) -> Result<Self, EditError> {
        let mut bytes = value.bytes();
        if !matches!(bytes.next(), Some(first) if first.is_ascii_alphabetic())
            || value.len() > 96
            || !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        {
            return Err(EditError::InvalidId);
        }
        Ok(Self(value.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    Log { message: String },
    Catalog(Box<CatalogAction>),
}

impl Action {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Log { .. } => "system.log",
            Self::Catalog(node) => node.id,
        }
    }

    pub fn version(&self) -> u32 {
        match self {
            Self::Log { .. } => 1,
            Self::Catalog(node) => node.version,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Node {
    Control {
        id: Id,
        kind: Control,
    },
    Action {
        id: Id,
        action: Action,
    },
    If {
        id: Id,
        condition: bool,
        then_body: Vec<Node>,
        else_body: Vec<Node>,
    },
    /// The loop owns the Local Text declaration identified by `item`, and those
    /// of its cells. Over a List `item` is the text of this round. Over a
    /// DataTable it is the number of the row, from 1, and each cell is the text
    /// of one column in that row.
    ForEach {
        id: Id,
        items: Id,
        item: Id,
        cells: Vec<RowCell>,
        body: Vec<Node>,
    },
    IfV2 {
        id: Id,
        condition: IfV2Condition,
        then_body: Vec<Node>,
        else_body: Vec<Node>,
    },
    /// The steps in `body` run. When one of them fails, everything they made is
    /// gone again and they run once more, `attempts` times in all. After the last
    /// time `catch_body` runs, and the workflow goes on after this node.
    Try {
        id: Id,
        retry: Retry,
        body: Vec<Node>,
        catch_body: Vec<Node>,
    },
    /// Run the steps of a subflow. `inputs` has a value for each of its Workflow
    /// Inputs; `outputs` names the variable that takes one of its Outputs.
    Call {
        id: Id,
        subflow: Id,
        inputs: BTreeMap<Id, Input>,
        outputs: BTreeMap<Id, Id>,
    },
}

/// How often a Try runs its steps before it gives up.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Retry {
    attempts: u8,
    wait_seconds: u8,
}

impl Retry {
    pub const MAX_ATTEMPTS: u8 = 5;
    pub const MAX_WAIT_SECONDS: u8 = 60;
    /// Each step runs once.
    pub const ONCE: Self = Self {
        attempts: 1,
        wait_seconds: 0,
    };

    /// None for a number that no Try can have. The wait stands between two
    /// attempts, so there is none with one attempt.
    pub fn new(attempts: u8, wait_seconds: u8) -> Option<Self> {
        let fits = (1..=Self::MAX_ATTEMPTS).contains(&attempts)
            && wait_seconds <= Self::MAX_WAIT_SECONDS
            && (attempts > 1 || wait_seconds == 0);
        fits.then_some(Self {
            attempts,
            wait_seconds,
        })
    }

    pub fn attempts(self) -> u8 {
        self.attempts
    }

    pub fn wait_seconds(self) -> u8 {
        self.wait_seconds
    }
}

/// The most columns of a table that one loop gives to its steps.
pub const MAX_ROW_CELLS: usize = 32;

/// One column of the table that a loop goes through, and the Local Text that has
/// its cell inside the loop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowCell {
    pub column: workflow::column_identity::ColumnRef,
    pub item: Id,
}

impl Node {
    /// The variables that a loop declares: none for every other node.
    pub fn loop_locals(&self) -> impl Iterator<Item = &Id> {
        let (item, cells) = match self {
            Self::ForEach { item, cells, .. } => (Some(item), cells.as_slice()),
            _ => (None, [].as_slice()),
        };
        item.into_iter().chain(cells.iter().map(|cell| &cell.item))
    }

    pub fn id(&self) -> &Id {
        match self {
            Self::Action { id, .. }
            | Self::Control { id, .. }
            | Self::If { id, .. }
            | Self::IfV2 { id, .. }
            | Self::ForEach { id, .. }
            | Self::Try { id, .. }
            | Self::Call { id, .. } => id,
        }
    }

    /// Both structural If versions share the same branch roles and IDs.
    /// Callers that evaluate conditions must still distinguish the versions.
    pub fn if_branches(&self) -> Option<(&[Node], &[Node])> {
        match self {
            Self::Control { .. }
            | Self::Action { .. }
            | Self::ForEach { .. }
            | Self::Try { .. }
            | Self::Call { .. } => None,
            Self::If {
                then_body,
                else_body,
                ..
            }
            | Self::IfV2 {
                then_body,
                else_body,
                ..
            } => Some((then_body, else_body)),
        }
    }

    fn if_branches_mut(&mut self) -> Option<(&mut Vec<Node>, &mut Vec<Node>)> {
        match self {
            Self::Control { .. }
            | Self::Action { .. }
            | Self::ForEach { .. }
            | Self::Try { .. }
            | Self::Call { .. } => None,
            Self::If {
                then_body,
                else_body,
                ..
            }
            | Self::IfV2 {
                then_body,
                else_body,
                ..
            } => Some((then_body, else_body)),
        }
    }

    fn branch_mut(&mut self, branch: Branch) -> Option<&mut Vec<Node>> {
        match (self, branch) {
            (Self::ForEach { body, .. }, Branch::Body) => Some(body),
            (Self::Try { body, .. }, Branch::Try) => Some(body),
            (Self::Try { catch_body, .. }, Branch::Catch) => Some(catch_body),
            (node, Branch::Then) => Some(node.if_branches_mut()?.0),
            (node, Branch::Else) => Some(node.if_branches_mut()?.1),
            _ => None,
        }
    }

    /// Resolve one exact structural role. Loop bodies have no Then/Else arms.
    pub fn branch(&self, branch: Branch) -> Option<&[Node]> {
        match (self, branch) {
            (Self::ForEach { body, .. }, Branch::Body) => Some(body),
            (Self::Try { body, .. }, Branch::Try) => Some(body),
            (Self::Try { catch_body, .. }, Branch::Catch) => Some(catch_body),
            (_, Branch::Then) => Some(self.if_branches()?.0),
            (_, Branch::Else) => Some(self.if_branches()?.1),
            _ => None,
        }
    }

    /// Every child sequence in authored order: Then and Else of an If, the body
    /// of a loop, or the body and the catch of a Try. An action has none, nor has
    /// a call: the steps of a subflow stand in the subflow.
    pub fn arms(&self) -> impl DoubleEndedIterator<Item = (Branch, &[Node])> {
        Branch::ALL
            .into_iter()
            .filter_map(|branch| Some((branch, self.branch(branch)?)))
    }

    fn children(&self) -> impl Iterator<Item = &Node> {
        self.arms().flat_map(|(_, nodes)| nodes)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Branch {
    Body,
    Then,
    Else,
    /// What a Try does, and does again.
    Try,
    /// What a Try does after its last attempt failed.
    Catch,
}

impl Branch {
    const ALL: [Self; 5] = [Self::Body, Self::Then, Self::Else, Self::Try, Self::Catch];
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BranchStep {
    pub parent: Id,
    pub branch: Branch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InsertionSlot {
    pub workflow: Id,
    pub revision: u64,
    /// The ordered path of stable parent IDs and branch roles from the root.
    /// An empty path targets the root body.
    pub scope: Vec<BranchStep>,
    pub left: Option<Id>,
    pub right: Option<Id>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Orientation {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Binding {
    /// Existing v1 If literal only. No expression evaluation or new wire kind.
    Condition(bool),
    /// Edit an existing typed If without upgrading or changing a legacy node.
    ConditionV2(IfV2Condition),
    /// Edit the literal Text message of system.log@1. Text references are
    /// authored through the directed field command.
    LogMessage(String),
    /// Replace the bindings of the same catalog action in one undoable edit.
    Catalog(Box<CatalogAction>),
    Field {
        action: String,
        version: u32,
        change: Change,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    InsertControl {
        slot: InsertionSlot,
        node_id: Id,
        kind: Control,
    },
    AddVariable {
        workflow: Id,
        revision: u64,
        variable: Variable,
    },
    /// Declare a typed source for authored input bindings. This supplies no
    /// value, file access or execution capability.
    DeclareWorkflowInput {
        workflow: Id,
        revision: u64,
        variable: Variable,
    },
    /// Declare an Input and its optional saved value as one edit.
    DeclareWorkflowInputWithDefault {
        workflow: Id,
        revision: u64,
        variable: Variable,
        value: Option<SavedValue>,
    },
    /// Remove an unused Input. Use input_used_by to show which steps need it.
    RemoveWorkflowInput {
        workflow: Id,
        revision: u64,
        variable: Id,
    },
    /// Declare what a workflow gives back, or a subflow to its call. A step makes
    /// the value.
    DeclareWorkflowOutput {
        workflow: Id,
        revision: u64,
        variable: Variable,
    },
    /// Withdraw an Output. Keep a produced value as a Local with the same ID.
    RemoveWorkflowOutput {
        workflow: Id,
        revision: u64,
        variable: Id,
    },
    SetBinding {
        workflow: Id,
        revision: u64,
        node_id: Id,
        binding: Binding,
    },
    /// Edit one shared directed field on two or more existing action nodes.
    /// WorkflowDraft validates the whole candidate and publishes one Undo.
    EditFields {
        workflow: Id,
        revision: u64,
        edits: Vec<FieldEdit>,
    },
    /// Create one approved typed Local and rebind its exact saved output in
    /// one revision and one Undo. No caller-supplied generic Binding is used.
    SetBindingWithLocal {
        workflow: Id,
        revision: u64,
        node_id: Id,
        action: String,
        version: u32,
        output: String,
        variable: Variable,
    },
    InsertAction {
        slot: InsertionSlot,
        node_id: Id,
        action: Action,
    },
    /// Insert the existing v1 Boolean If at an exact root-body gap.
    /// Both branches are initially empty; this does not admit new conditions.
    InsertIf {
        slot: InsertionSlot,
        node_id: Id,
        condition: bool,
    },
    /// Atomically declare a fresh Local Text and insert an empty loop.
    InsertForEach {
        slot: InsertionSlot,
        node_id: Id,
        items: Id,
        item: Variable,
    },
    /// Insert a Try with two empty arms at a pinned gap.
    InsertTry {
        slot: InsertionSlot,
        node_id: Id,
        retry: Retry,
    },
    /// Insert a step that runs a subflow. An input without a value is a gap that
    /// the form shows and a run refuses.
    InsertCall {
        slot: InsertionSlot,
        node_id: Id,
        subflow: Id,
        inputs: BTreeMap<Id, Input>,
        outputs: BTreeMap<Id, Id>,
    },
    /// Give a call other values and other variables for its results.
    SetCall {
        workflow: Id,
        revision: u64,
        node_id: Id,
        inputs: BTreeMap<Id, Input>,
        outputs: BTreeMap<Id, Id>,
    },
    /// Extract adjacent siblings into a new subflow and replace them by one call.
    /// The call costs a step and its input bytes. Any steps that initialize
    /// writable copies also count, so a run near a limit can stop earlier with
    /// the limit's message. Missing initial values are reported at the call.
    ExtractSubflow(SubflowSelection),
    /// The subflows of the workflow from now on, in any order: a new one, one
    /// changed in its own draft, one with another name, or one less. The edit is
    /// rejected if any Call mapping would become stale.
    SetSubflows {
        workflow: Id,
        revision: u64,
        subflows: Vec<Subflow>,
    },
    /// Insert a typed If at a pinned root or loop gap. Both branches start empty.
    InsertIfV2 {
        slot: InsertionSlot,
        node_id: Id,
        condition: IfV2Condition,
    },
    /// Insert a catalog action and declare its new writable Local destination
    /// as one authoring edit. The action must bind that exact ID as an output.
    InsertActionWithLocal {
        slot: InsertionSlot,
        node_id: Id,
        action: Action,
        variable: Variable,
    },
    /// Write a script or a formula step and declare the new variables that take
    /// its results, as one edit. The step is a new one in `slot`, or the saved
    /// one.
    WriteStep {
        workflow: Id,
        revision: u64,
        /// `script::SCRIPT_STEP`, `script::PYTHON_STEP` or `formula::FORMULA_STEP`.
        step: (&'static str, u32),
        slot: Option<InsertionSlot>,
        node_id: Id,
        bindings: Bindings,
        variables: Vec<Variable>,
    },
    /// Remove one action directly inside the specified sequence.
    DeleteAction {
        workflow: Id,
        revision: u64,
        scope: Vec<BranchStep>,
        node_id: Id,
    },
    /// Delete a Typed If subtree from its exact current parent sequence.
    DeleteIfV2 {
        workflow: Id,
        revision: u64,
        scope: Vec<BranchStep>,
        node_id: Id,
    },
    /// Delete one loop, its body and its item declaration from its exact
    /// current parent sequence.
    DeleteForEach {
        workflow: Id,
        revision: u64,
        scope: Vec<BranchStep>,
        node_id: Id,
    },
    /// Move a loop with its body within its exact current parent sequence.
    MoveForEach {
        slot: InsertionSlot,
        node_id: Id,
    },
    /// Copy a loop into the gap directly after it. `nodes` pairs every node of
    /// the subtree with a fresh ID, `items` every loop item with a fresh one.
    DuplicateForEach {
        slot: InsertionSlot,
        node_id: Id,
        nodes: Vec<(Id, Id)>,
        items: Vec<(Id, Variable)>,
    },
    /// Copy a typed If and its descendants immediately after the source.
    DuplicateIfV2 {
        slot: InsertionSlot,
        node_id: Id,
        nodes: Vec<(Id, Id)>,
        locals: Vec<(Id, Variable)>,
    },
    /// Repeat a saved loop over another list proven at its position.
    SetForEachItems {
        workflow: Id,
        revision: u64,
        node_id: Id,
        items: Id,
    },
    /// Rename the item that a saved loop declares. Its ID does not change.
    RenameForEachItem {
        workflow: Id,
        revision: u64,
        node_id: Id,
        name: String,
    },
    /// Rename a declared variable. Its ID and everything bound to it stay.
    RenameVariable {
        workflow: Id,
        revision: u64,
        variable: Id,
        name: String,
    },
    /// Keep a value for an input in the file, or none: then each run is asked.
    SetSavedValue {
        workflow: Id,
        revision: u64,
        variable: Id,
        value: Option<SavedValue>,
    },
    /// Move earlier or later within slot.scope. Both anchors refer to the
    /// sequence before removal. Either gap touching the source is a no-op.
    MoveAction {
        slot: InsertionSlot,
        node_id: Id,
    },
    /// Move a Typed If subtree within its exact current parent sequence.
    /// Both slot anchors are evaluated before removal. A gap touching the
    /// source is a no-op; crossing a branch or scope is not allowed.
    MoveIfV2 {
        slot: InsertionSlot,
        node_id: Id,
    },
    /// Delete a Try and its complete exact subtree in one edit.
    DeleteTry {
        workflow: Id,
        revision: u64,
        scope: Vec<BranchStep>,
        node_id: Id,
    },
    /// Move a Try to another gap of the same sequence.
    MoveTry {
        slot: InsertionSlot,
        node_id: Id,
    },
    /// Copy a Try with fresh node IDs, and fresh items for the loops inside.
    DuplicateTry {
        slot: InsertionSlot,
        node_id: Id,
        nodes: Vec<(Id, Id)>,
        items: Vec<(Id, Variable)>,
    },
    SetTryRetry {
        workflow: Id,
        revision: u64,
        node_id: Id,
        retry: Retry,
    },
    /// Remove several steps with all that is inside them. They stand in `scope`
    /// or in a branch inside it.
    DeleteSteps {
        workflow: Id,
        revision: u64,
        scope: Vec<BranchStep>,
        nodes: Vec<Id>,
    },
    /// Bring several steps together at a gap, in their order, from any branch
    /// to any other one.
    MoveSteps {
        slot: InsertionSlot,
        nodes: Vec<Id>,
    },
    /// Put copies of steps at a gap. `nodes` pairs every step with a fresh ID,
    /// `locals` each variable of [`CopiedSteps::declares`] with a fresh one.
    InsertSteps {
        slot: InsertionSlot,
        steps: Box<CopiedSteps>,
        nodes: Vec<(Id, Id)>,
        locals: Vec<(Id, Variable)>,
    },
    /// Give a step a name of its own, or take it away. The name is a label for
    /// people: no step and no run reads it.
    RenameStep {
        workflow: Id,
        revision: u64,
        node_id: Id,
        label: Option<String>,
    },
    /// Put steps that stand directly after each other together under a name, or
    /// change the block with this ID. Without steps the block is taken apart and
    /// its steps stay. No step and no run reads it.
    SetBlock {
        workflow: Id,
        revision: u64,
        block: Option<Id>,
        name: String,
        steps: Vec<Id>,
    },
    Undo,
    SetOrientation(Orientation),
}

/// The types that a step of `Command::WriteStep` takes and gives. None for any
/// other step.
pub(crate) fn types_of_written_step(step: (&str, u32)) -> Option<Vec<Scalar>> {
    match step {
        script::SCRIPT_STEP | script::PYTHON_STEP => Some(script::TYPES.map(|(ty, _)| ty).to_vec()),
        formula::FORMULA_STEP => Some(formula::VARIABLE_TYPES.to_vec()),
        _ => None,
    }
}

impl Command {
    /// An edit of several steps: always checked as a whole workflow.
    fn is_of_steps(&self) -> bool {
        matches!(
            self,
            Self::DeleteSteps { .. }
                | Self::MoveSteps { .. }
                | Self::InsertSteps { .. }
                | Self::WriteStep { .. }
        )
    }

    /// Address an already accepted edit to the current revision for Redo.
    fn retarget(&mut self, current: u64) {
        match self {
            Self::InsertAction { slot, .. }
            | Self::InsertIf { slot, .. }
            | Self::InsertForEach { slot, .. }
            | Self::InsertControl { slot, .. }
            | Self::InsertTry { slot, .. }
            | Self::InsertCall { slot, .. }
            | Self::MoveTry { slot, .. }
            | Self::DuplicateTry { slot, .. }
            | Self::InsertIfV2 { slot, .. }
            | Self::InsertActionWithLocal { slot, .. }
            | Self::MoveForEach { slot, .. }
            | Self::DuplicateForEach { slot, .. }
            | Self::DuplicateIfV2 { slot, .. }
            | Self::MoveAction { slot, .. }
            | Self::MoveSteps { slot, .. }
            | Self::InsertSteps { slot, .. }
            | Self::MoveIfV2 { slot, .. } => slot.revision = current,
            Self::AddVariable { revision, .. }
            | Self::DeclareWorkflowInput { revision, .. }
            | Self::DeclareWorkflowInputWithDefault { revision, .. }
            | Self::RemoveWorkflowInput { revision, .. }
            | Self::RemoveWorkflowOutput { revision, .. }
            | Self::DeclareWorkflowOutput { revision, .. }
            | Self::SetBinding { revision, .. }
            | Self::EditFields { revision, .. }
            | Self::SetBindingWithLocal { revision, .. }
            | Self::DeleteAction { revision, .. }
            | Self::DeleteIfV2 { revision, .. }
            | Self::DeleteForEach { revision, .. }
            | Self::DeleteTry { revision, .. }
            | Self::DeleteSteps { revision, .. }
            | Self::RenameStep { revision, .. }
            | Self::SetBlock { revision, .. }
            | Self::SetTryRetry { revision, .. }
            | Self::SetCall { revision, .. }
            | Self::SetSubflows { revision, .. }
            | Self::SetForEachItems { revision, .. }
            | Self::RenameVariable { revision, .. }
            | Self::SetSavedValue { revision, .. }
            | Self::RenameForEachItem { revision, .. } => *revision = current,
            Self::ExtractSubflow(selection) => selection.revision = current,
            Self::WriteStep { revision, slot, .. } => {
                *revision = current;
                if let Some(slot) = slot {
                    slot.revision = current;
                }
            }
            Self::Undo | Self::SetOrientation(_) => {}
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EditError {
    InvalidId,
    InvalidVariableName,
    DuplicateNode(Id),
    WrongWorkflow,
    StaleRevision {
        expected: u64,
        actual: u64,
    },
    InvalidScope,
    InvalidBinding,
    UnavailableBinding {
        node: Id,
        variable: Id,
    },
    /// A new Text literal is longer than one run value may be, in UTF-8 bytes.
    TextLimit {
        max_bytes: usize,
    },
    ExcelSession(workflow::excel_session_lifecycle::ExcelSessionIssue),
    BrowserSession(workflow::browser::BrowserSessionIssue),
    /// The subflow is still called by this step.
    SubflowInUse {
        call: Id,
    },
    /// The subflow would come back to itself.
    SubflowCycle,
    ExtractSubflow(SubflowRefusal),
    InvalidAnchors,
    NothingToUndo,
    RevisionExhausted,
    HistoryExhausted,
}

impl EditError {
    fn without_binding_detail(self) -> Self {
        match self {
            Self::UnavailableBinding { .. } => Self::InvalidScope,
            error => error,
        }
    }
}

#[derive(Clone, Debug, Eq)]
struct Variables {
    // A clone (including a retained child draft) keeps each declaration's identity.
    // An independent declaration gets a new token even with identical fields.
    declaration_tokens: HashMap<Id, Arc<()>>,
    ordered: Vec<Variable>,
    by_id: HashMap<Id, usize>,
    /// What the file keeps for its inputs.
    saved: BTreeMap<Id, SavedValue>,
}

// Tokens belong to the edit session, never to wire or document equality.
impl PartialEq for Variables {
    fn eq(&self, other: &Self) -> bool {
        self.ordered == other.ordered && self.by_id == other.by_id && self.saved == other.saved
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowDocument {
    id: Id,
    revision: u64,
    variables: Box<Variables>,
    body: Vec<Node>,
    subflows: Vec<Subflow>,
    callable: Vec<Signature>,
}

/// What a document may call.
enum Callees {
    /// The subflows of a workflow.
    Own(Vec<Subflow>),
    /// For a subflow: the ones before it in the same workflow.
    Before(Vec<Signature>),
}

impl Default for Callees {
    fn default() -> Self {
        Self::Own(Vec::new())
    }
}

impl WorkflowDocument {
    pub fn new(id: Id, revision: u64, body: Vec<Node>) -> Result<Self, EditError> {
        Self::with_variables(id, revision, body, vec![])
    }

    pub fn variables(&self) -> &[Variable] {
        &self.variables.ordered
    }

    pub fn with_variables(
        id: Id,
        revision: u64,
        body: Vec<Node>,
        variables: Vec<Variable>,
    ) -> Result<Self, EditError> {
        Self::from_projected(id, revision, body, variables, Callees::default(), false)
    }

    // Only the private v1 projection can opt into the closed table forms.
    fn from_projected(
        id: Id,
        revision: u64,
        body: Vec<Node>,
        variables: Vec<Variable>,
        callees: Callees,
        table_forms: bool,
    ) -> Result<Self, EditError> {
        let by_id: HashMap<_, _> = variables
            .iter()
            .enumerate()
            .map(|(i, v)| (v.id.clone(), i))
            .collect();
        let subflow = matches!(&callees, Callees::Before(_));
        if by_id.len() != variables.len()
            || variables.iter().any(|v| {
                (v.scope == Scope::Input
                    && (v.ty == Scalar::List || v.ty == Scalar::Json && !subflow))
                    || (matches!(
                        v.ty,
                        Scalar::ExcelSession | Scalar::WordSession | Scalar::BrowserSession
                    ) && v.scope != Scope::Local)
            })
        {
            return Err(EditError::InvalidScope);
        }
        let variables = Box::new(Variables {
            declaration_tokens: variables
                .iter()
                .map(|v| (v.id.clone(), Arc::new(())))
                .collect(),
            ordered: variables,
            by_id,
            saved: BTreeMap::new(),
        });
        let (subflows, callable) = match callees {
            Callees::Own(subflows) => {
                let callable = subflow::signatures(&id, &body, &variables, &subflows)?;
                (subflows, callable)
            }
            Callees::Before(callable) => (Vec::new(), callable),
        };
        control::validate(&body)?;
        let mut seen = HashSet::new();
        for node in all_nodes(&body) {
            if let Node::Call {
                subflow,
                inputs,
                outputs,
                ..
            } = node
            {
                subflow::check_call(&variables, &callable, subflow, inputs, outputs)?;
            }
            if let Node::Action { action, .. } = node {
                if !table_forms
                    && (action.id() == workflow::sort_binding::SORT_ID
                        || workflow::tabular_successor_requires_active_route(
                            action.id(),
                            action.version(),
                        ))
                {
                    return Err(EditError::InvalidBinding);
                }
                action.validate_scope(&variables)?;
            }
            if !seen.insert(node.id()) {
                return Err(EditError::DuplicateNode(node.id().clone()));
            }
        }
        let document = Self {
            id,
            revision,
            body,
            variables,
            subflows,
            callable,
        };
        workflow::excel_session_lifecycle::check_excel_sessions(&document)
            .map_err(EditError::ExcelSession)?;
        workflow::word_session_lifecycle::validate_word_sessions(&document)?;
        workflow::browser::validate_browser_sessions(&document)?;
        prior_text::validate(&document).map_err(EditError::without_binding_detail)?;
        if_v2::validate(&document).map_err(EditError::without_binding_detail)?;
        Ok(document)
    }

    fn has_excel_session_local(&self) -> bool {
        self.variables()
            .iter()
            .any(|variable| variable.ty == Scalar::ExcelSession)
    }

    fn has_word_session_local(&self) -> bool {
        self.variables()
            .iter()
            .any(|variable| variable.ty == Scalar::WordSession)
    }

    fn has_browser_session_local(&self) -> bool {
        self.variables()
            .iter()
            .any(|variable| variable.ty == Scalar::BrowserSession)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn body(&self) -> &[Node] {
        &self.body
    }
}

/// Opaque semantic history position. Compare only within one EditorSession,
/// never across reopen or as a document revision or content hash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HistoryStateId(u64);

impl HistoryStateId {
    const ROOT: Self = Self(0);

    fn next(self) -> Result<Self, EditError> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(EditError::HistoryExhausted)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditOrigin {
    Session,
    Draft,
    Redo,
}

#[derive(Default)]
struct CopiedCallVariables {
    callers: HashSet<Id>,
    ports: HashSet<Id>,
}

pub struct EditorSession {
    document: WorkflowDocument,
    orientation: Orientation,
    // Undo pops the current state but never rewinds the allocator.
    last_issued: HistoryStateId,
    // A caller can still bind these IDs until the edited subflow is applied.
    // Keep reservations out of the wire document and its equality checks.
    removed_declarations: HashSet<Id>,
    // Copies can outlive a binding edit. Track caller and port IDs without changing
    // the document or history, including when Undo runs on a detached draft.
    copied_call_variables: Arc<Mutex<CopiedCallVariables>>,
    undo: Vec<(HistoryStateId, UndoEntry)>,
}

#[derive(Clone)]
enum UndoEntry {
    VariableAdded,
    OutputMadeLocal {
        index: usize,
    },
    VariableRemoved {
        index: usize,
        variable: Variable,
        saved: Option<SavedValue>,
    },
    Condition {
        node_id: Id,
        previous: bool,
    },
    ConditionV2 {
        node_id: Id,
        previous: IfV2Condition,
    },
    ForEachItems {
        node_id: Id,
        previous: Id,
    },
    TryRetry {
        node_id: Id,
        previous: Retry,
    },
    Call {
        node_id: Id,
        inputs: BTreeMap<Id, Input>,
        outputs: BTreeMap<Id, Id>,
    },
    /// The whole document: every call can have lost something, or several steps
    /// went to other places at once.
    Document(Box<WorkflowDocument>),
    /// What a loop goes through, with all declarations as they were before.
    LoopRows {
        node_id: Id,
        items: Id,
        cells: Vec<RowCell>,
        variables: Box<Variables>,
    },
    VariableName {
        index: usize,
        previous: String,
    },
    SavedValue {
        variable: Id,
        previous: Option<SavedValue>,
    },
    Insertion {
        scope: Vec<BranchStep>,
        index: usize,
        added_locals: usize,
    },
    Deletion {
        scope: Vec<BranchStep>,
        index: usize,
        node: Node,
        locals: Vec<(usize, Variable, Arc<()>)>,
    },
    Move {
        scope: Vec<BranchStep>,
        from: usize,
        to: usize,
    },
    Binding {
        node_id: Id,
        previous: Action,
    },
    Fields {
        previous: Vec<(Id, Action)>,
    },
    BindingWithLocal {
        node_id: Id,
        previous: Action,
        local_id: Id,
    },
}

fn text_insert_preflights_capacity_only(action: &Action) -> bool {
    matches!(
        (action.id(), action.version()),
        ("text.trim" | "text.split" | "text.sanitize_filename", 1)
    )
}

impl EditorSession {
    pub fn new(document: WorkflowDocument) -> Self {
        Self {
            document,
            orientation: Orientation::default(),
            last_issued: HistoryStateId::ROOT,
            removed_declarations: HashSet::new(),
            copied_call_variables: Default::default(),
            undo: Vec::new(),
        }
    }

    pub fn document(&self) -> &WorkflowDocument {
        &self.document
    }

    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Number of undoable edits on the current branch. A depth can be reused
    /// after Undo, so it is not a revision or a persistent state identifier.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn history_state(&self) -> HistoryStateId {
        self.undo
            .last()
            .map_or(HistoryStateId::ROOT, |(state, _)| *state)
    }

    // Every path that drops a copied Call's argument or result (including
    // deleting a containing loop) retires its ID. Undo and Redo restore the
    // reservation along with the presence or absence of the declaration.
    fn reconcile_copied_callers(&mut self) {
        let copied = self.copied_call_variables.lock().unwrap();
        for id in &copied.callers {
            if self.document.variables.by_id.contains_key(id) {
                self.removed_declarations.remove(id);
            } else {
                self.removed_declarations.insert(id.clone());
            }
        }
    }

    fn record_edit(&mut self, revision: u64, state: HistoryStateId, entry: UndoEntry) {
        self.document.revision = revision;
        self.last_issued = state;
        self.reconcile_copied_callers();
        self.undo.push((state, entry));
    }

    pub fn dispatch(&mut self, command: Command) -> Result<(), EditError> {
        self.dispatch_with_authoring_wire(command, EditOrigin::Session, false, |candidate| {
            workflow::validate_extract_wire(candidate)
        })
    }

    pub(crate) fn dispatch_with_authoring_wire(
        &mut self,
        command: Command,
        origin: EditOrigin,
        binding_detail: bool,
        validate_wire: impl FnOnce(&mut Self) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        if let Command::ExtractSubflow(selection) = &command {
            return self.preflight_authoring_edit_inner(
                |candidate| candidate.extract_subflow(selection),
                |candidate| {
                    validate_wire(candidate).map_err(|error| match error {
                        EditError::InvalidBinding => {
                            EditError::ExtractSubflow(SubflowRefusal::WireLimit)
                        }
                        error => error,
                    })
                },
            );
        }
        let persisted_draft = origin != EditOrigin::Session;
        // Multi-step authoring requires the full persisted workflow encoder,
        // not EditorSession's narrower extract-wire entry point.
        if (command.is_of_steps()
            || matches!(
                &command,
                Command::EditFields { .. } | Command::DuplicateIfV2 { .. }
            ))
            && !persisted_draft
        {
            return Err(EditError::InvalidBinding);
        }
        // Keep the existing JSON wire guards and check these saved v1 edits
        // against the same encoder before committing any change or Undo entry.
        let wait_milliseconds = |id: &str, version| {
            persisted_draft
                && (id, version)
                    == (
                        lensweft_catalog::SYSTEM_WAIT_ID,
                        lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
                    )
        };
        let request_input_v2 =
            |id: &str, version| persisted_draft && action::is_request_input_v2_profile(id, version);
        let typed_profile = |id: &str, version| {
            matches!(
                (id, version),
                ("data.extract_json", 1 | 2)
                    | ("text.join" | "text.length", 1)
                    | (SET_VARIABLE_ID, SET_VARIABLE_SCALAR_VERSION)
            ) || date_ops::DateOperation::from_identity(id, version).is_some()
                || list_text::ListTextOperation::from_identity(id, version).is_some()
                || scalar_ops::ScalarOperation::from_identity(id, version).is_some()
                || recipe::find(id, version).is_some()
                || (id, version) == formula::FORMULA_STEP
                || script::is_script_step((id, version))
                || action::is_confirm_insert_profile(id, version)
                || action::is_http_get(id, version)
        };
        let check_binding_edit = |id: &str, version| {
            typed_profile(id, version)
                || wait_milliseconds(id, version)
                || (persisted_draft
                    && matches!(
                        (id, version),
                        (
                            "data.parse_json"
                                | "data.map_columns"
                                | "data.lookup"
                                | "date.add"
                                | "date.parse"
                                | "date.format"
                                | "text.format"
                                | "text.regex"
                                | "text.replace"
                                | "text.case"
                                | lensweft_catalog::TEXT_COMPARE_ID
                                | "file.info"
                                | FILE_WRITE_TEXT_ID
                                | "system.wait"
                                | SET_VARIABLE_ID,
                            1
                        )
                    ))
        };
        let saved_csv_write_input = matches!(&command,
            Command::SetBinding { binding: Binding::Field { action, version, change }, .. }
                if action::csv_write_saved_input_change(action, *version, change));
        let saved_rename_field = matches!(&command,
            Command::SetBinding { binding: Binding::Field { action, version, change }, .. }
                if action::rename_saved_field_change(action, *version, change));
        let saved_excel_read_field = matches!(&command,
            Command::SetBinding { binding: Binding::Field { action, version, change }, .. }
                if action::excel_read_file_saved_change(action, *version, change));
        let saved_request_input_field = matches!(&command,
            Command::SetBinding { binding: Binding::Field { action, version, change }, .. }
                if action::request_input_v2_saved_change(action, *version, change));
        if (saved_csv_write_input
            || saved_rename_field
            || saved_excel_read_field
            || saved_request_input_field)
            && !persisted_draft
        {
            return Err(EditError::InvalidBinding);
        }
        let guarded_excel = (self.document.has_excel_session_local()
            || matches!(&command,
                Command::InsertAction { action, .. } | Command::InsertActionWithLocal { action, .. }
                    if workflow::excel_session::is_profile(action.id(), action.version())))
            && !matches!(&command, Command::Undo | Command::SetOrientation(_));
        let guarded_word = (self.document.has_word_session_local()
            || matches!(&command,
            Command::InsertAction{action,..}|Command::InsertActionWithLocal{action,..}
            if workflow::word_session::is_profile(action.id(),action.version())))
            && !matches!(&command, Command::Undo | Command::SetOrientation(_));
        let guarded_browser = (self.document.has_browser_session_local()
            || matches!(&command,
                Command::InsertAction{action,..}|Command::InsertActionWithLocal{action,..}
                if workflow::browser::is_profile(action.id(), action.version())))
            && !matches!(&command, Command::Undo | Command::SetOrientation(_));
        let check_wire = match &command {
            Command::Undo if persisted_draft => true,
            Command::InsertControl { .. }
            | Command::EditFields { .. }
            | Command::DuplicateIfV2 { .. }
            | Command::RenameStep { .. }
            | Command::RenameVariable { .. }
            | Command::RemoveWorkflowInput { .. }
            | Command::RemoveWorkflowOutput { .. }
            | Command::DeclareWorkflowInputWithDefault { .. }
            | Command::SetSavedValue { .. }
            | Command::SetBlock { .. } => true,
            command if command.is_of_steps() => true,
            // This edit publishes a declaration and a binding atomically.
            // Always validate complete workflow bytes and flow dependencies.
            Command::SetBindingWithLocal { .. } => true,
            Command::InsertAction { action, .. } => {
                typed_profile(action.id(), action.version())
                    || (persisted_draft && text_insert_preflights_capacity_only(action))
                    || wait_milliseconds(action.id(), action.version())
                    || request_input_v2(action.id(), action.version())
                    || (persisted_draft
                        && (action::is_rename_insert_profile(action.id(), action.version())
                            || action::PdfPagesInsert::for_action(action.id(), action.version())
                                .is_some()
                            || action::FileCollectionInsert::for_action(
                                action.id(),
                                action.version(),
                            )
                            .is_some()
                            || action::is_csv_write_insert_profile(action.id(), action.version())
                            || action::is_file_copy_insert_profile(action.id(), action.version())
                            || action::is_file_move_insert_profile(action.id(), action.version())
                            || action::is_file_mkdir_insert_profile(action.id(), action.version())
                            || action::is_file_list_insert_profile(action.id(), action.version())
                            || action::is_file_unzip_insert_profile(action.id(), action.version())
                            || action::is_excel_create_file_insert_profile(
                                action.id(),
                                action.version(),
                            )))
                    || (persisted_draft
                        && matches!(
                            (action.id(), action.version()),
                            (
                                "csv.read"
                                    | "data.parse_json"
                                    | "data.map_columns"
                                    | "data.lookup"
                                    | "date.add"
                                    | "date.parse"
                                    | "date.format"
                                    | "file.info"
                                    | "file.read_text"
                                    | EXCEL_READ_FILE_ID
                                    | "text.format"
                                    | "text.regex"
                                    | "text.replace"
                                    | "text.case"
                                    | lensweft_catalog::TEXT_COMPARE_ID
                                    | "queue.raise_business"
                                    | "system.environment"
                                    | "system.notify"
                                    | "system.session"
                                    | SYSTEM_CHOOSE_FOLDER_ID
                                    | SYSTEM_CHOOSE_FILE_ID
                                    | "clipboard.read"
                                    | "clipboard.write"
                                    | FILE_WRITE_TEXT_ID
                                    | "system.wait"
                                    | SET_VARIABLE_ID,
                                1
                            )
                        ))
            }
            Command::InsertActionWithLocal { action, .. } => {
                typed_profile(action.id(), action.version())
                    || (persisted_draft
                        && matches!(
                            (action.id(), action.version()),
                            (
                                "data.parse_json"
                                    | "clipboard.read"
                                    | "data.lookup"
                                    | "file.read_text"
                                    | "text.replace"
                                    | "text.trim"
                                    | "text.split"
                                    | "text.sanitize_filename",
                                1
                            )
                        ))
            }
            Command::SetBinding {
                binding: Binding::Catalog(node),
                ..
            } => {
                check_binding_edit(node.id, node.version)
                    || (persisted_draft
                        && matches!(
                            (node.id, node.version),
                            ("text.split" | "csv.read" | "file.read_text", 1)
                        ))
            }
            Command::SetBinding {
                binding:
                    Binding::Field {
                        action,
                        version,
                        change,
                    },
                ..
            } => {
                saved_csv_write_input
                    || saved_rename_field
                    || saved_excel_read_field
                    || saved_request_input_field
                    || check_binding_edit(action.as_str(), *version)
                    || action::file_list_saved_input_change(action, *version, change)
                    || action::file_transfer_saved_input_change(action, *version, change)
                    || (persisted_draft
                        && (action.as_str(), *version) == ("csv.read", 1)
                        && match change {
                            Change::Input {
                                key,
                                value: Some(Input::FilePath(_) | Input::Variable(_)),
                            } if key == "path" => true,
                            Change::Input {
                                key,
                                value: Some(Input::Text(_) | Input::Variable(_)),
                            } => matches!(key.as_str(), "delimiter" | "encoding"),
                            Change::Output {
                                key,
                                value: Some(_),
                            } => key == "table",
                            _ => false,
                        })
                    || (persisted_draft
                        && matches!(
                            change,
                            Change::Input {
                                key,
                                value: Some(Input::Text(_) | Input::Variable(_)),
                            } if (action.as_str(), *version, key.as_str())
                                == ("text.split", 1, "delimiter")
                        ))
                    || (persisted_draft
                        && matches!(
                            change,
                            Change::Output { key, value: Some(_) }
                                if matches!(
                                    (action.as_str(), *version, key.as_str()),
                                    ("file.checksum", 1, "sha256")
                                        | ("file.read_text", 1, "text")
                                        | ("file.exists", 1, "exists")
                                        | ("text.sanitize_filename", 1, "name")
                                        | ("text.split", 1, "parts")
                                        | ("text.trim", 1, "text")
                                )
                        ))
                    || (persisted_draft
                        && matches!(
                            (action.as_str(), *version, change),
                            (
                                "file.checksum" | "file.read_text" | "file.exists",
                                1,
                                Change::Input {
                                    key,
                                    value: Some(Input::Variable(_)),
                                },
                            ) if key == "path"
                        ))
                    || (persisted_draft
                        && matches!(
                            (action.as_str(), *version, change),
                            (
                                "file.checksum" | "file.exists" | "file.read_text",
                                1,
                                Change::Input {
                                    key,
                                    value: Some(Input::FilePath(_)),
                                },
                            ) if key == "path"
                        ))
                    || (persisted_draft
                        && (action.as_str(), *version) == ("file.read_text", 1)
                        && matches!(
                            change,
                            Change::Input {
                                key,
                                value: Some(Input::Text(_) | Input::Variable(_)),
                            } if key == "encoding"
                        ))
            }
            Command::DeclareWorkflowInput { variable, .. } => {
                // New scalar declarations must fit the bounded wire before either
                // public Editor or persisted Draft exposes a revision or Undo.
                matches!(
                    variable.ty,
                    Scalar::Boolean | Scalar::Integer | Scalar::Date
                ) || (persisted_draft && matches!(variable.ty, Scalar::DataTable | Scalar::Record))
            }
            Command::DeclareWorkflowOutput { .. } => persisted_draft,
            Command::AddVariable { variable, .. } => {
                persisted_draft
                    && variable.scope == Scope::Local
                    && matches!(
                        variable.ty,
                        Scalar::Integer
                            | Scalar::Json
                            | Scalar::DataTable
                            | Scalar::Record
                            | Scalar::List
                    )
            }
            Command::InsertIf { .. } | Command::InsertIfV2 { .. } => persisted_draft,
            Command::SetBinding {
                binding: Binding::Condition(_) | Binding::ConditionV2(_),
                ..
            } => persisted_draft,
            _ => false,
        };
        // Prior-produced values need whole-document admission, including
        // a producer edit/move/delete that could strand an existing consumer.
        // Keep the old fast path and wire checks for unrelated work.
        let guarded_text = !matches!(&command, Command::Undo | Command::SetOrientation(_))
            && (prior_text::has_reads(&self.document)
                || prior_text::introduces_read(&self.document, &command));
        let guarded_if = !matches!(&command, Command::Undo | Command::SetOrientation(_))
            && (if_v2::is_present(&self.document)
                || matches!(
                    &command,
                    Command::InsertIfV2 { .. }
                        | Command::SetBinding {
                            binding: Binding::ConditionV2(_),
                            ..
                        }
                ));
        if !guarded_excel
            && !guarded_word
            && !guarded_browser
            && !check_wire
            && !guarded_text
            && !guarded_if
        {
            return self.dispatch_command(command, origin);
        }

        let validate_candidate = |candidate: &mut Self| {
            if guarded_excel {
                workflow::excel_session_lifecycle::check_excel_sessions(candidate.document())
                    .map_err(EditError::ExcelSession)?;
            }
            if guarded_word {
                workflow::word_session_lifecycle::validate_word_sessions(candidate.document())?;
            }
            if guarded_browser {
                workflow::browser::validate_browser_sessions(candidate.document())?;
            }
            validate_wire(candidate)
        };
        let result = if matches!(&command, Command::Undo) {
            let Some(entry) = self.undo.last().cloned() else {
                return Err(EditError::NothingToUndo);
            };
            let mut candidate = self.detached();
            candidate.undo.push(entry);
            let result = candidate.dispatch_command(command, origin);
            result.and_then(|_| {
                control::validate(candidate.document.body())?;
                prior_text::validate(&candidate.document)?;
                if_v2::validate(&candidate.document)?;
                validate_candidate(&mut candidate)?;
                self.document = candidate.document;
                self.removed_declarations = candidate.removed_declarations;
                self.undo.pop();
                Ok(())
            })
        } else {
            self.preflight_authoring_edit_inner(
                |candidate| candidate.dispatch_command(command, origin),
                validate_candidate,
            )
        };
        if binding_detail {
            result
        } else {
            result.map_err(EditError::without_binding_detail)
        }
    }

    /// A copy to try an edit on, without the history.
    fn detached(&self) -> Self {
        Self {
            document: self.document.clone(),
            orientation: self.orientation,
            last_issued: self.last_issued,
            removed_declarations: self.removed_declarations.clone(),
            copied_call_variables: self.copied_call_variables.clone(),
            undo: Vec::new(),
        }
    }

    fn preflight_authoring_edit(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<(), EditError>,
        validate_wire: impl FnOnce(&Self) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        self.preflight_authoring_edit_inner(edit, |candidate| validate_wire(candidate))
            .map_err(EditError::without_binding_detail)
    }

    fn preflight_authoring_edit_inner(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<(), EditError>,
        validate_wire: impl FnOnce(&mut Self) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        // Run the real command and current validation once on a bounded
        // candidate, without copying or changing existing undo history.
        let mut candidate = self.detached();
        edit(&mut candidate)?;
        if candidate.undo.is_empty() {
            return Ok(());
        }
        if candidate.undo.len() != 1 {
            return Err(EditError::InvalidBinding);
        }
        // This path is also used by proof-gated authoring transactions.
        // Check before exposing new bytes, history, or an allocated revision.
        control::validate(candidate.document.body())?;
        prior_text::validate(&candidate.document)?;
        if_v2::validate(&candidate.document)?;
        validate_wire(&mut candidate)?;
        self.document = candidate.document;
        self.removed_declarations = candidate.removed_declarations;
        self.last_issued = candidate.last_issued;
        self.undo.append(&mut candidate.undo);
        Ok(())
    }

    fn dispatch_command(&mut self, command: Command, origin: EditOrigin) -> Result<(), EditError> {
        match command {
            Command::AddVariable {
                workflow,
                revision,
                variable,
            } => {
                self.check_target(&workflow, revision)?;
                self.add_variable(variable)
            }
            Command::InsertAction {
                slot,
                node_id,
                action,
            } => {
                if action.id() == workflow::sort_binding::SORT_ID
                    || workflow::tabular_successor_requires_active_route(
                        action.id(),
                        action.version(),
                    )
                {
                    return Err(EditError::InvalidBinding);
                }
                self.insert(slot, node_id, action, None)
            }
            Command::InsertIf {
                slot,
                node_id,
                condition,
            } => self.insert_container(
                slot,
                Node::If {
                    id: node_id,
                    condition,
                    then_body: Vec::new(),
                    else_body: Vec::new(),
                },
                Vec::new(),
            ),
            Command::InsertIfV2 {
                slot,
                node_id,
                condition,
            } => self.insert_container(
                slot,
                Node::IfV2 {
                    id: node_id,
                    condition,
                    then_body: Vec::new(),
                    else_body: Vec::new(),
                },
                Vec::new(),
            ),
            Command::InsertForEach {
                slot,
                node_id,
                items,
                item,
            } => self.insert_container(
                slot,
                Node::ForEach {
                    id: node_id,
                    items,
                    item: item.id.clone(),
                    cells: Vec::new(),
                    body: Vec::new(),
                },
                vec![item],
            ),
            Command::InsertActionWithLocal {
                slot,
                node_id,
                action,
                variable,
            } => {
                if (variable.ty == Scalar::ExcelSession)
                    != (matches!(action.id(), "excel.create" | "excel.open")
                        && action.version() == 1)
                {
                    return Err(EditError::InvalidScope);
                }
                if (variable.ty == Scalar::WordSession)
                    != (action.id() == workflow::word_session::OPEN_ID
                        && action.version() == workflow::word_session::VERSION)
                {
                    return Err(EditError::InvalidScope);
                }
                if (variable.ty == Scalar::BrowserSession)
                    != (action.id() == workflow::browser::LAUNCH_ID
                        && action.version() == workflow::browser::VERSION)
                {
                    return Err(EditError::InvalidScope);
                }
                // The historical Date Format profile requires an already-declared output.
                if action.id() == workflow::sort_binding::SORT_ID
                    || workflow::tabular_successor_requires_active_route(
                        action.id(),
                        action.version(),
                    )
                    || (action.id(), action.version()) == ("date.format", 1)
                {
                    return Err(EditError::InvalidBinding);
                }
                // These authoring forms require a previously declared output.
                if matches!(
                    (action.id(), action.version()),
                    (
                        "data.extract_json" | FILE_WRITE_TEXT_ID | EXCEL_READ_FILE_ID,
                        1
                    ) | ("data.extract_json", 2)
                        | ("text.join", 1)
                ) || crate::date_ops::DateOperation::from_identity(action.id(), action.version())
                    .is_some()
                    || crate::list_text::ListTextOperation::from_identity(
                        action.id(),
                        action.version(),
                    )
                    .is_some()
                {
                    return Err(EditError::InvalidBinding);
                }
                self.insert(slot, node_id, action, Some(variable))
            }
            Command::WriteStep {
                workflow,
                revision,
                step,
                slot,
                node_id,
                bindings,
                variables,
            } => {
                self.check_target(&workflow, revision)?;
                self.write_step(step, slot, node_id, bindings, &variables)
            }
            Command::SetBinding {
                workflow,
                revision,
                node_id,
                binding,
            } => {
                self.check_target(&workflow, revision)?;
                self.set_binding(node_id, binding)
            }
            Command::EditFields {
                workflow,
                revision,
                edits,
            } => {
                self.check_target(&workflow, revision)?;
                self.edit_fields(edits)
            }
            Command::SetBindingWithLocal {
                workflow,
                revision,
                node_id,
                action,
                version,
                output,
                variable,
            } => {
                self.check_target(&workflow, revision)?;
                self.set_binding_with_local(node_id, action, version, output, variable)
            }
            Command::DeclareWorkflowInput {
                workflow,
                revision,
                variable,
            } => {
                self.check_target(&workflow, revision)?;
                self.declare_workflow_input(variable, None)
            }
            Command::DeclareWorkflowInputWithDefault {
                workflow,
                revision,
                variable,
                value,
            } => {
                self.check_target(&workflow, revision)?;
                self.declare_workflow_input(variable, value)
            }
            Command::RemoveWorkflowInput {
                workflow,
                revision,
                variable,
            } => {
                self.check_target(&workflow, revision)?;
                self.remove_workflow_input(&variable)
            }
            Command::RemoveWorkflowOutput {
                workflow,
                revision,
                variable,
            } => {
                self.check_target(&workflow, revision)?;
                self.remove_workflow_output(&variable)
            }
            Command::DeclareWorkflowOutput {
                workflow,
                revision,
                variable,
            } => {
                self.check_target(&workflow, revision)?;
                self.declare_workflow_output(variable)
            }
            Command::DeleteAction {
                workflow,
                revision,
                scope,
                node_id,
            } => {
                self.check_target(&workflow, revision)?;
                let next = self.next_revision();
                let body = body_at(&mut self.document.body, &scope)?;
                let index = action_index(body, &node_id)?;
                let revision = next?;
                let state = self.last_issued.next()?;
                let node = body.remove(index);
                self.record_edit(
                    revision,
                    state,
                    UndoEntry::Deletion {
                        scope,
                        index,
                        node,
                        locals: Vec::new(),
                    },
                );
                Ok(())
            }
            Command::DeleteIfV2 {
                workflow,
                revision,
                scope,
                node_id,
            } => self.delete_container(&workflow, revision, scope, &node_id, if_v2_index),
            Command::DeleteForEach {
                workflow,
                revision,
                scope,
                node_id,
            } => self.delete_container(&workflow, revision, scope, &node_id, for_each_index),
            Command::InsertControl {
                slot,
                node_id,
                kind,
            } => {
                if node_id == self.document.id || self.document.uses_id(&node_id) {
                    return Err(EditError::DuplicateNode(node_id));
                }
                self.insert_container(slot, Node::Control { id: node_id, kind }, vec![])
            }
            Command::InsertTry {
                slot,
                node_id,
                retry,
            } => self.insert_container(
                slot,
                Node::Try {
                    id: node_id,
                    retry,
                    body: Vec::new(),
                    catch_body: Vec::new(),
                },
                Vec::new(),
            ),
            Command::InsertCall {
                slot,
                node_id,
                subflow,
                inputs,
                outputs,
            } => {
                let (variables, callable) = (&self.document.variables, &self.document.callable);
                subflow::check_call(variables, callable, &subflow, &inputs, &outputs)?;
                let node = Node::Call {
                    id: node_id,
                    subflow,
                    inputs,
                    outputs,
                };
                self.insert_container(slot, node, Vec::new())
            }
            Command::SetCall {
                workflow,
                revision,
                node_id,
                inputs,
                outputs,
            } => {
                self.check_target(&workflow, revision)?;
                self.set_call(node_id, inputs, outputs)
            }
            Command::ExtractSubflow(selection) => self.extract_subflow(&selection),
            Command::SetSubflows {
                workflow,
                revision,
                subflows,
            } => {
                self.check_target(&workflow, revision)?;
                self.set_subflows(subflows, origin)
            }
            Command::DeleteTry {
                workflow,
                revision,
                scope,
                node_id,
            } => self.delete_container(&workflow, revision, scope, &node_id, try_index),
            Command::MoveTry { slot, node_id } => self.move_in_sequence(slot, node_id, try_index),
            Command::DuplicateTry {
                slot,
                node_id,
                nodes,
                items,
            } => self.duplicate_container(slot, &node_id, nodes, items, try_index),
            Command::SetTryRetry {
                workflow,
                revision,
                node_id,
                retry,
            } => {
                self.check_target(&workflow, revision)?;
                self.set_try_retry(node_id, retry)
            }
            Command::DuplicateForEach {
                slot,
                node_id,
                nodes,
                items,
            } => self.duplicate_container(slot, &node_id, nodes, items, for_each_index),
            Command::DuplicateIfV2 {
                slot,
                node_id,
                nodes,
                locals,
            } => self.duplicate_container(slot, &node_id, nodes, locals, if_v2_index),
            Command::SetForEachItems {
                workflow,
                revision,
                node_id,
                items,
            } => {
                self.check_target(&workflow, revision)?;
                self.set_for_each_items(node_id, items)
            }
            Command::RenameForEachItem {
                workflow,
                revision,
                node_id,
                name,
            } => {
                self.check_target(&workflow, revision)?;
                self.rename_for_each_item(&node_id, name)
            }
            Command::RenameVariable {
                workflow,
                revision,
                variable,
                name,
            } => {
                self.check_target(&workflow, revision)?;
                self.rename_variable(&variable, name)
            }
            Command::SetSavedValue {
                workflow,
                revision,
                variable,
                value,
            } => {
                self.check_target(&workflow, revision)?;
                self.set_saved_value(variable, value)
            }
            Command::MoveAction { slot, node_id } => {
                self.move_in_sequence(slot, node_id, action_index)
            }
            Command::MoveIfV2 { slot, node_id } => {
                self.move_in_sequence(slot, node_id, if_v2_index)
            }
            Command::MoveForEach { slot, node_id } => {
                self.move_in_sequence(slot, node_id, for_each_index)
            }
            Command::DeleteSteps {
                workflow,
                revision,
                scope,
                nodes,
            } => {
                self.check_target(&workflow, revision)?;
                self.delete_steps(&scope, &nodes)
            }
            Command::MoveSteps { slot, nodes } => self.move_steps(slot, &nodes),
            Command::RenameStep {
                workflow,
                revision,
                node_id,
                ..
            } => {
                self.check_target(&workflow, revision)?;
                self.rename_step(&node_id)
            }
            Command::SetBlock {
                workflow, revision, ..
            } => {
                self.check_target(&workflow, revision)?;
                self.mark_edit()
            }
            Command::InsertSteps {
                slot,
                steps,
                nodes,
                locals,
            } => self.insert_steps(slot, *steps, nodes, locals),
            Command::Undo => self.undo(),
            Command::SetOrientation(orientation) => {
                self.orientation = orientation;
                Ok(())
            }
        }
    }

    fn validate_new_local(&self, variable: &Variable) -> Result<(), EditError> {
        if variable.scope != Scope::Local {
            return Err(EditError::InvalidScope);
        }
        if !matches!(
            variable.ty,
            Scalar::Text
                | Scalar::Boolean
                | Scalar::Integer
                | Scalar::DataTable
                | Scalar::Json
                | Scalar::List
                | Scalar::Record
                | Scalar::Date
                | Scalar::ExcelSession
                | Scalar::WordSession
                | Scalar::BrowserSession
        ) {
            return Err(EditError::InvalidBinding);
        }
        self.validate_declaration(&variable.id, &variable.name)?;

        Ok(())
    }

    fn push_local(&mut self, variable: Variable) {
        let variables = &mut self.document.variables;
        variables
            .declaration_tokens
            .insert(variable.id.clone(), Arc::new(()));
        variables
            .by_id
            .insert(variable.id.clone(), variables.ordered.len());
        variables.ordered.push(variable);
    }

    fn pop_local(&mut self) -> Result<(), EditError> {
        let variables = &mut self.document.variables;
        let variable = variables.ordered.pop().ok_or(EditError::InvalidScope)?;
        variables.by_id.remove(&variable.id);
        variables.saved.remove(&variable.id);
        variables.declaration_tokens.remove(&variable.id);
        Ok(())
    }

    fn add_variable(&mut self, variable: Variable) -> Result<(), EditError> {
        // An ExcelSession is born with its Create/Open action, never from the
        // generic declaration dialog or from an imported runtime handle.
        if matches!(
            variable.ty,
            Scalar::ExcelSession | Scalar::WordSession | Scalar::BrowserSession
        ) {
            return Err(EditError::InvalidScope);
        }
        self.validate_new_local(&variable)?;
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        self.push_local(variable);
        self.record_edit(revision, state, UndoEntry::VariableAdded);
        Ok(())
    }

    fn insert(
        &mut self,
        slot: InsertionSlot,
        node_id: Id,
        action: Action,
        variable: Option<Variable>,
    ) -> Result<(), EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        if self.document.has_step(&node_id) {
            return Err(EditError::DuplicateNode(node_id));
        }

        let revision = self.next_revision()?;
        // Reject new blank literals without blocking repair of saved drafts.
        let incomplete = match &action {
            Action::Log { message } => message.trim().is_empty(),
            Action::Catalog(node) => {
                node.incomplete_input() || node.new_file_list_folder_is_blank()
            }
        };
        if incomplete {
            return Err(EditError::InvalidBinding);
        }
        action.check_set_text(None)?;
        if let Some(local) = &variable {
            self.validate_new_local(local)?;
            if node_id == local.id
                || !matches!(&action, Action::Catalog(node) if
                    node.bindings().outputs.values().any(|id| id == &local.id))
            {
                return Err(EditError::InvalidBinding);
            }
            action.validate_scope_with_local(&self.document.variables, Some(local))?;
        } else {
            action.validate_scope(&self.document.variables)?;
        }
        let body = body_at(&mut self.document.body, &slot.scope)?;
        let index = slot.index_in(body)?;
        let state = self.last_issued.next()?;
        body.insert(
            index,
            Node::Action {
                id: node_id,
                action,
            },
        );
        let added_locals = usize::from(variable.is_some());
        if let Some(local) = variable {
            self.push_local(local);
        }
        self.record_edit(
            revision,
            state,
            UndoEntry::Insertion {
                scope: slot.scope,
                index,
                added_locals,
            },
        );
        Ok(())
    }

    /// Only on a candidate: a refusal can leave some of the variables.
    fn write_step(
        &mut self,
        step: (&'static str, u32),
        slot: Option<InsertionSlot>,
        node_id: Id,
        bindings: Bindings,
        variables: &[Variable],
    ) -> Result<(), EditError> {
        let types = types_of_written_step(step).ok_or(EditError::InvalidBinding)?;
        let mut candidate = self.detached();
        for variable in variables {
            let takes = |to: &Id| *to == variable.id;
            if !types.contains(&variable.ty) || !bindings.outputs.values().any(takes) {
                return Err(EditError::InvalidBinding);
            }
            candidate.validate_new_local(variable)?;
            candidate.push_local(variable.clone());
        }
        let action = Action::catalog(step.0, step.1, bindings)?;
        if let Some(slot) = slot {
            candidate.insert(slot, node_id, action, None)?;
        } else {
            let Action::Catalog(node) = action else {
                return Err(EditError::InvalidBinding);
            };
            let saved = action_mut(&mut candidate.document.body, &node_id)?;
            if (saved.id(), saved.version()) != step {
                return Err(EditError::InvalidBinding);
            }
            candidate.set_binding(node_id, Binding::Catalog(node))?;
        }
        if candidate.document.body == self.document.body {
            return Ok(());
        }
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        let before = std::mem::replace(&mut self.document, candidate.document);
        self.record_edit(revision, state, UndoEntry::Document(Box::new(before)));
        Ok(())
    }

    /// Declare new tables. Only for a detached copy: a refused table leaves
    /// the ones before it, and nothing is recorded.
    fn declare_tables(&mut self, tables: &[Variable]) -> Result<(), EditError> {
        for table in tables {
            if table.ty != Scalar::DataTable {
                return Err(EditError::InvalidBinding);
            }
            self.validate_new_local(table)?;
            self.push_local(table.clone());
        }
        Ok(())
    }

    /// Insert a step and declare the new tables it writes, with one Undo for
    /// all. Only for a detached copy, as `declare_tables`; the caller has
    /// checked that the step writes them.
    fn insert_with_tables(
        &mut self,
        slot: InsertionSlot,
        node_id: Id,
        action: Action,
        tables: &[Variable],
    ) -> Result<(), EditError> {
        self.declare_tables(tables)?;
        self.insert(slot, node_id, action, None)?;
        if let Some((_, UndoEntry::Insertion { added_locals, .. })) = self.undo.last_mut() {
            *added_locals = tables.len();
        }
        Ok(())
    }

    fn insert_container(
        &mut self,
        slot: InsertionSlot,
        node: Node,
        locals: Vec<Variable>,
    ) -> Result<(), EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        if !slot.scope.is_empty()
            && !matches!(
                node,
                Node::Control { .. }
                    | Node::IfV2 { .. }
                    | Node::ForEach { .. }
                    | Node::Try { .. }
                    | Node::Call { .. }
            )
        {
            return Err(EditError::InvalidScope);
        }
        for (index, item) in locals.iter().enumerate() {
            self.validate_new_local(item)?;
            let same = |other: &Variable| {
                other.id == item.id || other.name.to_lowercase() == item.name.to_lowercase()
            };
            if locals[..index].iter().any(same) {
                return Err(EditError::InvalidVariableName);
            }
        }
        if self.document.has_step(node.id()) {
            return Err(EditError::DuplicateNode(node.id().clone()));
        }
        let revision = self.next_revision()?;
        let body = body_at(&mut self.document.body, &slot.scope)?;
        let index = slot.index_in(body)?;
        let state = self.last_issued.next()?;
        body.insert(index, node);
        let added_locals = locals.len();
        for item in locals {
            self.push_local(item);
        }
        self.record_edit(
            revision,
            state,
            UndoEntry::Insertion {
                scope: slot.scope,
                index,
                added_locals,
            },
        );
        Ok(())
    }

    fn set_try_retry(&mut self, node_id: Id, new: Retry) -> Result<(), EditError> {
        let next = self.next_revision();
        let retry = retry_mut(&mut self.document.body, &node_id)?;
        if *retry == new {
            return Ok(());
        }
        let revision = next?;
        let state = self.last_issued.next()?;
        let previous = std::mem::replace(retry, new);
        self.record_edit(revision, state, UndoEntry::TryRetry { node_id, previous });
        Ok(())
    }

    fn set_call(
        &mut self,
        node_id: Id,
        inputs: BTreeMap<Id, Input>,
        outputs: BTreeMap<Id, Id>,
    ) -> Result<(), EditError> {
        let node = all_nodes(&self.document.body).find(|node| node.id() == &node_id);
        let Some(Node::Call { subflow, .. }) = node else {
            return Err(EditError::InvalidScope);
        };
        let (variables, callable) = (&self.document.variables, &self.document.callable);
        subflow::check_call(variables, callable, subflow, &inputs, &outputs)?;
        let next = self.next_revision();
        let (now_inputs, now_outputs) = call_mut(&mut self.document.body, &node_id)?;
        if *now_inputs == inputs && *now_outputs == outputs {
            return Ok(());
        }
        let revision = next?;
        let state = self.last_issued.next()?;
        let inputs = std::mem::replace(now_inputs, inputs);
        let outputs = std::mem::replace(now_outputs, outputs);
        let entry = UndoEntry::Call {
            node_id,
            inputs,
            outputs,
        };
        self.record_edit(revision, state, entry);
        Ok(())
    }

    fn set_subflows(
        &mut self,
        subflows: Vec<Subflow>,
        origin: EditOrigin,
    ) -> Result<(), EditError> {
        // A retained or externally supplied draft may predate the reservation.
        // Redo releases only the IDs reserved by Undo of that exact edit.
        let scope = |flow: Option<&Subflow>, id: &Id| {
            let variables = &flow?.document.variables;
            variables
                .by_id
                .get(id)
                .map(|at| variables.ordered[*at].scope)
        };
        // Preserve binding diagnostics for missing or incompatible ports
        // before testing the identity of otherwise valid declarations.
        let changed = self.document.with_subflows(subflows)?;
        // Port IDs are unique across the workflow. Live and copied Calls
        // both depend on the declaration behind each mapped key.
        let mut mapped = HashSet::new();
        for body in std::iter::once(self.document.body())
            .chain(self.document.subflows().iter().map(|s| s.document.body()))
        {
            for node in all_nodes(body) {
                if let Node::Call {
                    inputs, outputs, ..
                } = node
                {
                    mapped.extend(inputs.keys().chain(outputs.keys()));
                }
            }
        }
        let copied = self.copied_call_variables.lock().unwrap();
        for subflow in changed.subflows() {
            let current = self.document.subflow(subflow.document.id());
            for variable in subflow.document.variables() {
                let previous = scope(current, &variable.id);
                // A retained draft can Undo and redeclare the same port
                // while the parent still has the original. Only Redo can
                // replay a transition from a different declaration or scope.
                if (previous.is_none() && self.removed_declarations.contains(&variable.id))
                    || (origin != EditOrigin::Redo
                        && matches!(variable.scope, Scope::Input | Scope::Output)
                        && (mapped.contains(&variable.id) || copied.ports.contains(&variable.id))
                        && current.is_some_and(|old| {
                            previous.is_some()
                                && (previous != Some(variable.scope)
                                    || !Arc::ptr_eq(
                                        &old.document.variables.declaration_tokens[&variable.id],
                                        &subflow.document.variables.declaration_tokens
                                            [&variable.id],
                                    ))
                        }))
                {
                    return Err(EditError::InvalidId);
                }
            }
        }
        if changed == self.document {
            return Ok(());
        }
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        // Undo can restore an older Local with the same ID as a copied port.
        // Retire it again on removal, but allow reuse of unrelated locals.
        for subflow in self.document.subflows() {
            let next = changed.subflow(subflow.document.id());
            for port in subflow.document.variables() {
                if scope(next, &port.id).is_none()
                    && (matches!(port.scope, Scope::Input | Scope::Output)
                        || copied.ports.contains(&port.id))
                {
                    self.removed_declarations.insert(port.id.clone());
                }
            }
        }
        drop(copied);
        let before = std::mem::replace(&mut self.document, changed);
        self.record_edit(revision, state, UndoEntry::Document(Box::new(before)));
        Ok(())
    }

    fn move_in_sequence(
        &mut self,
        slot: InsertionSlot,
        node_id: Id,
        source_index: fn(&[Node], &Id) -> Result<usize, EditError>,
    ) -> Result<(), EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        let next = self.next_revision();
        // Look up the exact source kind as a direct sibling, never in another
        // arm. The enclosing transaction validates whole-workflow facts.
        let body = body_at(&mut self.document.body, &slot.scope)?;
        let from = source_index(body, &node_id)?;
        let gap = slot.index_in(body)?;
        let to = gap - usize::from(from < gap);
        if from == to {
            return Ok(());
        }
        let revision = next?;
        let state = self.last_issued.next()?;
        move_sibling(body, from, to);
        self.record_edit(
            revision,
            state,
            UndoEntry::Move {
                scope: slot.scope,
                from,
                to,
            },
        );
        Ok(())
    }

    fn check_target(&self, workflow: &Id, revision: u64) -> Result<(), EditError> {
        if workflow != &self.document.id {
            return Err(EditError::WrongWorkflow);
        }
        if revision != self.document.revision {
            return Err(EditError::StaleRevision {
                expected: revision,
                actual: self.document.revision,
            });
        }
        Ok(())
    }

    fn set_binding(&mut self, node_id: Id, binding: Binding) -> Result<(), EditError> {
        let next_revision = self.next_revision();
        if let Binding::Condition(value) = binding {
            let condition = condition_mut(&mut self.document.body, &node_id)?;
            if *condition == value {
                return Ok(());
            }
            let revision = next_revision?;
            let state = self.last_issued.next()?;
            let previous = std::mem::replace(condition, value);
            self.record_edit(revision, state, UndoEntry::Condition { node_id, previous });
            return Ok(());
        }
        if let Binding::ConditionV2(value) = binding {
            let condition = condition_v2_mut(&mut self.document.body, &node_id)?;
            if *condition == value {
                return Ok(());
            }
            let revision = next_revision?;
            let state = self.last_issued.next()?;
            let previous = std::mem::replace(condition, value);
            self.record_edit(
                revision,
                state,
                UndoEntry::ConditionV2 { node_id, previous },
            );
            return Ok(());
        }
        let action = action_mut(&mut self.document.body, &node_id)?;
        let candidate = action.edited(binding)?;
        candidate.validate_scope(&self.document.variables)?;
        if *action == candidate {
            return Ok(());
        }
        let revision = next_revision?;
        let state = self.last_issued.next()?;
        let previous = std::mem::replace(action, candidate);
        self.record_edit(revision, state, UndoEntry::Binding { node_id, previous });
        Ok(())
    }

    fn undo(&mut self) -> Result<(), EditError> {
        if !self.document.has_excel_session_local()
            && !self.document.has_word_session_local()
            && !self.document.has_browser_session_local()
        {
            return self.undo_valid_history_entry();
        }
        // Replay only one history entry on a detached candidate, not the
        // existing stack. A refusal must preserve both bytes and history.
        let entry = self.undo.last().ok_or(EditError::NothingToUndo)?.clone();
        let mut candidate = self.detached();
        candidate.undo.push(entry);
        candidate.undo_valid_history_entry()?;
        workflow::excel_session_lifecycle::check_excel_sessions(candidate.document())
            .map_err(EditError::ExcelSession)?;
        workflow::word_session_lifecycle::validate_word_sessions(candidate.document())?;
        workflow::browser::validate_browser_sessions(candidate.document())?;
        self.document = candidate.document;
        self.removed_declarations = candidate.removed_declarations;
        self.undo.pop();
        Ok(())
    }

    fn undo_valid_history_entry(&mut self) -> Result<(), EditError> {
        let (_, entry) = self.undo.last().ok_or(EditError::NothingToUndo)?;
        let revision = self.next_revision()?;
        match entry {
            UndoEntry::OutputMadeLocal { index } => {
                self.document.variables.ordered[*index].scope = Scope::Output;
            }
            UndoEntry::VariableRemoved {
                index,
                variable,
                saved,
            } => {
                let variables = &mut self.document.variables;
                self.removed_declarations.remove(&variable.id);
                variables.ordered.insert(*index, variable.clone());
                variables.reindex();
                variables.keep(&variable.id, saved.clone());
            }
            UndoEntry::VariableAdded => {
                self.pop_local()?;
            }
            UndoEntry::Insertion {
                scope,
                index,
                added_locals,
            } => {
                // Reversing edits in order restores the sequence and index of each entry.
                body_at(&mut self.document.body, scope)?.remove(*index);
                for _ in 0..*added_locals {
                    self.pop_local()?;
                }
            }
            UndoEntry::Deletion {
                scope,
                index,
                node,
                locals,
            } => {
                body_at(&mut self.document.body, scope)?.insert(*index, node.clone());
                if !locals.is_empty() {
                    self.document.variables.restore_loop_locals(locals);
                }
            }
            UndoEntry::Move { scope, from, to } => {
                move_sibling(body_at(&mut self.document.body, scope)?, *to, *from);
            }
            UndoEntry::Condition { node_id, previous } => {
                *condition_mut(&mut self.document.body, node_id)? = *previous;
            }
            UndoEntry::ConditionV2 { node_id, previous } => {
                condition_v2_mut(&mut self.document.body, node_id)?.clone_from(previous);
            }
            UndoEntry::TryRetry { node_id, previous } => {
                *retry_mut(&mut self.document.body, node_id)? = *previous;
            }
            UndoEntry::Call {
                node_id,
                inputs,
                outputs,
            } => {
                let (now_inputs, now_outputs) = call_mut(&mut self.document.body, node_id)?;
                now_inputs.clone_from(inputs);
                now_outputs.clone_from(outputs);
            }
            UndoEntry::Document(before) => {
                // A document edit can retire a declaration inside a subflow
                // without using the dedicated removal command. Keep its ID
                // reserved after Undo so a reopened subflow cannot make an old
                // copied call bind to a distinct declaration with the same ID.
                let before_ids: HashSet<_> = before
                    .variables()
                    .iter()
                    .chain(
                        before
                            .subflows()
                            .iter()
                            .flat_map(|subflow| subflow.document.variables().iter()),
                    )
                    .map(|variable| &variable.id)
                    .collect();
                // Undo restores the original subflow declarations, including
                // locals reserved by undoing a later Apply.
                for subflow in before.subflows() {
                    for variable in subflow.document.variables() {
                        self.removed_declarations.remove(&variable.id);
                    }
                }
                for variable in self
                    .document
                    .subflows()
                    .iter()
                    .flat_map(|subflow| subflow.document.variables())
                {
                    if !before_ids.contains(&variable.id) {
                        self.removed_declarations.insert(variable.id.clone());
                    }
                }
                self.document = (**before).clone();
            }
            UndoEntry::ForEachItems { node_id, previous } => {
                loop_edit::for_each_items_mut(&mut self.document.body, node_id)?
                    .clone_from(previous);
            }
            UndoEntry::LoopRows {
                node_id,
                items,
                cells,
                variables,
            } => {
                let (now_items, now_cells) = loop_edit::rows_mut(&mut self.document.body, node_id)?;
                now_items.clone_from(items);
                now_cells.clone_from(cells);
                self.document.variables.clone_from(variables);
            }
            UndoEntry::VariableName { index, previous } => {
                self.document
                    .variables
                    .ordered
                    .get_mut(*index)
                    .ok_or(EditError::InvalidScope)?
                    .name
                    .clone_from(previous);
            }
            UndoEntry::SavedValue { variable, previous } => {
                self.document.variables.keep(variable, previous.clone());
            }
            UndoEntry::Binding { node_id, previous } => {
                action_mut(&mut self.document.body, node_id)?.clone_from(previous);
            }
            UndoEntry::Fields { previous } => {
                // Check all targets before touching the first one.
                for (node_id, _) in previous {
                    action_mut(&mut self.document.body, node_id)?;
                }
                for (node_id, action) in previous {
                    action_mut(&mut self.document.body, node_id)?.clone_from(action);
                }
            }
            UndoEntry::BindingWithLocal {
                node_id,
                previous,
                local_id,
            } => {
                // Later edits/declarations were already undone. Never restore
                // a binding while removing the wrong declaration.
                if self
                    .document
                    .variables
                    .ordered
                    .last()
                    .map(|local| &local.id)
                    != Some(local_id)
                {
                    return Err(EditError::InvalidScope);
                }
                action_mut(&mut self.document.body, node_id)?.clone_from(previous);
                self.pop_local()?;
            }
        }
        self.document.revision = revision;
        self.reconcile_copied_callers();
        self.undo.pop();
        Ok(())
    }

    fn declare_workflow_input(
        &mut self,
        variable: Variable,
        value: Option<SavedValue>,
    ) -> Result<(), EditError> {
        if variable.scope != Scope::Input {
            return Err(EditError::InvalidScope);
        }
        if !WORKFLOW_INPUT_TYPES.contains(&variable.ty) {
            return Err(EditError::InvalidBinding);
        }
        let Some(value) = value else {
            return self.declare(variable);
        };
        value.check_for(&variable)?;
        let id = variable.id.clone();
        self.declare(variable)?;
        self.document.variables.saved.insert(id, value);
        Ok(())
    }

    fn declare_workflow_output(&mut self, variable: Variable) -> Result<(), EditError> {
        // Session handles cannot leave their owning workflow.
        if variable.scope != Scope::Output
            || matches!(
                variable.ty,
                Scalar::ExcelSession | Scalar::WordSession | Scalar::BrowserSession
            )
        {
            return Err(EditError::InvalidScope);
        }
        self.declare(variable)
    }

    fn declare(&mut self, variable: Variable) -> Result<(), EditError> {
        self.validate_declaration(&variable.id, &variable.name)?;
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        self.push_local(variable);
        self.record_edit(revision, state, UndoEntry::VariableAdded);
        Ok(())
    }

    /// An allocator must also skip declarations removed in this editing session.
    pub fn can_allocate_declaration_id(&self, id: &Id) -> bool {
        id != self.document.id()
            && !self.removed_declarations.contains(id)
            && !self.document.uses_id(id)
    }

    fn validate_declaration(&self, id: &Id, display_name: &str) -> Result<(), EditError> {
        if !self.can_allocate_declaration_id(id) {
            return Err(EditError::InvalidId);
        }
        self.validate_variable_name(display_name, None)
    }

    // Apply authoring rules only to new or renamed declarations. Keep v1 imports lossless.
    fn validate_variable_name(
        &self,
        display_name: &str,
        renamed: Option<&Id>,
    ) -> Result<(), EditError> {
        let name = display_name.trim();
        if name.is_empty() || name != display_name || name.chars().any(char::is_control) {
            return Err(EditError::InvalidVariableName);
        }
        let folded = name.to_lowercase();
        if self
            .document
            .variables()
            .iter()
            .any(|v| Some(&v.id) != renamed && v.name.trim().to_lowercase() == folded)
        {
            return Err(EditError::InvalidVariableName);
        }
        Ok(())
    }

    fn next_revision(&self) -> Result<u64, EditError> {
        self.document
            .revision
            .checked_add(1)
            .ok_or(EditError::RevisionExhausted)
    }
}

impl InsertionSlot {
    fn index_in(&self, body: &[Node]) -> Result<usize, EditError> {
        let index = match &self.left {
            Some(left) => {
                body.iter()
                    .position(|node| node.id() == left)
                    .ok_or(EditError::InvalidAnchors)?
                    + 1
            }
            None => 0,
        };
        if body.get(index).map(Node::id) != self.right.as_ref() {
            return Err(EditError::InvalidAnchors);
        }

        Ok(index)
    }
}

/// A step without steps inside it.
fn action_index(body: &[Node], node_id: &Id) -> Result<usize, EditError> {
    body.iter()
        .position(
            |node| matches!(node, Node::Control { id, .. } | Node::Action { id, .. } | Node::Call { id, .. } if id == node_id),
        )
        .ok_or(EditError::InvalidScope)
}

fn if_v2_index(body: &[Node], node_id: &Id) -> Result<usize, EditError> {
    body.iter()
        .position(|node| matches!(node, Node::IfV2 { id, .. } if id == node_id))
        .ok_or(EditError::InvalidScope)
}

fn for_each_index(body: &[Node], node_id: &Id) -> Result<usize, EditError> {
    body.iter()
        .position(|node| matches!(node, Node::ForEach { id, .. } if id == node_id))
        .ok_or(EditError::InvalidScope)
}

fn try_index(body: &[Node], node_id: &Id) -> Result<usize, EditError> {
    body.iter()
        .position(|node| matches!(node, Node::Try { id, .. } if id == node_id))
        .ok_or(EditError::InvalidScope)
}

fn move_sibling(body: &mut Vec<Node>, from: usize, to: usize) {
    let node = body.remove(from);
    body.insert(to, node);
}

fn action_mut<'a>(body: &'a mut [Node], node_id: &Id) -> Result<&'a mut Action, EditError> {
    match node_mut(body, node_id)? {
        Node::Action { action, .. } => Ok(action),
        _ => Err(EditError::InvalidBinding),
    }
}

fn condition_mut<'a>(body: &'a mut [Node], node_id: &Id) -> Result<&'a mut bool, EditError> {
    match node_mut(body, node_id)? {
        Node::If { condition, .. } => Ok(condition),
        _ => Err(EditError::InvalidBinding),
    }
}

type CallValues<'a> = (&'a mut BTreeMap<Id, Input>, &'a mut BTreeMap<Id, Id>);

fn call_mut<'a>(body: &'a mut [Node], node_id: &Id) -> Result<CallValues<'a>, EditError> {
    match node_mut(body, node_id)? {
        Node::Call {
            inputs, outputs, ..
        } => Ok((inputs, outputs)),
        _ => Err(EditError::InvalidBinding),
    }
}

fn retry_mut<'a>(body: &'a mut [Node], node_id: &Id) -> Result<&'a mut Retry, EditError> {
    match node_mut(body, node_id)? {
        Node::Try { retry, .. } => Ok(retry),
        _ => Err(EditError::InvalidBinding),
    }
}

fn condition_v2_mut<'a>(
    body: &'a mut [Node],
    node_id: &Id,
) -> Result<&'a mut IfV2Condition, EditError> {
    match node_mut(body, node_id)? {
        Node::IfV2 { condition, .. } => Ok(condition),
        _ => Err(EditError::InvalidBinding),
    }
}

fn node_mut<'a>(body: &'a mut [Node], node_id: &Id) -> Result<&'a mut Node, EditError> {
    let mut pending: Vec<_> = body.iter_mut().collect();
    while let Some(node) = pending.pop() {
        if node.id() == node_id {
            return Ok(node);
        }
        if let Node::ForEach { body, .. } = node {
            pending.extend(body);
        } else if let Node::Try {
            body, catch_body, ..
        } = node
        {
            pending.extend(body);
            pending.extend(catch_body);
        } else if let Some((then_body, else_body)) = node.if_branches_mut() {
            pending.extend(then_body);
            pending.extend(else_body);
        }
    }
    Err(EditError::InvalidBinding)
}

fn all_nodes(body: &[Node]) -> impl Iterator<Item = &Node> {
    let mut pending: Vec<_> = body.iter().collect();
    std::iter::from_fn(move || {
        let node = pending.pop()?;
        pending.extend(node.children());
        Some(node)
    })
}

fn body_at<'a>(
    mut body: &'a mut Vec<Node>,
    scope: &[BranchStep],
) -> Result<&'a mut Vec<Node>, EditError> {
    for step in scope {
        let parent = body
            .iter_mut()
            .find(|node| node.id() == &step.parent)
            .ok_or(EditError::InvalidScope)?;
        body = parent
            .branch_mut(step.branch)
            .ok_or(EditError::InvalidScope)?;
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structural_edits_preflight_both_counters_and_only_allocate_on_change() {
        let id = |s: &str| Id::new(s).unwrap();
        let body = ["a", "b"]
            .map(|s| Node::Action {
                id: id(s),
                action: Action::Log { message: s.into() },
            })
            .to_vec();
        for (revision, last, error) in [
            (u64::MAX, 0, EditError::RevisionExhausted),
            (0, u64::MAX, EditError::HistoryExhausted),
        ] {
            let document = WorkflowDocument::new(id("flow"), revision, body.clone()).unwrap();
            let mut editor = EditorSession::new(document.clone());
            editor.last_issued = HistoryStateId(last);
            let mov = |left, right| Command::MoveAction {
                slot: InsertionSlot {
                    workflow: id("flow"),
                    revision,
                    scope: vec![],
                    left,
                    right,
                },
                node_id: id("a"),
            };
            editor.dispatch(mov(None, Some(id("a")))).unwrap();
            editor.dispatch(mov(Some(id("a")), Some(id("b")))).unwrap();
            for command in [
                mov(Some(id("b")), None),
                Command::DeleteAction {
                    workflow: id("flow"),
                    revision,
                    scope: vec![],
                    node_id: id("a"),
                },
            ] {
                assert_eq!(editor.dispatch(command), Err(error.clone()));
                assert_eq!(editor.document(), &document);
                assert_eq!(editor.last_issued, HistoryStateId(last));
                assert!(!editor.can_undo());
            }
        }
    }

    #[test]
    fn exhausted_history_refuses_edits_but_allows_no_op_and_undo() {
        let workflow = Id::new("flow").unwrap();
        let node_id = Id::new("log").unwrap();
        let mut editor =
            EditorSession::new(WorkflowDocument::new(workflow.clone(), 0, vec![]).unwrap());
        let insert = |revision| Command::InsertAction {
            slot: InsertionSlot {
                workflow: workflow.clone(),
                revision,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: node_id.clone(),
            action: Action::Log {
                message: "first".into(),
            },
        };
        let bind = |value: &str| Command::SetBinding {
            workflow: workflow.clone(),
            revision: 1,
            node_id: node_id.clone(),
            binding: Binding::LogMessage(value.into()),
        };
        let root = editor.history_state();
        editor.last_issued = HistoryStateId(u64::MAX - 1);
        editor.dispatch(insert(0)).unwrap();
        let saved = editor.document().clone();
        editor.dispatch(bind("first")).unwrap();
        assert_eq!(
            editor.dispatch(bind("second")),
            Err(EditError::HistoryExhausted)
        );
        assert_eq!(editor.history_state(), HistoryStateId(u64::MAX));
        assert_eq!(editor.document(), &saved);
        assert_eq!(editor.undo_depth(), 1);

        editor.dispatch(Command::Undo).unwrap();
        assert_eq!(editor.dispatch(insert(2)), Err(EditError::HistoryExhausted));
        assert_eq!(editor.history_state(), root);
        assert_eq!(editor.document().revision(), 2);
        assert!(editor.document().body().is_empty());
        assert!(!editor.can_undo());
    }
}
