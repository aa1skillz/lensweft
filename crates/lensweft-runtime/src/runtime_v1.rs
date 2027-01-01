//! Revision-bound workflow coordination. Nothing in this module opens a file,
//! dispatches a plugin, or persists progress. The caller owns the immutable wire capture and its run generation.
use crate::portable_date::Error as DateError;
use crate::portable_text::{Error as TextError, MAX_TEXT_BYTES};
mod ask;
mod operation;
use operation::Operation;
mod date_derived;
mod extract_json;
mod first_rows;
mod formula;
mod join_text;
mod list_text;
mod preview;
mod python;
pub use lensweft_script::python::{VIRTUAL_ENV_EN, VIRTUAL_ENV_VI};
#[cfg(windows)]
pub use python::PinnedPython;
pub use python::{
    python_examples, python_needs, run_python, run_with_python, ConfirmedPython, PythonDispatch,
    PythonFailure, PythonHost, PythonInterpreter, PythonLimits, PythonMode, PythonNeed, PythonPart,
    PythonRun, PYTHON_NOTICE_EN, PYTHON_NOTICE_VI,
};
mod regex_sample;
mod script;
mod set_scalar;
mod set_text;
mod stepwise;
mod structured;
pub use first_rows::{
    CompareColumnKind, CompareColumnPlace, CompareColumnProblem, CompareSide, DuplicateKeyRows,
    FirstRows, ShortText, StepRows, MAX_FIRST_ROWS_BYTES,
};
pub use formula::evaluate_formula;
pub use preview::StepPreview;
pub use regex_sample::{
    preview_regex_sample, RegexSampleError, MAX_REGEX_SAMPLE_PATTERN_BYTES,
    MAX_REGEX_SAMPLE_TEXT_BYTES,
};
pub(crate) mod comparison_snapshot;
mod reads;
mod recipe;
mod registry;
pub(crate) mod table;
mod text_compare;
mod text_transform;
mod web;
use crate::{
    csv::{DataTable, Row},
    limits::{Excess, Quantity, MAX_RUN_DATA},
    ReadError,
};
pub use ask::{Asked, Person, Question};
use lensweft_editor::{
    workflow::{
        column_identity::saved::decode_for_run,
        typed_table::{CellCompare, RuleValue},
        JsonValue, OpenedWorkflow, MAX_WORKFLOW_BYTES,
    },
    Action, Branch, Control, Date, Id, IfV2Condition, Input, Node, Retry, Scalar, Scope, Subflow,
    Variable, WorkflowDocument,
};
pub use lensweft_script::{Problem as ScriptProblem, Runner as ScriptRunner};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use reads::InCall;
pub use reads::{
    chosen_workbook_sheets, file_needs, table_header, table_path, Access, FileClaim, FileHost,
    FileInfo, FileNeed, FileRead, FileVersion, NeededPath, NoFiles, ReadCheck, ReadPlace, RunKey,
    TableHeader,
};
pub use registry::{
    is_supported, is_supported_control, needs_host, needs_person, needs_python, needs_script,
    needs_web,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{mpsc::SyncSender, Arc};
use std::time::{Duration, Instant};
pub use stepwise::{Halt, Held, Stepper};
use structured::{MemoryStructured, StructuredOutput};
pub use table::suggest;
pub use table::{
    column_summary, view_order, ColumnSummary, Columns, ViewOrder, ViewOrderError, SUMMARY_BARS,
    SUMMARY_EXAMPLES,
};
pub use web::{
    address as web_address, web_needs, ConfirmedWeb, WebClaim, WebGet, WebHost, WebNeed,
    WebProblem, WebRead, WebRefusal, DEFAULT_WEB_SECONDS, MAX_ANSWER_BYTES, MAX_WEB_SECONDS,
};

const MAX_NODES: usize = 256;
pub const MAX_LOOP_ITEMS: usize = 1_000;
/// Counts each visited node and each iteration, even with an empty body.
/// Bounds both nested expansion and the value-free terminal trace.
pub const MAX_EXECUTED_STEPS: usize = 10_000;
const MAX_DEPTH: usize = lensweft_editor::MAX_CONTROL_DEPTH;
/// Every value of a run except its tables and the contents of files.
const MAX_RUN_BYTES: usize = 64 * 1024;
/// The longest a run may take when its host allows waits, waits included.
pub const MAX_RUN_TIME: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_LOG_ENTRIES: usize = 128;
const MAX_LOG_ENTRY_BYTES: usize = MAX_TEXT_BYTES;
const MAX_LOG_BYTES: usize = 64 * 1024;

pub enum Value {
    Text(String),
    /// Text that names a file. Never permission to open it.
    FilePath(String),
    /// Text that names a folder. Never permission to look into it.
    FolderPath(String),
    Boolean(bool),
    Integer(i64),
    Date(Date),
    /// Bounded, output-only structured data produced by the admitted Parse JSON action.
    Json(JsonValue),
    /// Ordered Text parts produced by the admitted Split action.
    ListText(Vec<String>),
    /// A whole table read or produced by a step.
    Table(DataTable),
    /// Named facts about a file, in a fixed order.
    Record(Vec<(&'static str, Value)>),
}

impl Value {
    fn kind(&self) -> Scalar {
        match self {
            Self::Text(_) => Scalar::Text,
            Self::FilePath(_) => Scalar::FilePath,
            Self::FolderPath(_) => Scalar::FolderPath,
            Self::Boolean(_) => Scalar::Boolean,
            Self::Integer(_) => Scalar::Integer,
            Self::Date(_) => Scalar::Date,
            Self::Json(_) => Scalar::Json,
            Self::ListText(_) => Scalar::List,
            Self::Table(_) => Scalar::DataTable,
            Self::Record(_) => Scalar::Record,
        }
    }

    /// The same value once more, for a Try that may have to put it back.
    fn copy(&self) -> Self {
        match self {
            Self::Text(text) => Self::Text(text.clone()),
            Self::FilePath(path) => Self::FilePath(path.clone()),
            Self::FolderPath(path) => Self::FolderPath(path.clone()),
            Self::Boolean(value) => Self::Boolean(*value),
            Self::Integer(value) => Self::Integer(*value),
            Self::Date(value) => Self::Date(*value),
            Self::Json(value) => Self::Json(value.clone()),
            Self::ListText(parts) => Self::ListText(parts.clone()),
            // The rows are shared, so this copies no cell.
            Self::Table(table) => Self::Table(DataTable {
                columns: table.columns.clone(),
                kinds: table.kinds.clone(),
                rows: table.rows.clone(),
            }),
            Self::Record(facts) => {
                let facts = facts.iter().map(|(name, value)| (*name, value.copy()));
                Self::Record(facts.collect())
            }
        }
    }

    /// Structured values are produced, never admitted by the host as inputs.
    fn host_bytes(&self) -> Option<usize> {
        match self {
            Self::Text(text) | Self::FilePath(text) | Self::FolderPath(text) => Some(text.len()),
            Self::Boolean(_) => Some(1),
            Self::Integer(_) => Some(8),
            Self::Date(_) => Some(Date::WIRE_LEN),
            Self::Json(_) | Self::ListText(_) | Self::Table(_) | Self::Record(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub workflow: &'a [u8],
    /// Captured by the host alongside the wire, never supplied by the document.
    pub workflow_id: &'a Id,
    pub revision: u64,
    pub revision_hash: [u8; 32],
    /// Monotonic, non-reused generation owned by the Studio visit.
    pub generation: u64,
    pub inputs: &'a HashMap<Id, Value>,
    pub control: &'a WaitControl,
    /// The host's original monotonic deadline. The engine may shorten it.
    pub deadline: Deadline,
}

/// What a workflow file cannot carry and a step still needs. The default gives
/// nothing, so a step that needs it is refused before any step runs.
#[derive(Clone, Copy)]
pub struct Host<'a> {
    /// Names of the columns that this workflow's table steps saved without one.
    pub columns: &'a Columns,
    /// The files the user confirmed for this very run.
    pub files: &'a dyn FileHost,
    /// The day of today where the user is, for the whole run. A run that needs
    /// it and has none is refused before any step.
    pub today: Option<Date>,
    /// Shows the questions of a run. A run that has one and has nobody to ask is
    /// refused before any step, and so is every preview.
    pub person: Option<&'a dyn Person>,
    /// The servers that the user confirmed for this very run. A run that asks one
    /// is refused before any step without it, and so is every preview.
    pub web: Option<&'a dyn WebHost>,
    /// Runs the scripts of a workflow, which have no rights. A run that has one is
    /// refused before any step without it. A preview may run them.
    pub script: Option<&'a ScriptRunner>,
    /// Looks at the run between its steps. Without one it never waits there, and a
    /// preview never does.
    pub stepper: Option<&'a dyn Stepper>,
}

impl Default for Host<'_> {
    fn default() -> Self {
        Self {
            columns: &[],
            files: &NoFiles,
            today: None,
            person: None,
            web: None,
            script: None,
            stepper: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    StaleRevision,
    InvalidWorkflow,
    UnsupportedAction,
    /// The step is supported, but not with a value in this optional field.
    /// `RunReport::rejected_node` names the step.
    UnsupportedOption(&'static str),
    InvalidBinding,
    MissingValue,
    Limit,
    /// The result of this step, or all data of the run with it, is larger than
    /// a run may hold.
    OverLimit(Excess),
    LoopItemLimit,
    ExecutedStepLimit,
    EmptyPattern,
    /// Neither the step nor the host has a name for a column identity that this
    /// step saved.
    UnknownColumn,
    /// The table has no Text column with the name this step uses.
    /// `RunReport::refused_column` is that name.
    MissingColumn,
    /// The result would have two columns with one name.
    ColumnCollision,
    /// A Group works out something from a cell that is no such number or date,
    /// and it does not pass over these. `RunReport::cells` counts them for this
    /// step, and `RunReport::refused_column` is the first such column.
    UnfitCell,
    /// A rule of an If reads this value as a number or a date and it is none.
    /// `RunReport::refused_variable` names it.
    UnfitValue,
    /// A calculation would divide by 0. `RunReport::refused_variable` names the
    /// variable, but a formula can have worked the 0 out.
    ZeroDivisor,
    /// A formula gives a number or a day outside of what a run can hold.
    OutOfRange,
    /// No row fits the rules of a Lookup that needs one.
    NoRow,
    /// More than one row fits the rules of a Lookup that takes only one.
    SeveralRows,
    /// A step needs the day of today and the host did not say it.
    NoDate,
    /// A step asks the person and nothing can show the question now.
    NoPerson,
    /// This file could not be read. `ReadError::Denied` means nobody granted it.
    File(ReadError),
    /// A step could not read from a server.
    Web(WebProblem),
    /// This computer has nothing that runs the scripts of a workflow.
    NoScripts,
    /// A script failed, or gave back something else than its step says.
    /// `RunReport::script_problem` tells what.
    Script,
    /// A Join found a key twice: version 1 on any side, version 2 in the right
    /// table where a row of the left one needs it.
    DuplicateKey,
    /// A Try has this step in its body and would run it more than once. It may
    /// only do that with steps that change nothing and ask nobody.
    NotRepeatable,
    /// An authored business exception ended the workflow without outputs.
    BusinessException,
    /// The waits that every run must pass leave no time under `MAX_RUN_TIME`.
    /// `RunReport::rejected_node` is the wait that reaches it.
    WaitsTooLong,
    Wait(WaitError),
}

impl From<Excess> for Failure {
    fn from(excess: Excess) -> Self {
        Self::OverLimit(excess)
    }
}

impl From<TextError> for Failure {
    fn from(err: TextError) -> Self {
        match err {
            TextError::Unsupported => Self::UnsupportedAction,
            TextError::TooLarge | TextError::TooManyParts => Self::Limit,
            TextError::EmptyPattern => Self::EmptyPattern,
            TextError::Wait(reason) => Self::Wait(reason),
            _ => Self::InvalidBinding,
        }
    }
}

impl From<DateError> for Failure {
    fn from(err: DateError) -> Self {
        match err {
            DateError::Unsupported => Self::UnsupportedAction,
            DateError::UnsupportedOption(key) => Self::UnsupportedOption(key),
            DateError::TooLarge => Self::Limit,
            DateError::Wait(reason) => Self::Wait(reason),
            _ => Self::InvalidBinding,
        }
    }
}

impl Failure {
    /// Whether a Try can go on after it: a step could not do its work with what
    /// it was given. The end of the whole run, a permission that nobody gave, and
    /// a workflow that is wrong itself are never passed over.
    fn can_be_caught(self) -> bool {
        match self {
            Self::File(error) => !matches!(
                error,
                ReadError::Denied | ReadError::OutsideFolder | ReadError::Wait(_)
            ),
            Self::Web(problem) => problem.can_be_caught(),
            Self::InvalidBinding
            | Self::Limit
            | Self::OverLimit(_)
            | Self::LoopItemLimit
            | Self::EmptyPattern
            | Self::MissingColumn
            | Self::ColumnCollision
            | Self::UnfitCell
            | Self::UnfitValue
            | Self::ZeroDivisor
            | Self::OutOfRange
            | Self::NoRow
            | Self::SeveralRows
            | Self::DuplicateKey
            | Self::Script => true,
            Self::StaleRevision
            | Self::InvalidWorkflow
            | Self::UnsupportedAction
            | Self::UnsupportedOption(_)
            | Self::MissingValue
            | Self::ExecutedStepLimit
            | Self::UnknownColumn
            | Self::NoDate
            | Self::NoPerson
            | Self::NoScripts
            | Self::NotRepeatable
            | Self::BusinessException
            | Self::WaitsTooLong
            | Self::Wait(_) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Terminal {
    /// An authored Stop ended this workflow. No external stop was issued.
    WorkflowStopped,
    Succeeded,
    Rejected(Failure),
    Failed(Failure),
    Stopped,
    Cancelled,
    TimedOut,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Started,
    Completed,
    Selected(Branch),
    /// One-based request number, maximum requests, rows read so far.
    WebPage {
        number: usize,
        max: usize,
        rows: usize,
    },
    /// One-based position in the loop's entry snapshot. No item payload.
    Iteration {
        number: usize,
        total: usize,
    },
    /// A Try begins its body, this time of at most `total`.
    Attempt {
        number: usize,
        total: usize,
    },
}

#[derive(Clone)]
pub struct Event {
    pub node: Id,
    pub phase: Phase,
}

/// Value-free, run-stamped in-memory observation. Ordinals can have gaps if
/// the caller's bounded inbox fills. The terminal report has the complete trace.
pub struct StepUpdate {
    pub workflow_id: Id,
    pub revision: u64,
    pub generation: u64,
    pub ordinal: usize,
    pub event: Event,
}

/// Cells that one Sort key or Filter rule of version 2 could not compare. No
/// cell is shown here; the name of the column comes from the workflow.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyCells {
    pub column: String,
    pub compare: CellCompare,
    /// Cells without any text.
    pub empty: u64,
    /// Other cells that are not such a number or date.
    pub unfit: u64,
}

/// Counts for the latest completed comparison, including unchanged rows
/// omitted by the step. Each output row has one bit per differing value.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct CompareSummary {
    pub same: usize,
    pub different: usize,
    pub only_left: usize,
    pub only_right: usize,
    pub changed: Vec<u16>,
    /// Which row of the first table belongs to which one of the second. Every
    /// row of both is here once, also the equal ones that the step leaves out:
    /// first the rows of the first table in their order, then those that only
    /// the second one has. `None` for more than `MOST` of them. Only a run
    /// holds this: it is never saved and never in events or logs.
    pub pairs: Option<Arc<[ComparedRows]>>,
    /// One for each compared column with cells that could not be read, in the
    /// order of the pairs, the first table before the second.
    pub unread: Vec<UnreadCells>,
    pub(crate) snapshot: Option<Arc<comparison_snapshot::ComparisonSnapshot>>,
}

impl CompareSummary {
    fn kept_pairs(&self) -> usize {
        self.pairs.as_ref().map_or(0, |pairs| pairs.len())
    }

    /// Exact differences of changed numeric pairs in a row of the result.
    pub fn numeric_differences(&self, row: usize, cells: &[String]) -> Vec<String> {
        use lensweft_editor::workflow::{typed_join::JoinCompare, typed_table::ExactNumber};

        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let mask = self.changed.get(row).copied().unwrap_or(0);
        snapshot.pairs[snapshot.keys..]
            .iter()
            .zip(
                cells
                    .get(snapshot.keys..)
                    .unwrap_or_default()
                    .as_chunks::<2>()
                    .0,
            )
            .enumerate()
            .filter_map(|(at, (pair, [a, b]))| {
                if mask & (1 << at) == 0 || a.len().max(b.len()) > 256 {
                    return None;
                }
                let JoinCompare::Number { left, right } = pair.rule else {
                    return None;
                };
                let a = ExactNumber::parse(left, a)?;
                let b = ExactNumber::parse(right, b)?;
                Some(table::decimal::difference(&a, &b))
            })
            .collect()
    }
}

/// The pairs only as a number: there can be a million of them.
impl std::fmt::Debug for CompareSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            same,
            different,
            only_left,
            only_right,
            changed,
            pairs,
            unread,
            snapshot: _,
        } = self;
        f.debug_struct("CompareSummary")
            .field("same", same)
            .field("different", different)
            .field("only_left", only_left)
            .field("only_right", only_right)
            .field("changed", &changed.len())
            .field("pairs", &pairs.as_ref().map(|pairs| pairs.len()))
            .field("unread", unread)
            .finish()
    }
}

/// Two rows with the same key, or one row without a partner. By their places
/// in the two tables, from 0, and never with a cell.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct ComparedRows {
    /// The top bit says that a compared value differs.
    left: u32,
    right: u32,
}

impl ComparedRows {
    /// A comparison of more rows keeps no pairs, and one run keeps no more of
    /// them for all its steps. So they take 8 MB at most.
    pub const MOST: usize = 1_000_000;
    const DIFFERS: u32 = 1 << 31;
    const ALONE: u32 = Self::DIFFERS - 1;

    fn new(left: Option<usize>, right: Option<usize>, differs: bool) -> Self {
        let place = |row: Option<usize>| match row {
            // Never more than `MOST`, far below the sign of an absent row.
            Some(row) => u32::try_from(row).unwrap_or(Self::ALONE).min(Self::ALONE),
            None => Self::ALONE,
        };
        Self {
            left: place(left) | if differs { Self::DIFFERS } else { 0 },
            right: place(right),
        }
    }

    pub fn left(self) -> Option<usize> {
        let left = self.left & !Self::DIFFERS;
        (left != Self::ALONE).then_some(left as usize)
    }

    pub fn right(self) -> Option<usize> {
        (self.right != Self::ALONE).then_some(self.right as usize)
    }

    /// Never for a row without a partner.
    pub fn differs(self) -> bool {
        self.left & Self::DIFFERS != 0
    }
}

impl std::fmt::Debug for ComparedRows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}/{:?}", self.left(), self.right())?;
        f.write_str(if self.differs() { " differs" } else { "" })
    }
}

/// Compared cells that are not such a number or date. Only cells of rows with
/// a partner are compared, and an empty cell is not counted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnreadCells {
    /// Which of the two tables: 0 or 1.
    pub side: usize,
    pub column: String,
    pub compare: CellCompare,
    pub count: u64,
    /// The first of them, shortened to 100 characters. For display only, never
    /// included in events or logs.
    pub example: String,
}

/// What a step tells about its work besides its results.
#[derive(Default)]
struct StepNotes {
    compare: Option<CompareSummary>,
    join: Option<JoinMatches>,
    duplicate: Option<DuplicateKeyRows>,
    /// One for each key or rule that compares typed values.
    cells: Vec<KeyCells>,
    /// `StepTable::right_alone`.
    right_alone: Option<usize>,
    /// The variable of `Failure::ZeroDivisor`.
    refused_variable: Option<Id>,
    /// The reason of `Failure::Script`.
    script_problem: Option<ScriptProblem>,
    /// What a script wrote on its console, also when it failed.
    logs: Vec<String>,
    /// Some of it is missing.
    logs_cut: bool,
}

/// The counts of one step, added up over all its rounds in a loop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StepCells {
    pub node: Id,
    pub runs: usize,
    /// One for each key or rule, in the order of the step. A Join has two for
    /// each pair: the left and the right column.
    pub keys: Vec<KeyCells>,
    /// Only for Compare tables. Like the table itself, this is the latest round.
    pub compare: Option<CompareSummary>,
    /// The latest Join's counts and a bounded set of row positions.
    pub join: Option<JoinMatches>,
    /// Which of all the runs of these steps was the latest of this one.
    latest: usize,
}

/// Join evidence contains counts and positions only. One connector per left
/// row is enough to show the selected partner and keeps the report bounded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JoinMatches {
    pub multiple: usize,
    pub first: [Option<[usize; 2]>; 4],
}

impl StepCells {
    fn add(
        steps: &mut Vec<Self>,
        node: &Id,
        keys: Vec<KeyCells>,
        compare: Option<CompareSummary>,
        join: Option<JoinMatches>,
    ) {
        let latest = steps.iter().map(|step| step.runs).sum::<usize>() + 1;
        // The comparison that ran last is the one to be looked at, so the one
        // that ran longest ago gives up its pairs first.
        let kept = |step: &Self| step.compare.as_ref().map_or(0, CompareSummary::kept_pairs);
        let new = compare.as_ref().map_or(0, CompareSummary::kept_pairs);
        let mut others: Vec<_> = { steps.iter_mut() }
            .filter(|step| step.node != *node && kept(step) > 0)
            .collect();
        others.sort_by_key(|step| step.latest);
        let mut total = new + others.iter().map(|step| kept(step)).sum::<usize>();
        for step in others {
            if total <= ComparedRows::MOST {
                break;
            }
            total -= kept(step);
            if let Some(summary) = &mut step.compare {
                summary.pairs = None;
            }
        }
        let snapshot_bytes =
            |summary: &CompareSummary| summary.snapshot.as_ref().map_or(0, |s| s.bytes);
        let mut others: Vec<_> = steps
            .iter_mut()
            .filter(|step| step.node != *node)
            .filter_map(|step| Some((step.latest, step.compare.as_mut()?)))
            .filter(|(_, summary)| snapshot_bytes(summary) != 0)
            .collect();
        others.sort_by_key(|(latest, _)| *latest);
        let mut total = compare.as_ref().map_or(0, snapshot_bytes)
            + others
                .iter()
                .map(|(_, summary)| snapshot_bytes(summary))
                .sum::<usize>();
        for (_, summary) in others {
            if total <= comparison_snapshot::MAX_SOURCE_BYTES {
                break;
            }
            total -= snapshot_bytes(summary);
            if let Some(snapshot) = &mut summary.snapshot {
                Arc::make_mut(snapshot).cut();
            }
        }
        let Some(step) = steps.iter_mut().find(|step| &step.node == node) else {
            steps.push(Self {
                node: node.clone(),
                runs: 1,
                keys,
                compare,
                join,
                latest,
            });
            return;
        };
        step.latest = latest;
        step.compare = compare;
        step.join = join;
        step.runs += 1;
        for (total, key) in step.keys.iter_mut().zip(keys) {
            total.empty += key.empty;
            total.unfit += key.unfit;
        }
    }
}

/// The failures that one Try went on after. A run with one of these did not do
/// all of its work, even when it succeeded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Caught {
    /// The Try.
    pub node: Id,
    /// Attempts that failed, in all rounds of the loops around it.
    pub failed: usize,
    /// How often its last attempt failed, so that its catch ran.
    pub gave_up: usize,
    /// The step of the last failure, and what `RunReport` says about a failure
    /// that ends a run.
    pub step: Id,
    pub failure: Failure,
    pub refused_file: Option<String>,
    pub refused_column: Option<String>,
    pub refused_variable: Option<Id>,
    pub script_problem: Option<ScriptProblem>,
}

/// The size of a table that a step gave. Never a cell or a column name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StepTable {
    pub node: Id,
    /// The variable that got the table.
    pub output: Id,
    /// The latest write expired at a loop boundary or a call cleared the value.
    /// This step can only show its own rows.
    pub overwritten_in_loop: bool,
    /// Without the header.
    pub rows: usize,
    pub columns: usize,
    /// The rows of each table that the step worked on, in the order of its
    /// inputs. Empty for a step that reads a file or a folder.
    pub source_rows: Vec<usize>,
    /// Right rows without a partner for Join v2 or Compare tables.
    pub right_alone: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogLevel {
    Info,
}

/// Workflow data, intentionally excluded from Debug and the observation stream.
pub struct RunLogEntry {
    pub level: LogLevel,
    pub text: String,
    pub node: Id,
    /// One-based position in the innermost loop, when inside a loop.
    pub iteration: Option<usize>,
    pub truncated: bool,
}

/// The authored reason for a local business exception. Never a Queue disposition.
pub struct BusinessReason {
    pub code: String,
    pub message: Option<String>,
}

#[derive(Default)]
pub struct RunLog {
    pub entries: Vec<RunLogEntry>,
    pub omitted: usize,
    bytes: usize,
}

impl RunLog {
    /// Append a local diagnostic within the same bounds as script output.
    pub fn record(&mut self, node: &Id, iteration: Option<usize>, text: &str) {
        let end = text.floor_char_boundary(text.len().min(MAX_LOG_ENTRY_BYTES));
        // The report has one count for all that is missing, after the last
        // entry. A shorter entry after an omitted one would hide the gap.
        if self.omitted > 0
            || self.entries.len() == MAX_LOG_ENTRIES
            || self.bytes + end > MAX_LOG_BYTES
        {
            self.omitted += 1;
            return;
        }
        self.bytes += end;
        self.entries.push(RunLogEntry {
            level: LogLevel::Info,
            text: text[..end].to_owned(),
            node: node.clone(),
            iteration,
            truncated: end < text.len(),
        });
    }

    /// What a script wrote. `cut` when it wrote more than this.
    fn console(&mut self, node: &Id, iteration: Option<usize>, lines: &[String], cut: bool) {
        let before = self.entries.len();
        for line in lines {
            self.record(node, iteration, line);
        }
        if let Some(last) = self.entries[before..].last_mut() {
            last.truncated |= cut;
        }
    }
}

pub struct RunReport {
    pub workflow_id: Id,
    pub revision: u64,
    pub generation: u64,
    pub terminal: Terminal,
    /// Stable node identity for a rejected step, a loop that hit a run limit, or
    /// a table step that could not use the data it was given.
    pub rejected_node: Option<Id>,
    /// The path that `rejected_node` asked for, when a file is the reason.
    /// None when the step computed it and it names nothing inside the granted
    /// folder: such text can be the content of another file.
    pub refused_file: Option<String>,
    /// The column name that `rejected_node` was saved with and its table lacks,
    /// or the first column with a cell that does not fit a calculation.
    pub refused_column: Option<String>,
    /// The variable whose value does not fit a rule of the If `rejected_node`,
    /// or gives that rule an empty text to look for.
    pub refused_variable: Option<Id>,
    /// What went wrong in the script of `rejected_node`. It can have words of the
    /// script and so data of the workflow: for the eye only, like the log.
    pub script_problem: Option<ScriptProblem>,
    /// In execution order. No values, labels, workflow wire or diagnostics.
    pub events: Vec<Event>,
    /// Each step that compared typed cells and was completed, in the order they
    /// were completed first, and a step that ended the run with
    /// `Failure::UnfitCell`. Kept when a later step fails or the run is stopped.
    pub cells: Vec<StepCells>,
    /// Each table of each completed step, in execution order. Kept when a later
    /// step fails or the run is stopped. A new round of a loop first forgets
    /// what its steps gave in the round before, so a step that has nothing here
    /// was not completed, or not in the last round.
    pub tables: Vec<StepTable>,
    /// The first rows of `tables`, for the eye only. Workflow data: the host
    /// must not log or store them, and says how the run ended beside them.
    pub first_rows: FirstRows,
    /// One for each Try whose body failed, in the order of their first failures.
    /// Kept however the run ended. The host must show it beside a success.
    pub caught: Vec<Caught>,
    /// Run-owned workflow data. The host applies its usual publication fence.
    pub log: RunLog,
    pub business_reason: Option<BusinessReason>,
    /// Declaration order, and only on success: the assigned Output IDs, and each
    /// Local table that a step gave outside of a loop and no step reads. Those
    /// tables are what the workflow was made for, whoever declared them.
    pub outputs: Vec<(Id, Value)>,
}

impl RunReport {
    /// The selected reference that Compare tables could not use, when this
    /// failure ended the run.
    pub fn compare_column_place(&self) -> Option<CompareColumnPlace> {
        self.first_rows.compare_column_place
    }
}

fn terminal(err: Failure, started: bool) -> Terminal {
    match err {
        Failure::Wait(WaitError::Stopped) => Terminal::Stopped,
        Failure::Wait(WaitError::Cancelled) => Terminal::Cancelled,
        Failure::Wait(WaitError::TimedOut) => Terminal::TimedOut,
        err if started => Terminal::Failed(err),
        err => Terminal::Rejected(err),
    }
}

struct Budget<'a> {
    control: &'a WaitControl,
    /// The end of the working time. A wait moves it when `waits_until` is set.
    deadline: Deadline,
    /// The end of the whole run, when time inside a wait is not working time.
    waits_until: Option<Instant>,
    bytes: usize,
    data: usize,
    /// A failure after this ends the run, also inside a Try.
    last: bool,
    person: Option<&'a dyn Person>,
    web: Option<&'a dyn WebHost>,
    web_limits: HashMap<(Vec<Id>, Id), web::TableLimit>,
    script: Option<&'a ScriptRunner>,
    python: Option<&'a python::Session<'a>>,
    stepper: Option<&'a dyn Stepper>,
    /// The calls around the step that runs, from the outside.
    calls: Vec<Id>,
}

impl Budget<'_> {
    fn check(&self) -> Result<(), Failure> {
        self.poll().map_err(Failure::Wait)
    }
    fn poll(&self) -> Result<(), WaitError> {
        self.control.check()?;
        if self.deadline.remaining().is_zero() {
            return Err(WaitError::TimedOut);
        }
        Ok(())
    }

    fn start_wait(&mut self, pause: Duration) {
        if let Some(cap) = self.waits_until {
            self.deadline = self.deadline.extended(pause, cap);
        }
    }

    fn charge(&mut self, bytes: usize) -> Result<(), Failure> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > MAX_RUN_BYTES {
            self.last = true;
            return Err(Failure::Limit);
        }
        Ok(())
    }

    /// `bytes` is the estimated memory for a table or for a file.
    fn charge_data(&mut self, bytes: usize) -> Result<(), Failure> {
        self.data = self.data.saturating_add(bytes);
        let within = Quantity::RunData.within(self.data as u64, MAX_RUN_DATA);
        self.last |= within.is_err();
        within?;
        Ok(())
    }
}

/// What a loop goes through, as it was when the loop began.
enum Rounds {
    Items(Vec<String>),
    /// The rows, and the places of the cells that the steps inside get.
    Rows(Vec<Row>, Vec<usize>),
}

impl Rounds {
    /// The texts of one round, counted before they are copied. Cells count as
    /// data of the run, like the table they are from: only one round of them is
    /// kept at a time.
    fn texts(&self, index: usize, budget: &mut Budget<'_>) -> Result<Vec<String>, Failure> {
        match self {
            Self::Items(items) => {
                budget.charge(items[index].len())?;
                Ok(vec![items[index].clone()])
            }
            Self::Rows(rows, at) => {
                let number = (index + 1).to_string();
                let cells = at.iter().map(|at| &rows[index].cells[*at]);
                budget.charge_data(number.len() + cells.clone().map(String::len).sum::<usize>())?;
                Ok(std::iter::once(number).chain(cells.cloned()).collect())
            }
        }
    }
}

enum Step<'a> {
    Control {
        id: &'a Id,
        kind: Control,
    },
    Action {
        id: &'a Id,
        operation: Operation<'a>,
    },
    ForEach {
        id: &'a Id,
        items: &'a Id,
        item: &'a Id,
        /// The name of each column that the rounds use, and its variable.
        cells: Vec<(String, &'a Id)>,
        body: Vec<Step<'a>>,
    },
    If {
        id: &'a Id,
        condition: IfV2Condition,
        then_steps: Vec<Step<'a>>,
        else_steps: Vec<Step<'a>>,
    },
    Try {
        id: &'a Id,
        retry: Retry,
        body: Vec<Step<'a>>,
        catch_steps: Vec<Step<'a>>,
        /// Every variable that a step in the body gives a value.
        made: HashSet<&'a Id>,
    },
    /// The steps of a subflow stand in the plan once for each call.
    Call {
        id: &'a Id,
        inputs: &'a BTreeMap<Id, Input>,
        outputs: &'a BTreeMap<Id, Id>,
        /// All variables of the subflow. No value outlives the call.
        own: Vec<&'a Variable>,
        body: Vec<Step<'a>>,
    },
}

impl<'a> Step<'a> {
    fn id(&self) -> &'a Id {
        match self {
            Self::Control { id, .. }
            | Self::Action { id, .. }
            | Self::ForEach { id, .. }
            | Self::If { id, .. }
            | Self::Try { id, .. }
            | Self::Call { id, .. } => id,
        }
    }
}

// Planning joins both arms even for a literal. Only fixed wait accounting
// follows the literal through nested calls and tries. A loop may be empty.
fn falls_through(steps: &[Step<'_>], follow_literals: bool) -> bool {
    let reaches = |body| falls_through(body, follow_literals);
    steps.iter().all(|step| match step {
        Step::Action { .. } | Step::ForEach { .. } => true,
        Step::Control { .. } => false,
        Step::Call { body, .. } => reaches(body),
        Step::If {
            condition: IfV2Condition::Literal(take_then),
            then_steps,
            else_steps,
            ..
        } if follow_literals => reaches(if *take_then { then_steps } else { else_steps }),
        Step::If {
            then_steps: left,
            else_steps: right,
            ..
        }
        | Step::Try {
            body: left,
            catch_steps: right,
            ..
        } => reaches(left) || reaches(right),
    })
}

fn join_arms(left: &[Step<'_>], right: &[Step<'_>], first: &mut HashSet<Id>, second: HashSet<Id>) {
    match (falls_through(left, false), falls_through(right, false)) {
        (false, true) => *first = second,
        (true, false) => (),
        _ => first.retain(|id| second.contains(id)),
    }
}

fn called<'a>(subflows: &'a [Subflow], id: &Id) -> Option<&'a Subflow> {
    subflows.iter().find(|subflow| subflow.document.id() == id)
}

/// The first step that must not run again only because a later one failed.
/// `seen` has the subflows without one: each is looked at once, however often it
/// is called.
fn unrepeatable<'a>(
    subflows: &'a [Subflow],
    nodes: &'a [Node],
    seen: &mut HashSet<&'a Id>,
) -> Option<&'a Id> {
    nodes.iter().find_map(|node| match node {
        Node::Action { id, action } => {
            let entry = lensweft_catalog::resolve(action.id(), Some(action.version()));
            let effect = entry.ok().and_then(|entry| match &entry.kind {
                lensweft_catalog::Kind::Action(action) => Some(&action.effect),
                _ => None,
            });
            // A question to a person has no effect outside, but nobody wants to
            // be asked again.
            let again = action.id() != lensweft_catalog::SYSTEM_CONFIRM_ID
                && matches!(
                    effect,
                    Some(lensweft_catalog::Effect::Pure | lensweft_catalog::Effect::Read)
                );
            (!again).then_some(id)
        }
        Node::Call { subflow, .. } => {
            let subflow = called(subflows, subflow).filter(|_| seen.insert(subflow))?;
            unrepeatable(subflows, subflow.document.body(), seen)
        }
        node => node
            .arms()
            .find_map(|(_, nodes)| unrepeatable(subflows, nodes, seen)),
    })
}

/// Every variable that these steps give a value.
fn made<'a>(steps: &[Step<'a>], into: &mut HashSet<&'a Id>) {
    for step in steps {
        match step {
            Step::Action { operation, .. } => {
                into.extend(operation.outputs().into_iter().map(|(id, _)| id));
            }
            Step::Control { .. } => (),
            Step::ForEach { body, .. } => made(body, into),
            // Also what a call inside had left when it failed.
            Step::Call {
                outputs, own, body, ..
            } => {
                into.extend(outputs.values());
                into.extend(own.iter().map(|variable| &variable.id));
                made(body, into);
            }
            Step::If {
                then_steps: one,
                else_steps: other,
                ..
            }
            | Step::Try {
                body: one,
                catch_steps: other,
                ..
            } => {
                made(one, into);
                made(other, into);
            }
        }
    }
}

/// Of the workflow and its subflows. An ID is unique in all of them, and what is
/// known at a step keeps apart what each part may read.
fn all_variables(document: &WorkflowDocument) -> HashMap<&Id, &Variable> {
    let subflows = document.subflows().iter();
    let inside = subflows.flat_map(|subflow| subflow.document.variables());
    let all = document.variables().iter().chain(inside);
    all.map(|variable| (&variable.id, variable)).collect()
}

/// The field whose saved value makes every run refuse this step, whatever its
/// inputs, files and columns are.
pub fn refused_option(document: &WorkflowDocument, action: &Action) -> Option<&'static str> {
    let profile = (action.id(), action.version());
    if let Some(field) = refused_structured_input(document, action, profile) {
        return Some(field);
    }
    if !registry::has_limited_options(profile.0, profile.1) {
        return None;
    }
    let variables = document.variables().iter().map(|v| (&v.id, v)).collect();
    match Operation::admit(action, &variables, &[], None, false, false) {
        Err(Failure::UnsupportedOption(field)) => Some(field),
        _ => None,
    }
}

fn refused_structured_input(
    document: &WorkflowDocument,
    action: &Action,
    profile: (&str, u32),
) -> Option<&'static str> {
    if document.is_subflow()
        || !(is_supported(profile.0, profile.1) || needs_python(profile.0, profile.1))
    {
        return None;
    }
    let Action::Catalog(step) = action else {
        return None;
    };
    let refused = |id: &Id| {
        document.variables().iter().any(|variable| {
            &variable.id == id
                && variable.scope == Scope::Input
                && structured_host_type(variable.ty)
        })
    };
    let bindings = step.bindings();
    for (key, input) in &bindings.inputs {
        if matches!(input, Input::Variable(source) if refused(source)) {
            let entry = lensweft_catalog::resolve(profile.0, Some(profile.1)).ok()?;
            let lensweft_catalog::Kind::Action(descriptor) = &entry.kind else {
                return None;
            };
            return descriptor
                .fields
                .iter()
                .find(|field| field.key == key)
                .map(|field| field.key);
        }
    }
    if step.message_parts().is_some_and(|parts| {
        parts
            .iter()
            .filter_map(lensweft_editor::MessagePart::reference)
            .any(|(source, _)| refused(source))
    }) {
        return Some("message");
    }
    lensweft_editor::script::script_step_for(profile, bindings)
        .filter(|script| script.inputs.iter().any(|given| refused(&given.variable)))
        .map(|_| "script")
}

fn structured_host_type(kind: Scalar) -> bool {
    matches!(
        kind,
        Scalar::Json | Scalar::List | Scalar::DataTable | Scalar::Record
    )
}

struct Planner<'a, 'b> {
    subflows: &'a [Subflow],
    /// How many calls are around the step.
    calls: usize,
    variables: HashMap<&'a Id, &'a Variable>,
    host_refs: HashSet<Id>,
    count: usize,
    last_node: Option<&'a Id>,
    budget: &'b Budget<'b>,
    columns: &'b Columns,
    today: Option<Date>,
    person: bool,
    /// Whether the host can run scripts.
    script: bool,
    /// None for a run, which ends at the first refusal.
    findings: Option<Vec<Finding>>,
}

impl<'a> Planner<'a, '_> {
    /// A check notes the refusal of this step and goes on.
    fn pass(&mut self, result: Result<(), Failure>, variable: Option<&Id>) -> Result<(), Failure> {
        match (result, &mut self.findings) {
            (Err(failure), Some(findings)) if !matches!(failure, Failure::Wait(_)) => {
                let finding = Finding {
                    node: self.last_node.cloned(),
                    failure,
                    variable: variable.cloned(),
                };
                if !findings.contains(&finding) {
                    findings.push(finding);
                }
                Ok(())
            }
            (result, _) => result,
        }
    }

    fn source(&mut self, source: &Id, kind: Scalar, known: &HashSet<Id>) -> Result<(), Failure> {
        let result = self.require_source(source, kind, known);
        self.pass(result, Some(source))
    }

    fn require_source(
        &mut self,
        source: &Id,
        kind: Scalar,
        known: &HashSet<Id>,
    ) -> Result<(), Failure> {
        let variable = self.variables.get(source).ok_or(Failure::InvalidBinding)?;
        if variable.ty != kind {
            return Err(Failure::InvalidBinding);
        }
        // A subflow gets each of its inputs from the call, whatever its type.
        if variable.scope == Scope::Input && self.calls == 0 {
            if structured_host_type(kind) {
                return Err(Failure::InvalidBinding);
            }
            self.host_refs.insert(source.clone());
        }
        if !known.contains(source) {
            return Err(Failure::MissingValue);
        }
        Ok(())
    }

    fn body(
        &mut self,
        nodes: &'a [Node],
        known: &mut HashSet<Id>,
        depth: usize,
    ) -> Result<Vec<Step<'a>>, Failure> {
        if depth > MAX_DEPTH {
            return Err(Failure::Limit);
        }
        let mut plan = Vec::new();
        for node in nodes {
            self.last_node = Some(node.id());
            self.budget.check()?;
            self.count += 1;
            if self.count > MAX_NODES {
                return Err(Failure::Limit);
            }
            match node {
                Node::Control { id, kind } => plan.push(Step::Control { id, kind: *kind }),
                Node::Action { id, action } => {
                    let admitted = if needs_python(action.id(), action.version())
                        && self.budget.python.is_some()
                    {
                        let Action::Catalog(step) = action else {
                            return Err(Failure::InvalidBinding);
                        };
                        script::ScriptStep::admit(step, lensweft_editor::script::PYTHON_STEP)
                            .map(Operation::Script)
                    } else {
                        Operation::admit(
                            action,
                            &self.variables,
                            self.columns,
                            self.today,
                            self.person,
                            self.script,
                        )
                    };
                    let operation = match admitted {
                        Ok(operation) => operation,
                        Err(failure) => {
                            self.pass(Err(failure), None)?;
                            // One finding for this step, and none for the ones
                            // that only wait for what it gives.
                            if let Action::Catalog(step) = action {
                                known.extend(step.bindings().outputs.values().cloned());
                            }
                            continue;
                        }
                    };
                    let outputs = operation.outputs();
                    for &(destination, kind) in &outputs {
                        let fits = self.variables.get(destination).is_some_and(|variable| {
                            variable.ty == kind
                                && matches!(variable.scope, Scope::Local | Scope::Output)
                        });
                        if !fits {
                            self.pass(Err(Failure::InvalidBinding), Some(destination))?;
                        }
                    }
                    for (source, kind) in operation.references() {
                        if outputs.iter().any(|(id, _)| *id == source) {
                            self.pass(Err(Failure::InvalidBinding), Some(source))?;
                        }
                        // A trial contains only one Python action. Its typed examples
                        // come from the setting, never from the surrounding workflow.
                        if !(needs_python(action.id(), action.version())
                            && self.budget.python.is_some_and(python::Session::trial))
                        {
                            self.source(source, kind, known)?;
                        }
                    }
                    known.extend(outputs.into_iter().map(|(id, _)| id.clone()));
                    plan.push(Step::Action { id, operation });
                }
                Node::ForEach {
                    id,
                    items,
                    item,
                    cells,
                    body,
                } => {
                    let source = self.variables.get(items).map(|variable| variable.ty);
                    let kind = match source {
                        Some(Scalar::DataTable) => Scalar::DataTable,
                        _ if cells.is_empty() => Scalar::List,
                        _ => {
                            self.pass(Err(Failure::InvalidBinding), Some(items))?;
                            Scalar::DataTable
                        }
                    };
                    self.source(items, kind, known)?;
                    let mut inside = known.clone();
                    for local in node.loop_locals() {
                        let variable = self.variables.get(local);
                        if !variable
                            .is_some_and(|v| v.scope == Scope::Local && v.ty == Scalar::Text)
                            || !inside.insert(local.clone())
                        {
                            self.pass(Err(Failure::InvalidBinding), Some(local))?;
                        }
                    }
                    let mut named = Vec::with_capacity(cells.len());
                    for cell in cells {
                        match table::caption(self.columns, &cell.column) {
                            Ok(name) => named.push((name, &cell.item)),
                            Err(failure) => self.pass(Err(failure), None)?,
                        }
                    }
                    let cells = named;
                    // Admit even an empty list's body, but never export its facts.
                    let body = self.body(body, &mut inside, depth + 1)?;
                    plan.push(Step::ForEach {
                        id,
                        items,
                        item,
                        cells,
                        body,
                    });
                }
                Node::Call {
                    id,
                    subflow,
                    inputs,
                    outputs,
                } => {
                    for source in inputs.values().flat_map(Input::call_sources) {
                        let source = *self.variables.get(source).ok_or(Failure::InvalidBinding)?;
                        // A host confirms a path that it can show before the run.
                        if matches!(source.ty, Scalar::FilePath | Scalar::FolderPath)
                            && source.scope != Scope::Input
                        {
                            self.pass(Err(Failure::InvalidBinding), Some(&source.id))?;
                        }
                        self.source(&source.id, source.ty, known)?;
                    }
                    let called = called(self.subflows, subflow);
                    let called = &called.ok_or(Failure::InvalidBinding)?.document;
                    let wanted = called.variables().iter();
                    let wanted = wanted.filter(|variable| variable.scope == Scope::Input);
                    // Nothing of the caller is known inside.
                    let mut inside = HashSet::new();
                    for input in wanted {
                        if !inputs.contains_key(&input.id) {
                            self.pass(Err(Failure::MissingValue), Some(&input.id))?;
                        }
                        inside.insert(input.id.clone());
                    }
                    self.calls += 1;
                    let body = self.body(called.body(), &mut inside, depth + 1)?;
                    self.calls -= 1;
                    for (output, destination) in outputs {
                        if inside.contains(output) {
                            known.insert(destination.clone());
                        } else {
                            known.remove(destination);
                        }
                    }
                    self.last_node = Some(id);
                    plan.push(Step::Call {
                        id,
                        inputs,
                        outputs,
                        own: called.variables().iter().collect(),
                        body,
                    });
                }
                Node::Try {
                    id,
                    retry,
                    body,
                    catch_body,
                } => {
                    if retry.attempts() > 1 {
                        if let Some(step) = unrepeatable(self.subflows, body, &mut HashSet::new()) {
                            self.last_node = Some(step);
                            self.pass(Err(Failure::NotRepeatable), None)?;
                        }
                    }
                    let mut caught = known.clone();
                    let body = self.body(body, known, depth + 1)?;
                    let catch_steps = self.body(catch_body, &mut caught, depth + 1)?;
                    join_arms(&body, &catch_steps, known, caught);
                    let mut written = HashSet::new();
                    made(&body, &mut written);
                    plan.push(Step::Try {
                        id,
                        retry: *retry,
                        body,
                        catch_steps,
                        made: written,
                    });
                }
                Node::If {
                    id,
                    then_body,
                    else_body,
                    ..
                }
                | Node::IfV2 {
                    id,
                    then_body,
                    else_body,
                    ..
                } => {
                    let condition = match node {
                        Node::If { condition, .. } => IfV2Condition::Literal(*condition),
                        Node::IfV2 { condition, .. } => condition.clone(),
                        Node::Control { .. }
                        | Node::Action { .. }
                        | Node::ForEach { .. }
                        | Node::Try { .. }
                        | Node::Call { .. } => {
                            unreachable!()
                        }
                    };
                    match &condition {
                        IfV2Condition::Literal(_) => {}
                        IfV2Condition::Variable(source) => {
                            self.source(source, Scalar::Boolean, known)?;
                        }
                        IfV2Condition::Rules(rules) => {
                            let sound = rules.check().map_err(|_| Failure::InvalidBinding);
                            self.pass(sound, None)?;
                            for rule in &rules.rules {
                                let source = &rule.source;
                                let ty = self.variables.get(source).map(|variable| variable.ty);
                                let Some(ty) = ty.filter(|ty| rule.reads(*ty)) else {
                                    self.pass(Err(Failure::InvalidBinding), Some(source))?;
                                    continue;
                                };
                                self.source(source, ty, known)?;
                                for value in &rule.values {
                                    if let RuleValue::Variable(id) = value {
                                        let ty = rule.compare.variable_type();
                                        self.source(id, ty, known)?;
                                    }
                                }
                            }
                        }
                    }
                    let mut then_known = known.clone();
                    let mut else_known = known.clone();
                    let then_steps = self.body(then_body, &mut then_known, depth + 1)?;
                    let else_steps = self.body(else_body, &mut else_known, depth + 1)?;
                    // Both syntactic arms are admitted before selecting either.
                    join_arms(&then_steps, &else_steps, &mut then_known, else_known);
                    *known = then_known;
                    plan.push(Step::If {
                        id,
                        condition,
                        then_steps,
                        else_steps,
                    });
                }
            }
        }
        Ok(plan)
    }
}

struct Trace<'a> {
    workflow_id: &'a Id,
    revision: u64,
    generation: u64,
    events: &'a mut Vec<Event>,
    cells: &'a mut Vec<StepCells>,
    tables: &'a mut Vec<StepTable>,
    first_rows: &'a mut FirstRows,
    // Outputs whose most recent write no longer has a step in tables.
    expired_writers: HashSet<Id>,
    // Only writes inside calls are needed to order the return mappings.
    call_writes: Vec<Id>,
    log: &'a mut RunLog,
    business_reason: &'a mut Option<BusinessReason>,
    sink: Option<&'a dyn Fn(StepUpdate)>,
    executed: usize,
    last_loop: Option<Id>,
    /// The loop whose rounds used up the size budget of the run.
    size_loop: Option<Id>,
    /// Every If and loop around the step after which this run ends.
    around: &'a [Id],
    /// The step that could not use its data.
    failed_step: Option<Id>,
    refused_file: Option<String>,
    refused_column: Option<String>,
    /// The exact input table and reason when Compare could not use a column.
    refused_column_table: Option<(Id, CompareColumnProblem, CompareColumnPlace)>,
    refused_variable: Option<Id>,
    script_problem: Option<ScriptProblem>,
    caught: &'a mut Vec<Caught>,
}

/// How much a run had told before an attempt that can be taken back.
struct Mark {
    cells: Vec<StepCells>,
    tables: usize,
    first_rows: usize,
    expired_writers: HashSet<Id>,
    call_writes: usize,
}

impl Trace<'_> {
    fn table(
        &mut self,
        node: &Id,
        output: &Id,
        table: &DataTable,
        source_rows: &[usize],
        right_alone: Option<usize>,
    ) {
        self.expired_writers.remove(output);
        self.first_rows.add(node, output, table);
        self.tables.push(StepTable {
            node: node.clone(),
            output: output.clone(),
            overwritten_in_loop: false,
            rows: table.rows().len(),
            columns: table.columns().len(),
            source_rows: source_rows.to_vec(),
            right_alone,
        });
    }

    fn mark(&self) -> Mark {
        Mark {
            cells: self.cells.clone(),
            tables: self.tables.len(),
            first_rows: self.first_rows.len(),
            expired_writers: self.expired_writers.clone(),
            call_writes: self.call_writes.len(),
        }
    }

    /// An attempt failed. What its steps made is gone, and the failure is noted
    /// where the host finds it after a run that went on.
    fn catch(&mut self, node: &Id, failure: Failure, before: &Mark) {
        self.cells.clone_from(&before.cells);
        self.tables.truncate(before.tables);
        self.first_rows.truncate(before.first_rows);
        self.refused_column_table = None;
        self.expired_writers.clone_from(&before.expired_writers);
        self.call_writes.truncate(before.call_writes);
        let last = self.events.iter().rev();
        let step = last.clone().find(|event| event.phase == Phase::Started);
        let step = step.map_or(node, |event| &event.node).clone();
        let known = self.caught.iter().position(|caught| caught.node == *node);
        let old = known.map(|at| self.caught.remove(at));
        let caught = Caught {
            node: node.clone(),
            failed: old.as_ref().map_or(0, |old| old.failed) + 1,
            gave_up: old.map_or(0, |old| old.gave_up),
            step: self.failed_step.take().unwrap_or(step),
            failure,
            refused_file: self.refused_file.take(),
            refused_column: self.refused_column.take(),
            refused_variable: self.refused_variable.take(),
            script_problem: self.script_problem.take(),
        };
        self.caught
            .insert(known.unwrap_or(self.caught.len()), caught);
        self.size_loop = None;
    }

    fn step(&mut self, active_loop: Option<&Id>) -> Result<(), Failure> {
        if let Some(id) = active_loop {
            if self.last_loop.as_ref() != Some(id) {
                self.last_loop = Some(id.clone());
            }
        }
        if self.executed == MAX_EXECUTED_STEPS {
            return Err(Failure::ExecutedStepLimit);
        }
        self.executed += 1;
        Ok(())
    }

    /// An If or a loop has done all it has. One around the last step of a run
    /// that ends early has not.
    fn completed(&mut self, id: &Id) {
        if !self.around.contains(id) {
            self.emit(id, Phase::Completed);
        }
    }

    /// A loop jump finishes each enclosing If or Try on its way to the loop.
    /// Stop and a skipped preview must leave the interrupted path open.
    fn propagate(&mut self, id: &Id, flow: Flow, budget: &Budget<'_>) -> Result<Flow, Failure> {
        if matches!(flow, Flow::Jump(Control::Break | Control::Continue)) {
            budget.check()?;
            self.completed(id);
        }
        Ok(flow)
    }

    /// Whether an If chose this arm, or a loop began its body.
    fn took(&self, container: &Id, arm: Branch) -> bool {
        self.events.iter().any(|event| {
            event.node == *container
                && match event.phase {
                    Phase::Selected(branch) => branch == arm,
                    Phase::Iteration { .. } => arm == Branch::Body,
                    Phase::Attempt { .. } => arm == Branch::Try,
                    Phase::Started | Phase::Completed | Phase::WebPage { .. } => false,
                }
        })
    }

    fn emit(&mut self, id: &Id, phase: Phase) {
        let event = Event {
            node: id.clone(),
            phase,
        };
        if let Some(sink) = self.sink {
            sink(StepUpdate {
                workflow_id: self.workflow_id.clone(),
                revision: self.revision,
                generation: self.generation,
                ordinal: self.events.len(),
                event: event.clone(),
            });
        }
        self.events.push(event);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Next,
    Jump(Control),
    /// An early jump skipped the target in the first round of a cut loop.
    Skipped,
}

fn execute(
    steps: &[Step<'_>],
    host: &HashMap<Id, Value>,
    files: &dyn FileHost,
    values: &mut HashMap<Id, Value>,
    trace: &mut Trace<'_>,
    budget: &mut Budget<'_>,
    iteration: Option<(&Id, usize)>,
) -> Result<Flow, Failure> {
    let active_loop = iteration.map(|(id, _)| id);
    for step in steps {
        budget.check()?;
        if budget.stepper.is_some() {
            let mut events = trace.events.iter().rev();
            let halt = Halt {
                node: step.id(),
                done: events
                    .find(|event| event.phase == Phase::Completed)
                    .map(|event| &event.node),
                values,
            };
            stepwise::hold(halt, budget)?;
        }
        trace.step(active_loop)?;
        match step {
            Step::Control { id, kind } => {
                trace.emit(id, Phase::Started);
                budget.check()?;
                trace.emit(id, Phase::Completed);
                budget.check()?;
                return Ok(Flow::Jump(*kind));
            }
            Step::Action { id, operation } => {
                trace.emit(id, Phase::Started);
                budget.check()?;
                match operation {
                    Operation::Log(message) => {
                        let text = message
                            .resolve(host, values)
                            .inspect_err(|_| trace.failed_step = Some((*id).clone()))?;
                        budget.check()?;
                        trace
                            .log
                            .record(id, iteration.map(|(_, number)| number), &text);
                        trace.emit(id, Phase::Completed);
                        continue;
                    }
                    Operation::Business(code, message) => {
                        trace.failed_step = Some((*id).clone());
                        // Its author wants the run to end here, also when the
                        // reason cannot be told.
                        budget.last = true;
                        let code = code.resolve(host, values)?;
                        let message = message
                            .as_ref()
                            .map(|source| source.resolve(host, values))
                            .transpose()?;
                        if code.trim().is_empty()
                            || code.len() > MAX_LOG_ENTRY_BYTES
                            || message.is_some_and(|text| text.len() > MAX_LOG_ENTRY_BYTES)
                        {
                            return Err(Failure::InvalidBinding);
                        }
                        budget.check()?;
                        *trace.business_reason = Some(BusinessReason {
                            code: code.to_owned(),
                            message: message.map(str::to_owned),
                        });
                        return Err(Failure::BusinessException);
                    }
                    Operation::Wait(pause) => budget.start_wait(*pause),
                    _ => {}
                }
                if operation.names_failure() {
                    trace.failed_step = Some((*id).clone());
                }
                trace.first_rows.clear_duplicate();
                let mut notes = StepNotes::default();
                let made = match operation {
                    Operation::Web(step) => {
                        step.evaluate(id, host, values, budget, &mut notes, |phase| {
                            trace.step(active_loop)?;
                            trace.emit(id, phase);
                            Ok(())
                        })
                    }
                    _ => operation.evaluate(id, host, values, files, budget, &mut notes),
                };
                let round = iteration.map(|(_, number)| number);
                trace.log.console(id, round, &notes.logs, notes.logs_cut);
                let (batch, bytes) = made.inspect_err(|error| {
                    if let Failure::File(error) = error {
                        trace.refused_file = operation
                            .read()
                            .filter(|read| read.may_show_path(*error))
                            .and_then(|read| read.path(host, values).ok())
                            .map(str::to_owned);
                    }
                    if let Some(rows) = notes.duplicate.take() {
                        trace.first_rows.set_duplicate(id, rows);
                    }
                    if *error == Failure::MissingColumn {
                        let missing = operation.missing_column(values);
                        trace.refused_column = missing.map(|(column, _)| column.to_owned());
                        trace.refused_column_table = missing.and_then(|(_, table)| {
                            table.map(|(id, problem, place)| (id.clone(), problem, place))
                        });
                    }
                    if *error == Failure::UnfitCell {
                        let unfit = |key: &&KeyCells| key.unfit > 0;
                        let column = notes.cells.iter().find(unfit);
                        trace.refused_column = column.map(|key| key.column.clone());
                        StepCells::add(
                            trace.cells,
                            id,
                            std::mem::take(&mut notes.cells),
                            None,
                            None,
                        );
                    }
                    if *error == Failure::ZeroDivisor {
                        trace.refused_variable = notes.refused_variable.take();
                    }
                    trace.script_problem = notes.script_problem.take();
                    // The contents of a file can be too long for a text step.
                    if *error == Failure::Limit {
                        trace.failed_step = Some((*id).clone());
                    }
                })?;
                let outputs = operation.outputs();
                if batch.len() != outputs.len()
                    || batch
                        .iter()
                        .zip(&outputs)
                        .any(|(value, (_, kind))| value.kind() != *kind)
                {
                    return Err(Failure::InvalidBinding);
                }
                // One charge and one cooperative fence before the whole batch.
                if operation.gives_data() {
                    budget.charge_data(bytes)
                } else {
                    budget.charge(bytes)
                }
                .inspect_err(|_| trace.size_loop = active_loop.cloned())?;
                budget.check()?;
                trace.failed_step = None;
                if !notes.cells.is_empty() {
                    StepCells::add(trace.cells, id, notes.cells, notes.compare, notes.join);
                }
                let source_rows = operation.source_rows(values);
                for ((destination, _), value) in outputs.into_iter().zip(batch) {
                    if let Value::Table(table) = &value {
                        trace.table(id, destination, table, &source_rows, notes.right_alone);
                    }
                    values.insert(destination.clone(), value);
                    if !budget.calls.is_empty() {
                        trace.call_writes.push(destination.clone());
                    }
                }
                trace.emit(id, Phase::Completed);
            }
            Step::ForEach {
                id,
                items,
                item,
                cells,
                body,
            } => {
                trace.emit(id, Phase::Started);
                let total = match values.get(*items) {
                    Some(Value::ListText(parts)) => parts.len(),
                    Some(Value::Table(table)) => table.rows().len(),
                    _ => return Err(Failure::MissingValue),
                };
                if total > MAX_LOOP_ITEMS {
                    trace.last_loop = Some((*id).clone());
                    return Err(Failure::LoopItemLimit);
                }
                // Snapshot once. Reassigning the source in the body cannot
                // change the number, order or contents of these iterations.
                // Rows are shared, so this copies no cell.
                let rounds = match values.get(*items) {
                    Some(Value::ListText(parts)) => Rounds::Items(parts.clone()),
                    Some(Value::Table(table)) => {
                        let at = cells.iter().map(|(name, _)| {
                            let mut names = table.columns.iter();
                            names.position(|column| column == name).ok_or_else(|| {
                                trace.failed_step = Some((*id).clone());
                                trace.refused_column = Some(name.clone());
                                Failure::MissingColumn
                            })
                        });
                        let at = at.collect::<Result<_, _>>()?;
                        Rounds::Rows(table.rows.clone(), at)
                    }
                    _ => return Err(Failure::MissingValue),
                };
                let locals: Vec<&Id> = std::iter::once(*item)
                    .chain(cells.iter().map(|(_, local)| *local))
                    .collect();
                let before = (trace.tables.len(), trace.first_rows.len());
                for index in 0..total {
                    budget.check()?;
                    trace.step(Some(id))?;
                    // The new round has begun. Everything after `before` comes
                    // from this loop.
                    for table in trace.tables.drain(before.0..) {
                        trace.expired_writers.insert(table.output);
                    }
                    trace.first_rows.truncate(before.1);
                    trace.emit(
                        id,
                        Phase::Iteration {
                            number: index + 1,
                            total,
                        },
                    );
                    budget.check()?;
                    let texts = rounds
                        .texts(index, budget)
                        .inspect_err(|_| trace.size_loop = Some((*id).clone()))?;
                    let texts = texts.into_iter().map(Value::Text);
                    values.extend(locals.iter().map(|id| (*id).clone()).zip(texts));
                    let result = execute(
                        body,
                        host,
                        files,
                        values,
                        trace,
                        budget,
                        Some((id, index + 1)),
                    );
                    let cut = trace.around.contains(id);
                    if cut && matches!(result, Ok(Flow::Next)) {
                        // The target can use the item in this first round.
                        break;
                    }
                    for local in &locals {
                        values.remove(*local);
                    }
                    match result? {
                        Flow::Jump(Control::Break | Control::Continue) if cut => {
                            return Ok(Flow::Skipped)
                        }
                        Flow::Next | Flow::Jump(Control::Continue) => (),
                        Flow::Jump(Control::Break) => break,
                        flow => return Ok(flow),
                    }
                }
                budget.check()?;
                trace.completed(id);
            }
            Step::If {
                id,
                condition,
                then_steps,
                else_steps,
            } => {
                trace.emit(id, Phase::Started);
                let take_then = match condition {
                    IfV2Condition::Literal(value) => *value,
                    IfV2Condition::Variable(source) => {
                        match values.get(source).or_else(|| host.get(source)) {
                            Some(Value::Boolean(value)) => *value,
                            _ => return Err(Failure::MissingValue),
                        }
                    }
                    IfV2Condition::Rules(rules) => {
                        let value = |id: &Id| values.get(id).or_else(|| host.get(id));
                        table::rules_hold(rules, value, || budget.check()).map_err(
                            |(failure, variable)| {
                                trace.failed_step = Some((*id).clone());
                                trace.refused_variable = variable;
                                failure
                            },
                        )?
                    }
                };
                let (branch, selected) = if take_then {
                    (Branch::Then, then_steps)
                } else {
                    (Branch::Else, else_steps)
                };
                trace.emit(id, Phase::Selected(branch));
                let flow = execute(selected, host, files, values, trace, budget, iteration)?;
                if flow != Flow::Next {
                    return trace.propagate(id, flow, budget);
                }
                budget.check()?;
                trace.completed(id);
            }
            Step::Call {
                id,
                inputs,
                outputs,
                own,
                body,
            } => {
                trace.emit(id, Phase::Started);
                let mut given = HashMap::with_capacity(inputs.len());
                for (input, from) in *inputs {
                    let value = given_value(from, host, values)
                        .inspect_err(|_| trace.failed_step = Some((*id).clone()))?;
                    let bytes = match &value {
                        Value::Json(json) => json.as_value().to_string().len(),
                        value => value.host_bytes().unwrap_or_default(),
                    };
                    budget
                        .charge(bytes)
                        .inspect_err(|_| trace.failed_step = Some((*id).clone()))?;
                    given.insert(input.clone(), value);
                }
                for variable in own {
                    values.remove(&variable.id);
                }
                // Steps look for an answer of the user in the one place and for
                // a table in the other.
                values.extend(given.iter().map(|(id, value)| (id.clone(), value.copy())));
                let before = trace.call_writes.len();
                budget.calls.push((*id).clone());
                let calls = budget.calls.clone();
                let files = InCall {
                    host: files,
                    calls: &calls,
                };
                let result = execute(body, &given, &files, values, trace, budget, iteration);
                budget.calls.pop();
                let writes = trace.call_writes.split_off(before);
                if !matches!(result, Ok(Flow::Next)) {
                    for variable in own {
                        values.remove(&variable.id);
                    }
                    return match result? {
                        Flow::Jump(Control::Stop) => Ok(Flow::Jump(Control::Stop)),
                        _ => Err(Failure::InvalidWorkflow),
                    };
                }
                budget.check()?;
                let last: HashMap<_, _> =
                    writes.iter().enumerate().map(|(at, id)| (id, at)).collect();
                let mut ordered: Vec<_> = outputs.iter().collect();
                ordered.sort_by_key(|(output, _)| last.get(output));
                for (output, destination) in ordered {
                    match values.remove(output) {
                        Some(value) => {
                            if let Value::Table(table) = &value {
                                trace.table(id, destination, table, &[], None);
                            }
                            values.insert(destination.clone(), value);
                            if !budget.calls.is_empty() {
                                trace.call_writes.push(destination.clone());
                            }
                        }
                        None => {
                            if matches!(values.remove(destination), Some(Value::Table(_))) {
                                trace.expired_writers.insert(destination.clone());
                            }
                        }
                    }
                }
                for variable in own {
                    values.remove(&variable.id);
                }
                trace.completed(id);
            }
            Step::Try {
                id,
                retry,
                body,
                catch_steps,
                made,
            } => {
                trace.emit(id, Phase::Started);
                let total = usize::from(retry.attempts());
                // What the body writes over has its old value again after a
                // failure, and what it made new is gone.
                let old: Vec<_> = made
                    .iter()
                    .filter_map(|id| Some(((*id).clone(), values.get(*id)?.copy())))
                    .collect();
                let (bytes, data) = (budget.bytes, budget.data);
                let before = trace.mark();
                let mut number = 1;
                let caught = loop {
                    budget.check()?;
                    trace.step(active_loop)?;
                    // Before the pause, so that nobody sees the failed step as
                    // one that still runs.
                    trace.emit(id, Phase::Attempt { number, total });
                    if number > 1 {
                        pause(Duration::from_secs(retry.wait_seconds().into()), budget)?;
                    }
                    let result = execute(body, host, files, values, trace, budget, iteration);
                    let failure = match result {
                        Ok(Flow::Next) => break false,
                        Ok(flow) => return trace.propagate(id, flow, budget),
                        Err(failure) => failure,
                    };
                    // A run that ends at a step inside shows how that step fails.
                    if budget.last || !failure.can_be_caught() || trace.around.contains(id) {
                        return Err(failure);
                    }
                    // A Stop during the step comes before its failure.
                    budget.check()?;
                    trace.catch(id, failure, &before);
                    values.retain(|id, _| !made.contains(id));
                    values.extend(old.iter().map(|(id, value)| (id.clone(), value.copy())));
                    (budget.bytes, budget.data) = (bytes, data);
                    if number == total {
                        break true;
                    }
                    number += 1;
                };
                if caught {
                    if let Some(caught) = trace.caught.iter_mut().find(|one| one.node == **id) {
                        caught.gave_up += 1;
                    }
                    trace.emit(id, Phase::Selected(Branch::Catch));
                    let flow = execute(catch_steps, host, files, values, trace, budget, iteration)?;
                    if flow != Flow::Next {
                        return trace.propagate(id, flow, budget);
                    }
                }
                budget.check()?;
                trace.completed(id);
            }
        }
    }
    Ok(Flow::Next)
}

/// What a call puts in one input of its subflow.
fn given_value(
    from: &Input,
    host: &HashMap<Id, Value>,
    values: &HashMap<Id, Value>,
) -> Result<Value, Failure> {
    Ok(match from {
        Input::TextParts(parts) => Value::Text(
            operation::Message::Parts(parts)
                .resolve(host, values)?
                .into_owned(),
        ),
        Input::Text(text) => Value::Text(text.clone()),
        Input::FilePath(path) => Value::FilePath(path.clone()),
        Input::FolderPath(path) => Value::FolderPath(path.clone()),
        Input::Boolean(value) => Value::Boolean(*value),
        Input::Integer(value) => Value::Integer(*value),
        Input::Date(value) => Value::Date(*value),
        Input::Variable(id) => {
            let value = values.get(id).or_else(|| host.get(id));
            value.ok_or(Failure::MissingValue)?.copy()
        }
        Input::Duration(_)
        | Input::Json(_)
        | Input::PdfPageList(_)
        | Input::FilePathList(_)
        | Input::TargetRef(_) => {
            return Err(Failure::InvalidBinding);
        }
    })
}

/// Time between two attempts, in which a run can be stopped at once.
fn pause(length: Duration, budget: &mut Budget<'_>) -> Result<(), Failure> {
    if length.is_zero() {
        return Ok(());
    }
    budget.start_wait(length);
    let waited = budget.control.delay(length, budget.deadline);
    waited.map_err(Failure::Wait)
}

/// The minimum fixed time on paths that reach the next step. None means
/// control leaves this sequence. Planning and grants still cover every step.
fn fixed_waits<'a>(steps: &[Step<'a>], before: Duration) -> Result<Option<Duration>, &'a Id> {
    let mut total = before;
    for step in steps {
        let next = match step {
            Step::Action {
                id,
                operation: Operation::Wait(pause),
            } => {
                total = total.saturating_add(*pause);
                if total >= MAX_RUN_TIME {
                    return Err(id);
                }
                continue;
            }
            Step::Control { .. } => return Ok(None),
            // A loop may be empty. A Try may fail before its first wait,
            // and only a jump on both paths rules out its successor.
            Step::Try {
                body, catch_steps, ..
            } if !falls_through(body, true) && !falls_through(catch_steps, true) => {
                return Ok(None)
            }
            Step::Action { .. } | Step::ForEach { .. } | Step::Try { .. } => continue,
            Step::Call { body, .. } => fixed_waits(body, total)?,
            Step::If {
                condition,
                then_steps,
                else_steps,
                ..
            } => match condition {
                IfV2Condition::Literal(true) => fixed_waits(then_steps, total)?,
                IfV2Condition::Literal(false) => fixed_waits(else_steps, total)?,
                IfV2Condition::Variable(_) | IfV2Condition::Rules(_) => {
                    match (
                        fixed_waits(then_steps, total),
                        fixed_waits(else_steps, total),
                    ) {
                        (Ok(Some(one)), Ok(Some(other))) => Some(one.min(other)),
                        (Ok(None), other) | (other, Ok(None)) => other?,
                        (Ok(one), Err(_)) | (Err(_), Ok(one)) => one,
                        (Err(id), Err(_)) => return Err(id),
                    }
                }
            },
        };
        let Some(next) = next else { return Ok(None) };
        total = next;
    }
    Ok(Some(total))
}

/// The first read step, in either branch of an If, that the host does not
/// grant for this run, and the path that it asked for. Nothing has run and no
/// file has been opened yet.
fn ungranted(
    steps: &[Step<'_>],
    run: &RunKey,
    inputs: &HashMap<Id, Value>,
    files: &dyn FileHost,
    calls: &mut Vec<Id>,
) -> Result<Option<(Id, Option<String>)>, Failure> {
    for step in steps {
        let bodies: [&[Step<'_>]; 2] = match step {
            Step::Action { id, operation } => {
                if let Some(read) = operation.read() {
                    let claim = read.claim(calls, id, inputs)?;
                    if !files.grants(run, claim) {
                        let path = claim.path.map(str::to_owned);
                        return Ok(Some(((*id).clone(), path)));
                    }
                }
                [&[], &[]]
            }
            Step::Control { .. } => [&[], &[]],
            Step::ForEach { body, .. } => [body, &[]],
            Step::If {
                then_steps,
                else_steps,
                ..
            }
            | Step::Try {
                body: then_steps,
                catch_steps: else_steps,
                ..
            } => [then_steps, else_steps],
            Step::Call {
                id,
                inputs: given,
                body,
                ..
            } => {
                // Only what is known before the run: the paths are.
                let given = given.iter().filter_map(|(input, from)| {
                    let value = given_value(from, inputs, &HashMap::new()).ok()?;
                    Some((input.clone(), value))
                });
                let given = given.collect();
                calls.push((*id).clone());
                let refused = ungranted(body, run, &given, files, calls)?;
                calls.pop();
                if refused.is_some() {
                    return Ok(refused);
                }
                [&[], &[]]
            }
        };
        for body in bodies {
            if let Some(refused) = ungranted(body, run, inputs, files, calls)? {
                return Ok(Some(refused));
            }
        }
    }
    Ok(None)
}

/// The first step that would ask a server, in either branch of an If, without the
/// consent for this run. Nothing has run and nothing was sent yet.
fn unconfirmed(
    steps: &[Step<'_>],
    run: &RunKey,
    budget: &Budget<'_>,
    calls: &mut Vec<Id>,
) -> Result<(), (Id, Failure)> {
    for step in steps {
        match step {
            Step::Action {
                id,
                operation: Operation::Web(step),
            } => {
                let check = || budget.check().map_err(|error| ((*id).clone(), error));
                check()?;
                let grant = budget.web.ok_or(WebRefusal::NotConfirmed).and_then(|web| {
                    web.grants(
                        run,
                        step.claim(calls, id, budget.deadline, &|| {
                            budget.control.check().is_err()
                        }),
                    )
                });
                // Stop and expiry take precedence even when the host refuses.
                check()?;
                grant.map_err(|reason| ((*id).clone(), WebProblem::Refused(reason).into()))?;
            }
            Step::Control { .. } | Step::Action { .. } => {}
            Step::ForEach { body, .. } => unconfirmed(body, run, budget, calls)?,
            Step::If {
                then_steps: one,
                else_steps: other,
                ..
            }
            | Step::Try {
                body: one,
                catch_steps: other,
                ..
            } => {
                unconfirmed(one, run, budget, calls)?;
                unconfirmed(other, run, budget, calls)?;
            }
            Step::Call { id, body, .. } => {
                calls.push((*id).clone());
                unconfirmed(body, run, budget, calls)?;
                calls.pop();
            }
        }
    }
    Ok(())
}

fn decode_pinned(
    request: &Request<'_>,
    budget: &Budget<'_>,
) -> Result<lensweft_editor::workflow::WorkflowDraft, Failure> {
    budget.check()?;
    if request.workflow.len() > MAX_WORKFLOW_BYTES {
        return Err(Failure::Limit);
    }
    let mut hash = Sha256::new();
    for chunk in request.workflow.chunks(16_384) {
        budget.check()?;
        hash.update(chunk);
    }
    budget.check()?;
    if <[u8; 32]>::from(hash.finalize()) != request.revision_hash {
        return Err(Failure::StaleRevision);
    }
    let decoded = decode_for_run(request.workflow);
    budget.check()?;
    let Ok(OpenedWorkflow::Editable(draft)) = decoded else {
        return Err(Failure::InvalidWorkflow);
    };
    let document = draft.editor().document();
    if document.id() != request.workflow_id || document.revision() != request.revision {
        return Err(Failure::StaleRevision);
    }
    Ok(draft)
}

fn preflight<'a>(
    document: &'a WorkflowDocument,
    inputs: &HashMap<Id, Value>,
    host: &Host<'_>,
    budget: &mut Budget<'_>,
    rejected_node: &mut Option<Id>,
) -> Result<Vec<Step<'a>>, Failure> {
    let variables = all_variables(document);
    let mut known = HashSet::with_capacity(inputs.len().min(MAX_NODES));
    if inputs.len() > MAX_NODES {
        return Err(Failure::Limit);
    }
    // Never let randomized HashMap ordering choose a rejection or a poll
    // boundary when the same input set contains more than one problem.
    let mut ordered: Vec<_> = inputs.iter().collect();
    ordered.sort_unstable_by(|(a, _), (b, _)| a.as_str().cmp(b.as_str()));
    for (id, value) in ordered {
        budget.check()?;
        let variable = variables.get(id).ok_or(Failure::InvalidBinding)?;
        if variable.scope != Scope::Input || variable.ty != value.kind() {
            return Err(Failure::InvalidBinding);
        }
        let bytes = value.host_bytes().ok_or(Failure::InvalidBinding)?;
        if bytes > MAX_TEXT_BYTES {
            return Err(Failure::Limit);
        }
        budget.charge(bytes)?;
        known.insert(id.clone());
    }
    let mut planner = Planner {
        subflows: document.subflows(),
        calls: 0,
        variables,
        host_refs: HashSet::new(),
        count: 0,
        last_node: None,
        budget,
        columns: host.columns,
        today: host.today,
        person: host.person.is_some(),
        script: host.script.is_some(),
        findings: None,
    };
    let plan = match planner.body(document.body(), &mut known, 0) {
        Ok(plan) => plan,
        Err(err) => {
            if !matches!(err, Failure::Wait(_)) {
                *rejected_node = planner.last_node.cloned();
            }
            return Err(err);
        }
    };
    if planner.host_refs.len() != inputs.len() {
        return Err(Failure::InvalidBinding);
    }
    budget.check()?;
    Ok(plan)
}

/// One reason why a run of the workflow would be refused before its first step.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    /// None when it is about the workflow as a whole.
    pub node: Option<Id>,
    pub failure: Failure,
    /// The variable that is missing or does not fit there.
    pub variable: Option<Id>,
}

/// Everything that a run would refuse before its first step, in the order of the
/// steps. Nothing runs and no file is opened. The answers, the files and the day
/// of today are taken as given: a run asks for them itself.
///
/// `asks` is whether the host can put a question of a step to a person.
pub fn check(document: &WorkflowDocument, columns: &Columns, asks: bool) -> Vec<Finding> {
    let whole = |failure| Finding {
        node: None,
        failure,
        variable: None,
    };
    let stop = StopSignal::default();
    let Ok(deadline) = Deadline::after(Duration::from_secs(30)) else {
        return vec![whole(Failure::Limit)];
    };
    let budget = Budget {
        control: &stop.control(),
        deadline,
        waits_until: None,
        bytes: 0,
        data: 0,
        last: false,
        person: None,
        web_limits: Default::default(),
        web: None,
        script: None,
        python: None,
        stepper: None,
        calls: Vec::new(),
    };
    let inputs = document.variables().iter();
    let inputs = inputs.filter(|variable| variable.scope == Scope::Input);
    let mut known = inputs.map(|variable| variable.id.clone()).collect();
    let mut planner = Planner {
        subflows: document.subflows(),
        calls: 0,
        variables: all_variables(document),
        host_refs: HashSet::new(),
        count: 0,
        last_node: None,
        budget: &budget,
        columns,
        today: Date::from_wire("2000-01-01"),
        person: asks,
        // Every computer with this app can.
        script: true,
        findings: Some(Vec::new()),
    };
    let plan = planner.body(document.body(), &mut known, 0);
    let mut findings = planner.findings.unwrap_or_default();
    match plan {
        Ok(plan) => {
            if let Err(id) = fixed_waits(&plan, Duration::ZERO) {
                findings.push(Finding {
                    node: Some(id.clone()),
                    ..whole(Failure::WaitsTooLong)
                });
            }
        }
        Err(failure) => findings.push(whole(failure)),
    }
    findings
}

/// Execute one pinned revision with no mutable editor borrow. The caller must
/// reject reports from retired/replaced generations before updating its UI.
pub fn run(request: Request<'_>) -> RunReport {
    run_inner(
        request,
        Host::default(),
        None,
        &mut Extent::Whole { waits: false },
    )
}

/// Observe the run through a bounded host-owned inbox. No Text is sent on it.
/// The host owns generation admission and must ignore stale updates/results.
pub fn run_observed(request: Request<'_>, sink: &SyncSender<StepUpdate>) -> RunReport {
    // UI congestion or detachment cannot block work or grant effects.
    run_reporting(request, &|update| {
        let _ = sink.try_send(update);
    })
}

/// Like `run_observed`, with the host's own delivery. The callback runs on the
/// worker between fences: it delays the run for as long as it takes.
pub fn run_reporting(request: Request<'_>, deliver: &dyn Fn(StepUpdate)) -> RunReport {
    run_inner(
        request,
        Host::default(),
        Some(deliver),
        &mut Extent::Whole { waits: false },
    )
}

/// Like `run_reporting`, with what only this host can give to the steps.
pub fn run_with(request: Request<'_>, host: Host<'_>, deliver: &dyn Fn(StepUpdate)) -> RunReport {
    run_inner(
        request,
        host,
        Some(deliver),
        &mut Extent::Whole { waits: false },
    )
}

/// Like `run_with`, for a host that lets a run last up to `MAX_RUN_TIME`. Time
/// inside a wait does not count against `Request::deadline`: each wait adds its
/// own duration when it starts. Waits that cannot fit are refused before any
/// step runs. Stop and cancellation still end a wait at once.
pub fn run_with_waits(
    request: Request<'_>,
    host: Host<'_>,
    deliver: &dyn Fn(StepUpdate),
) -> RunReport {
    run_inner(
        request,
        host,
        Some(deliver),
        &mut Extent::Whole { waits: true },
    )
}

/// A run that ended after one step on purpose. Its report never speaks for the
/// whole workflow.
///
/// Use `reached` before anything in the report: without it, `RunReport::outputs`
/// can still have values that steps before the step gave. `RunReport::tables` and
/// `first_rows` also have the tables of those steps: find them by their node.
pub struct PartialRun {
    pub report: RunReport,
    /// Whether the target completed, including an authored Stop as the target.
    /// False on failure or interruption, and when a branch, empty loop or jump
    /// skipped the target. The events say which.
    pub reached: bool,
    /// Every loop around the step, from the outside, with the number of its
    /// rounds. The result is that of the first round only.
    pub rounds: Vec<(Id, usize)>,
}

impl PartialRun {
    fn new(report: RunReport, step: &Id, around: &[Id]) -> Self {
        Self {
            reached: matches!(
                report.terminal,
                Terminal::Succeeded | Terminal::WorkflowStopped
            ) && completed(&report.events, step),
            rounds: rounds(&report.events, around),
            report,
        }
    }
}

/// Like `run_with_waits`, but nothing after the step `until` runs, is checked or
/// needs an input or a file: `WorkflowDocument::up_to` is what this run uses. An
/// If or a loop around the step runs only the way to it, the loop only its first
/// round, and gets no `Phase::Completed`. An If or a loop that is the step runs
/// whole.
///
/// On success `RunReport::outputs` also has what the step itself gave. A step
/// that the pinned revision does not have is `Failure::StaleRevision`.
pub fn run_up_to(
    request: Request<'_>,
    host: Host<'_>,
    until: &Id,
    deliver: &dyn Fn(StepUpdate),
) -> PartialRun {
    let mut around = Vec::new();
    let report = run_inner(
        request,
        host,
        Some(deliver),
        &mut Extent::UpTo(until, &mut around),
    );
    PartialRun::new(report, until, &around)
}

/// Like `run_up_to`, for the open form of `step`. The first time the steps before
/// it run too; what they gave stays in `kept`, so with a changed `step` only it
/// runs again. A change before the step, or of an answer, makes everything new.
///
/// `selection` stands for the files and folders the user confirmed: the host gives
/// another number after every new choice, because the same path in a step can then
/// mean another file. Every call checks that all files on the way are granted.
/// Kept values are reused only while the host can verify each contributing file
/// is still the same version.
///
/// Waits are skipped. `RunReport::outputs` has only what the step gave, and the
/// rest of the report only what was run by this call. An If or a loop has no
/// preview: `Failure::UnsupportedAction`.
pub fn preview_step(
    request: Request<'_>,
    host: Host<'_>,
    step: &Id,
    selection: u64,
    kept: &mut StepPreview,
    deliver: &dyn Fn(StepUpdate),
) -> PartialRun {
    let deadline = work_deadline(request.deadline);
    let mut around = Vec::new();
    let mut attempt = |kept: &mut StepPreview| {
        host.files.begin_preview_attempt();
        kept.begin_attempt();
        around.clear();
        run_inner(
            request,
            host,
            Some(deliver),
            &mut Extent::Preview {
                step,
                deadline,
                selection,
                kept,
                around: &mut around,
            },
        )
    };
    let mut report = attempt(kept);
    if matches!(
        report.terminal,
        Terminal::Failed(Failure::File(ReadError::Changed))
    ) {
        kept.clear();
        drop(report);
        report = attempt(kept);
        if matches!(
            report.terminal,
            Terminal::Failed(Failure::File(ReadError::Changed))
        ) {
            kept.clear();
            report.first_rows = FirstRows::default();
            report.tables.clear();
            report.outputs.clear();
            kept.reused.clear();
        }
    }
    // Admission may have rejected this preview before checking the prefix's
    // files. Never expose those tables after that rejection.
    if matches!(report.terminal, Terminal::Rejected(_)) {
        kept.clear();
    }
    let mut run = PartialRun::new(report, step, &around);
    run.rounds.append(&mut kept.reused);
    run
}

/// How much of the workflow a run is for.
enum Extent<'a> {
    Whole {
        waits: bool,
    },
    /// Gives back every If and loop around the step.
    UpTo(&'a Id, &'a mut Vec<Id>),
    Preview {
        step: &'a Id,
        deadline: Result<Deadline, Failure>,
        selection: u64,
        kept: &'a mut StepPreview,
        around: &'a mut Vec<Id>,
    },
}

/// Those of `around` that are loops and have begun, with all the rounds they have.
fn rounds(events: &[Event], around: &[Id]) -> Vec<(Id, usize)> {
    let events = events.iter().filter_map(|event| match event.phase {
        Phase::Iteration { total, .. } if around.contains(&event.node) => {
            Some((event.node.clone(), total))
        }
        _ => None,
    });
    events.collect()
}

fn completed(events: &[Event], id: &Id) -> bool {
    events
        .iter()
        .any(|event| event.node == *id && event.phase == Phase::Completed)
}

/// Controls around the stop of a document already cut for a partial run.
pub fn partial_ancestors(cut: &WorkflowDocument, until: &Id) -> Vec<Id> {
    let mut found = Vec::new();
    let mut last = cut.body().last();
    while let Some(node) = last.filter(|node| node.id() != until) {
        found.push(node.id().clone());
        last = node.arms().find_map(|(_, nodes)| nodes.last());
    }
    found
}

/// What the last step of a plan that was cut after it gives.
fn last_outputs<'a>(plan: &[Step<'a>], until: &Id) -> Vec<&'a Id> {
    match plan.last() {
        Some(Step::Action { id, operation }) if *id == until => {
            operation.outputs().into_iter().map(|(id, _)| id).collect()
        }
        Some(Step::Call { id, outputs, .. }) if *id == until => outputs.values().collect(),
        Some(Step::ForEach { id, body, .. }) if *id != until => last_outputs(body, until),
        Some(
            Step::If {
                id,
                then_steps,
                else_steps,
                ..
            }
            | Step::Try {
                id,
                body: then_steps,
                catch_steps: else_steps,
                ..
            },
        ) if *id != until => {
            let way = if then_steps.is_empty() {
                else_steps
            } else {
                then_steps
            };
            last_outputs(way, until)
        }
        _ => Vec::new(),
    }
}

/// The tables that no step of the plan reads. A table made in a loop is left
/// out: it would have the rows of the last round only.
fn unread_tables<'a>(plan: &'a [Step<'a>]) -> HashSet<&'a Id> {
    fn walk<'a>(
        plan: &'a [Step<'a>],
        looped: bool,
        made: &mut HashSet<&'a Id>,
        used: &mut HashSet<&'a Id>,
    ) {
        for step in plan {
            match step {
                Step::Action { operation, .. } => {
                    let tables = operation.outputs().into_iter();
                    let tables = tables.filter(|(_, kind)| *kind == Scalar::DataTable);
                    let set = if looped { &mut *used } else { &mut *made };
                    set.extend(tables.map(|(id, _)| id));
                    used.extend(operation.references().into_iter().map(|(id, _)| id));
                }
                Step::Control { .. } => (),
                Step::ForEach { items, body, .. } => {
                    used.insert(items);
                    walk(body, true, made, used);
                }
                // What the steps of a subflow make is gone after the call.
                Step::Call {
                    inputs,
                    outputs,
                    own,
                    ..
                } => {
                    let set = if looped { &mut *used } else { &mut *made };
                    let tables = own.iter().filter(|one| one.ty == Scalar::DataTable);
                    set.extend(tables.filter_map(|table| outputs.get(&table.id)));
                    used.extend(inputs.values().flat_map(Input::call_sources));
                }
                Step::If {
                    then_steps,
                    else_steps,
                    ..
                }
                | Step::Try {
                    body: then_steps,
                    catch_steps: else_steps,
                    ..
                } => {
                    walk(then_steps, looped, made, used);
                    walk(else_steps, looped, made, used);
                }
            }
        }
    }
    let (mut made, mut used) = (HashSet::new(), HashSet::new());
    walk(plan, false, &mut made, &mut used);
    made.retain(|id| !used.contains(id));
    made
}

fn run_inner(
    request: Request<'_>,
    host: Host<'_>,
    sink: Option<&dyn Fn(StepUpdate)>,
    extent: &mut Extent<'_>,
) -> RunReport {
    run_session(request, host, sink, extent, None)
}

fn work_deadline(requested: Deadline) -> Result<Deadline, Failure> {
    let cap = Deadline::after(Duration::from_secs(30)).map_err(|_| Failure::Limit)?;
    Ok(requested.extended(Duration::ZERO, cap.expires_at()))
}

fn run_session(
    request: Request<'_>,
    host: Host<'_>,
    sink: Option<&dyn Fn(StepUpdate)>,
    extent: &mut Extent<'_>,
    python: Option<&python::Session<'_>>,
) -> RunReport {
    let (waits, until) = match extent {
        Extent::Whole { waits } => (*waits, None),
        Extent::UpTo(until, _) => (true, Some(*until)),
        Extent::Preview { step, .. } => (false, Some(*step)),
    };
    // A preview runs while the user works on a form. It asks nobody and sends
    // nothing.
    let host = match extent {
        Extent::Preview { .. } => Host {
            person: None,
            web: None,
            stepper: None,
            ..host
        },
        _ => host,
    };
    let mut report = RunReport {
        workflow_id: request.workflow_id.clone(),
        revision: request.revision,
        generation: request.generation,
        terminal: Terminal::Succeeded,
        rejected_node: None,
        refused_file: None,
        refused_column: None,
        refused_variable: None,
        script_problem: None,
        events: Vec::new(),
        cells: Vec::new(),
        tables: Vec::new(),
        first_rows: FirstRows::default(),
        log: RunLog::default(),
        caught: Vec::new(),
        business_reason: None,
        outputs: Vec::new(),
    };
    let result = (|| {
        let deadline = match extent {
            Extent::Preview { deadline, .. } => *deadline,
            _ => work_deadline(request.deadline),
        }?;
        let mut budget = Budget {
            control: request.control,
            deadline,
            waits_until: waits
                .then(|| Instant::now().checked_add(MAX_RUN_TIME))
                .flatten(),
            bytes: 0,
            data: 0,
            last: false,
            person: host.person,
            web_limits: Default::default(),
            web: host.web,
            script: host.script,
            python,
            stepper: host.stepper,
            calls: Vec::new(),
        };
        let draft = decode_pinned(&request, &budget)?;
        let whole = draft.editor().document();
        let cut = match python {
            Some(session) => session.projection(whole)?,
            None => until
                .map(|until| whole.up_to(until).ok_or(Failure::StaleRevision))
                .transpose()?,
        };
        let document = cut.as_ref().unwrap_or(whole);
        let around = until.map_or_else(Vec::new, |until| partial_ancestors(document, until));
        if let Extent::UpTo(_, loops) | Extent::Preview { around: loops, .. } = extent {
            loops.clone_from(&around);
        }
        let plan = preflight(
            document,
            request.inputs,
            &host,
            &mut budget,
            &mut report.rejected_node,
        )?;
        if waits {
            if let Err(id) = fixed_waits(&plan, Duration::ZERO) {
                report.rejected_node = Some(id.clone());
                return Err(Failure::WaitsTooLong);
            }
        }
        let run = RunKey {
            workflow_id: request.workflow_id.clone(),
            revision: request.revision,
            revision_hash: request.revision_hash,
            generation: request.generation,
        };
        if let Some(session) = python {
            session.check(&run, document, &mut report.rejected_node)?;
        }
        let refused = ungranted(&plan, &run, request.inputs, host.files, &mut Vec::new())?;
        if let Some((node, path)) = refused {
            report.rejected_node = Some(node);
            report.refused_file = path;
            return Err(Failure::File(ReadError::Denied));
        }
        if let Err((node, error)) = unconfirmed(&plan, &run, &budget, &mut Vec::new()) {
            report.rejected_node = Some(node);
            return Err(error);
        }
        let shown = until.map_or_else(Vec::new, |until| last_outputs(&plan, until));
        // A run up to a step shows that step, and not what is unread only because
        // the rest was cut off.
        let results = if until.is_none() {
            unread_tables(&plan).into_iter().cloned().collect()
        } else {
            HashSet::new()
        };
        let mut trace = Trace {
            workflow_id: request.workflow_id,
            revision: request.revision,
            generation: request.generation,
            events: &mut report.events,
            cells: &mut report.cells,
            expired_writers: HashSet::new(),
            call_writes: Vec::new(),
            tables: &mut report.tables,
            first_rows: &mut report.first_rows,
            log: &mut report.log,
            business_reason: &mut report.business_reason,
            sink,
            executed: 0,
            last_loop: None,
            size_loop: None,
            around: &around,
            failed_step: None,
            refused_file: None,
            refused_column: None,
            refused_column_table: None,
            refused_variable: None,
            script_problem: None,
            caught: &mut report.caught,
        };
        let ran = if let Extent::Preview {
            step,
            selection,
            kept,
            ..
        } = extent
        {
            kept.execute(
                plan,
                preview::MadeFrom::new(document, step, *selection, request.inputs, &host),
                request.inputs,
                host.files,
                &mut trace,
                &mut budget,
            )
        } else {
            let mut values = HashMap::new();
            execute(
                &plan,
                request.inputs,
                host.files,
                &mut values,
                &mut trace,
                &mut budget,
                None,
            )
            .map(|flow| (flow, values))
        };
        for table in trace.tables.iter_mut() {
            table.overwritten_in_loop = trace.expired_writers.contains(&table.output);
        }
        let mut values = match ran {
            Ok((Flow::Next | Flow::Skipped, values)) => values,
            Ok((Flow::Jump(Control::Stop), _)) => {
                budget.check()?;
                report.terminal = Terminal::WorkflowStopped;
                return Ok(());
            }
            Ok((Flow::Jump(_), _)) => return Err(Failure::InvalidWorkflow),
            Err(err) => {
                let table = trace.refused_column_table.as_ref();
                if let Some((table, problem, place)) =
                    table.filter(|_| err == Failure::MissingColumn)
                {
                    trace.first_rows.compare_column_place = Some(*place);
                    trace
                        .first_rows
                        .set_compare_column_problem(document, table, *problem);
                }
                report.refused_file = trace.refused_file;
                report.refused_column = trace.refused_column;
                report.refused_variable = trace.refused_variable;
                report.script_problem = trace.script_problem;
                if matches!(err, Failure::LoopItemLimit | Failure::ExecutedStepLimit) {
                    report.rejected_node = trace.last_loop;
                } else if matches!(err, Failure::Limit | Failure::OverLimit(_)) {
                    report.rejected_node = trace.size_loop.or(trace.failed_step);
                } else if !matches!(err, Failure::Wait(_)) {
                    report.rejected_node = trace.failed_step;
                }
                return Err(err);
            }
        };
        let reached = until.is_some_and(|until| completed(&report.events, until));
        let pending = document
            .variables()
            .iter()
            .filter(|var| {
                var.scope == Scope::Output
                    || results.contains(&var.id)
                    || (reached && shown.contains(&&var.id))
            })
            .filter_map(|var| values.remove(&var.id).map(|value| (var.id.clone(), value)))
            .collect();
        budget.check()?;
        report.outputs = pending;
        Ok(())
    })();
    if let Err(err) = result {
        report.terminal = terminal(err, !report.events.is_empty());
    }
    report
}

#[cfg(test)]
mod tests {
    mod for_each;
    mod system;
    use super::*;
    use lensweft_editor::{workflow::WorkflowDraft, Action, Bindings, EditorSession, Input};
    use lensweft_wait::StopSignal;

    fn id(s: &str) -> Id {
        Id::new(s).unwrap()
    }

    #[test]
    fn subflow_input_rejects_browser_target_ref() {
        let target = lensweft_editor::TargetRef::new(
            "https://fixture.invalid".into(),
            "tab-1".into(),
            None,
            lensweft_editor::BrowserLocator::TestId("heading".into()),
        )
        .unwrap();
        assert!(matches!(
            given_value(&Input::TargetRef(target), &HashMap::new(), &HashMap::new()),
            Err(Failure::InvalidBinding)
        ));
    }

    fn literal(value: &str) -> Input {
        Input::Text(value.into())
    }

    fn text_step(node: &str, action: &str, inputs: &[(&str, Input)], destination: &str) -> Node {
        Node::Action {
            id: id(node),
            action: Action::catalog(
                action,
                1,
                Bindings {
                    inputs: inputs
                        .iter()
                        .map(|(key, value)| ((*key).into(), value.clone()))
                        .collect(),
                    outputs: [("text".into(), id(destination))].into(),
                },
            )
            .unwrap(),
        }
    }

    fn variable(name: &str, scope: Scope) -> Variable {
        Variable {
            id: id(name),
            name: name.into(),
            ty: Scalar::Text,
            scope,
        }
    }

    fn draft(body: Vec<Node>, vars: Vec<Variable>) -> WorkflowDraft {
        let document = WorkflowDocument::with_variables(id("labels"), 7, body, vars).unwrap();
        WorkflowDraft::new("Labels", EditorSession::new(document))
    }

    fn deadline() -> Deadline {
        Deadline::after(Duration::from_secs(5)).unwrap()
    }

    fn request<'a>(
        workflow: &'a [u8],
        workflow_id: &'a Id,
        control: &'a WaitControl,
        inputs: &'a HashMap<Id, Value>,
    ) -> Request<'a> {
        Request {
            workflow,
            workflow_id,
            revision: 7,
            revision_hash: Sha256::digest(workflow).into(),
            generation: 12,
            inputs,
            control,
            deadline: deadline(),
        }
    }

    #[test]
    fn runtime_plan_passes_trim_to_replace_by_stable_id() {
        // This is the planner layer, not evidence that today's Editor allows
        // constructing and reopening the Local-binding wire.
        let vars = [
            variable("clean", Scope::Local),
            variable("final", Scope::Output),
        ];
        let body = [
            text_step(
                "trim",
                "text.trim",
                &[("text", literal("  Đơn/2026/08  "))],
                "clean",
            ),
            text_step(
                "replace",
                "text.replace",
                &[
                    ("text", Input::Variable(id("clean"))),
                    ("from", literal("/")),
                    ("to", literal("-")),
                ],
                "final",
            ),
        ];
        let stop = StopSignal::default();
        let control = stop.control();
        let mut budget = Budget {
            control: &control,
            deadline: deadline(),
            waits_until: None,
            bytes: 0,
            data: 0,
            last: false,
            person: None,
            web_limits: Default::default(),
            web: None,
            script: None,
            python: None,
            stepper: None,
            calls: Vec::new(),
        };
        let mut planner = Planner {
            subflows: &[],
            calls: 0,
            variables: vars.iter().map(|v| (&v.id, v)).collect(),
            host_refs: HashSet::new(),
            count: 0,
            last_node: None,
            budget: &budget,
            columns: &[],
            today: None,
            person: false,
            script: false,
            findings: None,
        };
        let plan = planner.body(&body, &mut HashSet::new(), 0).unwrap();
        let mut values = HashMap::new();
        let mut events = Vec::new();
        let workflow = id("labels");
        let mut trace = Trace {
            workflow_id: &workflow,
            revision: 7,
            generation: 12,
            events: &mut events,
            cells: &mut Vec::new(),
            expired_writers: HashSet::new(),
            call_writes: Vec::new(),
            tables: &mut Vec::new(),
            first_rows: &mut FirstRows::default(),
            log: &mut RunLog::default(),
            business_reason: &mut None,
            sink: None,
            executed: 0,
            last_loop: None,
            size_loop: None,
            around: &[],
            failed_step: None,
            refused_file: None,
            refused_column: None,
            refused_column_table: None,
            refused_variable: None,
            script_problem: None,
            caught: &mut Vec::new(),
        };
        execute(
            &plan,
            &HashMap::new(),
            &NoFiles,
            &mut values,
            &mut trace,
            &mut budget,
            None,
        )
        .unwrap();
        assert!(
            matches!(values.get(&id("final")), Some(Value::Text(value)) if value == "Đơn-2026-08")
        );
        assert_eq!(
            events
                .iter()
                .map(|e| (e.node.as_str(), e.phase))
                .collect::<Vec<_>>(),
            [
                ("trim", Phase::Started),
                ("trim", Phase::Completed),
                ("replace", Phase::Started),
                ("replace", Phase::Completed)
            ]
        );

        let mut planner = Planner {
            subflows: &[],
            calls: 0,
            variables: vars.iter().map(|v| (&v.id, v)).collect(),
            host_refs: HashSet::new(),
            count: 0,
            last_node: None,
            budget: &budget,
            columns: &[],
            today: None,
            person: false,
            script: false,
            findings: None,
        };
        let reversed = [body[1].clone(), body[0].clone()];
        assert!(matches!(
            planner.body(&reversed, &mut HashSet::new(), 0),
            Err(Failure::MissingValue)
        ));
    }

    #[test]
    fn typed_if_planner_requires_a_boolean_writer_on_every_path() {
        // Test the runtime boundary directly, independently of Editor admission.
        let flag = Variable {
            ty: Scalar::Boolean,
            ..variable("flag", Scope::Local)
        };
        let writer = Node::Action {
            id: id("writer"),
            action: Action::catalog(
                "boolean.not",
                1,
                Bindings {
                    inputs: [("value".into(), Input::Boolean(false))].into(),
                    outputs: [("result".into(), id("flag"))].into(),
                },
            )
            .unwrap(),
        };
        let nodes = [
            Node::IfV2 {
                id: id("outer"),
                condition: IfV2Condition::Literal(true),
                then_body: vec![writer],
                else_body: vec![],
            },
            Node::IfV2 {
                id: id("read"),
                condition: IfV2Condition::Variable(id("flag")),
                then_body: vec![],
                else_body: vec![],
            },
        ];
        let control = StopSignal::default().control();
        let budget = Budget {
            control: &control,
            deadline: deadline(),
            waits_until: None,
            bytes: 0,
            data: 0,
            last: false,
            person: None,
            web_limits: Default::default(),
            web: None,
            script: None,
            python: None,
            stepper: None,
            calls: Vec::new(),
        };
        let mut planner = Planner {
            subflows: &[],
            calls: 0,
            variables: [(&flag.id, &flag)].into(),
            host_refs: HashSet::new(),
            count: 0,
            last_node: None,
            budget: &budget,
            columns: &[],
            today: None,
            person: false,
            script: false,
            findings: None,
        };
        assert!(matches!(
            planner.body(&nodes, &mut HashSet::new(), 0),
            Err(Failure::MissingValue)
        ));
        assert_eq!(planner.last_node, Some(&id("read")));
    }

    #[test]
    fn one_pinned_wire_runs_only_the_selected_arm_without_mutating_the_draft() {
        for (condition, expected_node, expected_value) in
            [(true, "thenTrim", "one"), (false, "elseTrim", "two")]
        {
            let draft = draft(
                vec![Node::If {
                    id: id("condition"),
                    condition,
                    then_body: vec![text_step(
                        "thenTrim",
                        "text.trim",
                        &[("text", literal(" one "))],
                        "final",
                    )],
                    else_body: vec![text_step(
                        "elseTrim",
                        "text.trim",
                        &[("text", literal(" two "))],
                        "final",
                    )],
                }],
                vec![variable("final", Scope::Output)],
            );
            let before = draft.to_bytes().unwrap();
            let workflow = id("labels");
            let stop = StopSignal::default();
            let control = stop.control();
            let report = run(request(&before, &workflow, &control, &HashMap::new()));
            assert_eq!(report.generation, 12);
            assert_eq!(report.revision, 7);
            assert_eq!(report.terminal, Terminal::Succeeded);
            assert_eq!(report.outputs.len(), 1);
            assert!(
                matches!(&report.outputs[0], (key, Value::Text(s)) if key == &id("final") && s == expected_value)
            );
            assert_eq!(
                report
                    .events
                    .iter()
                    .filter(|e| e.node != id("condition"))
                    .count(),
                2
            );
            assert!(report
                .events
                .iter()
                .filter(|e| e.node != id("condition"))
                .all(|e| e.node == id(expected_node)));
            assert_eq!(draft.to_bytes().unwrap(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        }
    }

    fn unlisted_notification() -> Node {
        Node::Action {
            id: id("notify"),
            action: Action::catalog(
                "system.notify",
                1,
                Bindings {
                    inputs: [
                        ("title".into(), literal("should never dispatch")),
                        ("message".into(), literal("should never dispatch")),
                    ]
                    .into(),
                    ..Bindings::default()
                },
            )
            .unwrap(),
        }
    }

    #[test]
    fn an_untaken_effect_refuses_before_any_step() {
        let draft = draft(
            vec![
                text_step("trim", "text.trim", &[("text", literal(" one "))], "final"),
                Node::If {
                    id: id("condition"),
                    condition: false,
                    then_body: vec![unlisted_notification()],
                    else_body: vec![],
                },
            ],
            vec![variable("final", Scope::Output)],
        );
        let wire = draft.to_bytes().unwrap();
        let workflow = id("labels");
        let control = StopSignal::default().control();
        let report = run(request(&wire, &workflow, &control, &HashMap::new()));
        assert_eq!(
            report.terminal,
            Terminal::Rejected(Failure::UnsupportedAction)
        );
        assert_eq!(report.rejected_node, Some(id("notify")));
        assert!(report.events.is_empty());
        assert!(report.outputs.is_empty());
    }

    #[test]
    fn authored_typed_if_selects_only_when_reached() {
        for nested_in_inactive_branch in [false, true] {
            let typed = Node::IfV2 {
                id: id("typed"),
                condition: lensweft_editor::IfV2Condition::Literal(false),
                then_body: vec![],
                else_body: vec![],
            };
            let branch = if nested_in_inactive_branch {
                Node::If {
                    id: id("legacy"),
                    condition: false,
                    then_body: vec![typed],
                    else_body: vec![],
                }
            } else {
                typed
            };
            let draft = draft(
                vec![
                    text_step("trim", "text.trim", &[("text", literal(" one "))], "final"),
                    branch,
                ],
                vec![variable("final", Scope::Output)],
            );
            let wire = draft.to_bytes().unwrap();
            let workflow = id("labels");
            let control = StopSignal::default().control();
            let report = run(request(&wire, &workflow, &control, &HashMap::new()));
            assert_eq!(report.terminal, Terminal::Succeeded);
            assert_eq!(report.rejected_node, None);
            assert_eq!(report.outputs.len(), 1);
            assert_eq!(report.events.len(), 5);
            let reached = if nested_in_inactive_branch {
                "legacy"
            } else {
                "typed"
            };
            assert!(report.events[2..]
                .iter()
                .all(|event| event.node == id(reached)));
            assert_eq!(report.events[3].phase, Phase::Selected(Branch::Else));
            assert_eq!(draft.to_bytes().unwrap(), wire);
        }
    }

    #[test]
    fn full_observation_inbox_does_not_block_or_hide_completed_trace() {
        let draft = draft(
            vec![text_step(
                "trim",
                "text.trim",
                &[("text", literal(" explicit "))],
                "final",
            )],
            vec![variable("final", Scope::Output)],
        );
        let wire = draft.to_bytes().unwrap();
        let workflow = id("labels");
        let control = StopSignal::default().control();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let report = run_observed(request(&wire, &workflow, &control, &HashMap::new()), &tx);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(report.events.len(), 2);
        assert_eq!(report.events[1].phase, Phase::Completed);
        let update = rx.try_recv().unwrap();
        assert_eq!(
            (
                update.workflow_id,
                update.revision,
                update.generation,
                update.ordinal
            ),
            (workflow, 7, 12, 0)
        );
        assert_eq!(update.event.node, id("trim"));
        assert_eq!(update.event.phase, Phase::Started);
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
    }

    #[test]
    fn late_replace_refusal_does_not_return_an_earlier_output() {
        let draft = draft(
            vec![
                text_step("trim", "text.trim", &[("text", literal(" one "))], "early"),
                text_step(
                    "replace",
                    "text.replace",
                    &[
                        ("text", literal("aaaa")),
                        ("from", literal("a")),
                        ("to", literal(&"x".repeat(4096))),
                    ],
                    "final",
                ),
            ],
            vec![
                variable("early", Scope::Output),
                variable("final", Scope::Output),
            ],
        );
        let wire = draft.to_bytes().unwrap();
        let workflow = id("labels");
        let control = StopSignal::default().control();
        let report = run(request(&wire, &workflow, &control, &HashMap::new()));
        assert_eq!(report.terminal, Terminal::Failed(Failure::Limit));
        assert_eq!(report.events.len(), 3);
        assert!(report.outputs.is_empty());
    }

    #[test]
    fn mixed_invalid_inputs_have_stable_rejection_order() {
        let draft = draft(
            vec![text_step(
                "trim",
                "text.trim",
                &[("text", Input::Variable(id("oversized")))],
                "final",
            )],
            vec![
                variable("oversized", Scope::Input),
                variable("final", Scope::Output),
            ],
        );
        let wire = draft.to_bytes().unwrap();
        let workflow = id("labels");
        let control = StopSignal::default().control();
        let inputs = [
            (id("oversized"), Value::Text("x".repeat(MAX_TEXT_BYTES + 1))),
            (id("missing"), Value::Boolean(true)),
        ]
        .into();
        let report = run(request(&wire, &workflow, &control, &inputs));
        assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
        assert!(report.events.is_empty() && report.outputs.is_empty());
    }

    #[test]
    fn stale_wire_and_early_stop_publish_nothing() {
        let draft = draft(
            vec![text_step(
                "trim",
                "text.trim",
                &[("text", literal(" one "))],
                "final",
            )],
            vec![variable("final", Scope::Output)],
        );
        let wire = draft.to_bytes().unwrap();
        let workflow = id("labels");
        let inputs = HashMap::new();
        let stop = StopSignal::default();
        let control = stop.control();
        let mut wrong = request(&wire, &workflow, &control, &inputs);
        wrong.revision_hash[0] ^= 1;
        let report = run(wrong);
        assert_eq!(report.terminal, Terminal::Rejected(Failure::StaleRevision));
        assert!(report.events.is_empty() && report.outputs.is_empty());

        stop.stop();
        let report = run(request(&wire, &workflow, &control, &inputs));
        assert_eq!(report.terminal, Terminal::Stopped);
        assert!(report.events.is_empty() && report.outputs.is_empty());
    }
}
