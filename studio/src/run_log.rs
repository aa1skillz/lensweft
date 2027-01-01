//! The local list of runs: which workflow ran, when, for how long, how it ended
//! and at which step, with the names of its files and how many rows it had. It
//! never holds values, rows, file contents, input values, log texts, error texts
//! or file paths, and nothing in it grants or resumes a run. Where the file of the
//! workflow was is a fingerprint only: it says "the same place" and not which.
//!
//! A run only hands an entry over. One thread per window owns the file, so a
//! slow, locked, full or damaged disk delays and fails nothing but the list.
use lensweft_editor::{
    Id,
    workflow::typed_join::{MAX_COMPARE_VALUES, MAX_JOIN_PAIRS},
};
use lensweft_publication::{Mode, PublicationError, publish};
use lensweft_runtime::runtime_v1::{CompareColumnKind, CompareColumnPlace, CompareSide};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const FILE: &str = "run-log.json";
const LOCK: &str = "run-log.lock";
const STAGE: &str = ".run-log-";
const VERSION: u64 = 1;
const KEEP_MS: u64 = 90 * 24 * 60 * 60 * 1000;
pub(crate) const MAX_RUNS: usize = 1000;
const MAX_BYTES: usize = 512 * 1024;
const MAX_NAME: usize = 120;
const MAX_FILES: usize = 8;
/// Another window holds the lock while it flushes one small file twice.
const LOCK_WAIT: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 2000 });
/// How long the thread keeps trying after its window is gone, while the
/// application goes on, and the pause between two tries.
const CLOSE_WAIT: Duration = Duration::from_secs(5);
const CLOSE_RETRY: Duration = Duration::from_millis(25);
/// How long a closing window waits for its last runs.
pub(crate) const LAST_WAIT: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 30_000 });

/// How a run ended. The caller maps the exact runtime outcome to one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Finished,
    Failed,
    Stopped,
    /// The workflow itself ended the run for a business reason. Only the fact:
    /// its code and message are values.
    BusinessReason,
    /// It came to its end, but a Try gave up on some of the work.
    FinishedAfterErrors,
    WorkflowStopped,
}

impl End {
    const ALL: [(Self, &str); 6] = [
        (Self::Finished, "finished"),
        (Self::Failed, "failed"),
        (Self::Stopped, "stopped"),
        (Self::BusinessReason, "business_reason"),
        (Self::FinishedAfterErrors, "finished_after_errors"),
        (Self::WorkflowStopped, "workflow_stopped"),
    ];

    fn key(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, k)| *k == key)
            .map(|(end, _)| *end)
    }
}

/// What kind of error ended the run. Never its text, which can hold a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// A step or its settings cannot run as they are.
    Step,
    /// A file could not be read.
    File,
    FileTooLarge,
    /// A table does not have a column, or would have it twice.
    Column,
    CompareColumn(CompareColumnPlace),
    /// A cell is no number or date where the step needs one.
    Cell,
    /// Two rows have one key where only one may have it.
    RepeatedKey,
    /// More data, rounds or waiting than a run may have.
    Limit,
    /// The time for one run was over.
    Time,
    /// The run ended without saying how.
    Lost,
    PythonUncertain,
    WebUncertain,
}

impl Error {
    const ALL: [(Self, &str); 11] = [
        (Self::Step, "step"),
        (Self::File, "file"),
        (Self::FileTooLarge, "file_too_large"),
        (Self::Column, "column"),
        (Self::Cell, "cell"),
        (Self::RepeatedKey, "repeated_key"),
        (Self::Limit, "limit"),
        (Self::Time, "time"),
        (Self::Lost, "lost"),
        (Self::PythonUncertain, "python_uncertain"),
        (Self::WebUncertain, "web_uncertain"),
    ];

    fn key(self) -> &'static str {
        let error = match self {
            Self::CompareColumn(_) => Self::Column,
            error => error,
        };
        Self::ALL
            .iter()
            .find(|(kind, _)| *kind == error)
            .expect("known error")
            .1
    }

    fn from_key(key: &str) -> Option<Self> {
        let known = Self::ALL.iter().find(|(_, k)| *k == key);
        known.map(|(error, _)| *error)
    }
}

/// Only the kind, side and ordinal are recorded. Invalid or future positions
/// give the same column error that an older entry had.
fn compare_column(value: &Value) -> Option<CompareColumnPlace> {
    let [kind, side, index] = value.as_array()?.as_slice() else {
        return None;
    };
    let (kind, max) = match kind.as_u64()? {
        0 => (CompareColumnKind::Match, MAX_JOIN_PAIRS),
        1 => (CompareColumnKind::Value, MAX_COMPARE_VALUES),
        _ => return None,
    };
    let side = match side.as_u64()? {
        0 => CompareSide::Left,
        1 => CompareSide::Right,
        _ => return None,
    };
    let index = usize::try_from(index.as_u64()?).ok()?;
    (index < max).then_some(CompareColumnPlace { kind, side, index })
}

/// The names of the files that the user chose for the run, without folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Files {
    pub(crate) names: Vec<String>,
    /// How many more there were.
    pub(crate) more: u32,
    /// The run could also use a folder, and the files in it are not listed.
    pub(crate) folder: bool,
}

impl Files {
    pub(crate) fn of(names: Vec<String>, folder: bool) -> Self {
        let more = names.len().saturating_sub(MAX_FILES);
        Self {
            names: names.iter().take(MAX_FILES).map(|n| file_name(n)).collect(),
            more: more.try_into().unwrap_or(u32::MAX),
            folder,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    /// Position in the workflow, from 1: two steps can share a name.
    pub(crate) number: u32,
    pub(crate) name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    /// Random correlation ID only while a Python report is outstanding.
    pub(crate) pending: Option<u64>,
    pub(crate) workflow: String,
    /// The ID in the file of the workflow. Two files can have one name. None in
    /// an entry from before the list kept it.
    pub(crate) flow: Option<Id>,
    /// Where that file was, from `place_of`. A copy of a file has its name and
    /// its ID. None when it was not saved yet, and in an older entry.
    pub(crate) place: Option<u64>,
    /// What the workflow was when it ran, from `body_of`. None in an older entry.
    pub(crate) body: Option<u64>,
    pub(crate) started: SystemTime,
    pub(crate) duration: Duration,
    pub(crate) end: End,
    /// Stable ID of the authored Stop, even inside a subflow.
    pub(crate) stop_id: Option<Id>,
    /// Where a run that did not finish ended, when that was at a step.
    pub(crate) step: Option<Step>,
    /// Only of a run that failed.
    pub(crate) error: Option<Error>,
    pub(crate) files: Files,
    /// All rows of the tables that the workflow read. This and the next are
    /// None when they are not known for the whole run.
    pub(crate) rows_read: Option<u64>,
    /// The rows of the last table that it made.
    pub(crate) rows_made: Option<u64>,
}

/// Why the file was not read or written. Entries stay in this window meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// Not a list of runs. Left as it is until the user clears the list.
    Damaged,
    /// Written by a newer Studio. Left as it is until the user clears the list.
    Newer,
    ReadOnly,
    /// Another window kept the file busy. Tried again soon.
    Busy,
    /// The disk or folder refused. Tried again soon.
    Unavailable,
}

/// What this window knows now.
#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    /// Newest first, with runs of this window that are not saved yet.
    pub(crate) runs: Vec<Run>,
    /// None until the file was read, and while its content is unknown.
    pub(crate) recording: Option<bool>,
    pub(crate) problem: Option<Problem>,
    /// What the user asked for and the file does not hold yet.
    pub(crate) unsaved: Unsaved,
    /// The requests of the user that this already shows, saved or not.
    handled: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Unsaved {
    pub(crate) clear: bool,
    pub(crate) recording: Option<bool>,
}

/// Requests of the user carry the time at which they were made.
enum Command {
    Record(Run, u64, Option<mpsc::Sender<bool>>),
    Settle(u64, Run),
    Recording(bool, u64),
    Clear(u64),
    Refresh,
    Flush(mpsc::Sender<bool>),
}

pub(crate) struct RunLog {
    commands: mpsc::Sender<Command>,
    /// A request to read is on its way, so another one would change nothing.
    asked: Arc<AtomicBool>,
    /// How often the user asked for something in this window.
    requests: AtomicU64,
    shared: Arc<Mutex<Snapshot>>,
}

/// A worker may outlive its window. It can only replace its own provisional row.
#[derive(Clone)]
pub(crate) struct Receipt {
    id: u64,
    commands: mpsc::Sender<Command>,
}

impl Receipt {
    pub(crate) fn settle(&self, run: Run) {
        let _ = self.commands.send(Command::Settle(self.id, run));
    }
}

impl RunLog {
    pub(crate) fn begin_provisional(&self, mut run: Run) -> (Receipt, mpsc::Receiver<bool>) {
        use std::hash::{BuildHasher, RandomState};
        let id = RandomState::new().hash_one(run.started);
        run.pending = Some(id);
        let (done, saved) = mpsc::channel();
        self.send(Command::Record(run, millis(SystemTime::now()), Some(done)));
        (
            Receipt {
                id,
                commands: self.commands.clone(),
            },
            saved,
        )
    }

    /// `dir` is the folder that already holds the preferences of this user.
    /// Returns at once: the file is read on the list's own thread.
    pub(crate) fn open(dir: PathBuf) -> Self {
        let (commands, inbox) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let asked = Arc::new(AtomicBool::new(false));
        let writer = Writer {
            dir,
            asked: asked.clone(),
            saved: None,
            pending: Pending::default(),
            handled: 0,
            shared: shared.clone(),
        };
        if thread::Builder::new()
            .name("run-log".into())
            .spawn(move || writer.serve(inbox))
            .is_err()
        {
            hold(&shared).problem = Some(Problem::Unavailable);
        }
        Self {
            commands,
            asked,
            requests: AtomicU64::new(0),
            shared,
        }
    }

    /// Hands one ended run over. Never waits, never fails.
    pub(crate) fn record(&self, run: Run) {
        self.send(Command::Record(run, millis(SystemTime::now()), None));
    }

    /// Off keeps the entries there are. They still go after 90 days.
    pub(crate) fn set_recording(&self, on: bool) {
        self.request(Command::Recording(on, millis(SystemTime::now())));
    }

    /// Removes every entry, those of other windows too, and replaces a file
    /// that cannot be read. After that case recording stays off unless this
    /// window saw it on: the user may have turned it off in the lost file.
    pub(crate) fn clear(&self) {
        self.request(Command::Clear(millis(SystemTime::now())));
    }

    /// Reads what other windows saved.
    pub(crate) fn refresh(&self) {
        if !self.asked.swap(true, Ordering::AcqRel) {
            self.send(Command::Refresh);
        }
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        let mut snapshot = hold(&self.shared).clone();
        let now = millis(SystemTime::now());
        snapshot.runs.retain(|run| run.kept(now));
        snapshot
    }

    /// Whether one of the runs is like this, without a copy of them all.
    pub(crate) fn has(&self, like: impl Fn(&Run) -> bool) -> bool {
        let now = millis(SystemTime::now());
        let shared = hold(&self.shared);
        shared.runs.iter().any(|run| run.kept(now) && like(run))
    }

    /// The file was read, or it is known why it cannot be.
    pub(crate) fn was_read(&self) -> bool {
        let shared = hold(&self.shared);
        shared.recording.is_some() || shared.problem.is_some()
    }

    /// For the end of the application, which ends the writing thread too: waits,
    /// no longer than `limit`, until everything handed over is on disk, and
    /// tries again while another reader or window is in the way.
    pub(crate) fn close(self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if self.flush(deadline.saturating_duration_since(Instant::now())) {
                return true;
            }
            let passes = matches!(
                self.snapshot().problem,
                Some(Problem::Busy | Problem::Unavailable)
            );
            if !passes || Instant::now() + CLOSE_RETRY >= deadline {
                return false;
            }
            thread::sleep(CLOSE_RETRY);
        }
    }

    /// Waits, no longer than `limit`, until everything handed over has been
    /// tried once, and says whether it is on disk. Never for a run.
    pub(crate) fn flush(&self, limit: Duration) -> bool {
        let (done, answer) = mpsc::channel();
        self.send(Command::Flush(done));
        answer.recv_timeout(limit).unwrap_or(false)
    }

    /// False while the snapshot is older than what the user last asked for here.
    pub(crate) fn is_current(&self) -> bool {
        hold(&self.shared).handled >= self.requests.load(Ordering::Acquire)
    }

    /// Without the thread nothing ever handles it, so it does not count.
    fn request(&self, command: Command) {
        if self.commands.send(command).is_ok() {
            self.requests.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn send(&self, command: Command) {
        // Fails only without the thread, which the snapshot already says.
        let _ = self.commands.send(command);
    }
}

/// The list of one window. The last one that lets it go waits a moment, because
/// the end of the application ends the writing thread too.
pub(crate) struct Keeper(Option<RunLog>);

impl Keeper {
    pub(crate) fn open(dir: PathBuf) -> Self {
        Self(Some(RunLog::open(dir)))
    }
}

impl std::ops::Deref for Keeper {
    type Target = RunLog;

    fn deref(&self) -> &RunLog {
        self.0.as_ref().expect("taken only when it is dropped")
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        if let Some(log) = self.0.take() {
            log.close(LAST_WAIT);
        }
    }
}

fn hold(shared: &Mutex<Snapshot>) -> MutexGuard<'_, Snapshot> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, whole_millis)
}

fn whole_millis(duration: Duration) -> u64 {
    duration.as_millis().try_into().unwrap_or(u64::MAX)
}

/// The name under which the runs of this workflow are in the list.
pub(crate) fn name_of(workflow: &str) -> String {
    tidy(workflow)
}

/// The fingerprint of a workflow's file: its ID and its whole path.
pub(crate) fn place_of(flow: &Id, path: &Path) -> u64 {
    let mut hash = Sha256::new();
    hash.update(flow.as_str());
    hash.update([0]);
    // Windows finds one file by its name in capitals and in small letters. A
    // folder that was told to keep them apart is rare, and counts as others do.
    if cfg!(windows) {
        hash.update(path.to_string_lossy().to_lowercase());
    } else {
        hash.update(path.as_os_str().as_encoded_bytes());
    }
    short(hash)
}

fn short(hash: Sha256) -> u64 {
    let hash: [u8; 32] = hash.finalize().into();
    hash[..8]
        .iter()
        .fold(0, |all, &byte| all << 8 | u64::from(byte))
}

/// What of a workflow's file only a person sees: of the whole, of a subflow and
/// of a step. Every other field counts for what it does. A test knows them all,
/// so a new one has to be put on one side.
const SEEN: [&[&str]; 3] = [
    &["workflow_id", "revision", "name", "layout"],
    &["name", "layout"],
    &["label", "disabled"],
];

/// The fingerprint of what a workflow does, from its file. Its name, those of
/// its steps, its picture and its groups are not in it.
pub(crate) fn body_of(wire: &[u8]) -> Option<u64> {
    let mut whole: Value = serde_json::from_slice(wire).ok()?;
    let [file, subflow, _] = SEEN;
    let without = |value: &mut Value, names: &[&str]| {
        if let Some(fields) = value.as_object_mut() {
            fields.retain(|name, _| !names.contains(&name.as_str()));
        }
    };
    without(&mut whole, file);
    unnamed(&mut whole["body"]);
    for part in whole["subflows"].as_array_mut()? {
        without(part, subflow);
        unnamed(&mut part["body"]);
    }
    // The order in which a file has its fields says nothing either.
    whole.sort_all_objects();
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&whole).ok()?);
    Some(short(hash))
}

/// These steps and all inside them, without what only a person sees. What a
/// step is given stays as it is.
fn unnamed(steps: &mut Value) {
    match steps {
        Value::Array(steps) => steps.iter_mut().for_each(unnamed),
        Value::Object(step) => {
            step.retain(|name, _| !SEEN[2].contains(&name.as_str()));
            { step.iter_mut() }
                .filter(|(name, _)| matches!(name.as_str(), "then" | "else" | "body" | "catch"))
                .for_each(|(_, steps)| unnamed(steps));
        }
        _ => {}
    }
}

/// The start and the name with which this run is in the list.
pub(crate) fn key_of(started: SystemTime, workflow: &str) -> (SystemTime, String) {
    (stored_time(started), tidy(workflow))
}

/// The file has whole milliseconds.
fn stored_time(time: SystemTime) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(millis(time))
}

/// One bounded line. The caller passes a name. If a full path arrives anyway,
/// only its last part is kept.
fn tidy(text: &str) -> String {
    let text = text.trim();
    let full_path = text.starts_with(['/', '\\'])
        || matches!(text.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic());
    let text = if full_path {
        text.trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
    } else {
        text
    };
    let mut chars = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut line: String = chars.by_ref().take(MAX_NAME).collect();
    if chars.next().is_some() {
        line.pop();
        line.push('…');
    }
    line
}

/// The last part of a path of either system.
fn file_name(path: &str) -> String {
    let name = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next();
    tidy(name.unwrap_or_default())
}

impl Run {
    /// It may still go in another window, or Python or a website may have
    /// finished its work without saying so. It is in the list as failed.
    pub(crate) fn end_is_unknown(&self) -> bool {
        use Error::{PythonUncertain, WebUncertain};
        self.pending.is_some() || matches!(self.error, Some(PythonUncertain | WebUncertain))
    }

    /// The form in which the file gives it back: tidy names, whole milliseconds.
    fn stored(self) -> Self {
        Self {
            pending: self.pending,
            workflow: tidy(&self.workflow),
            flow: self.flow,
            place: self.place,
            body: self.body,
            started: stored_time(self.started),
            duration: Duration::from_millis(whole_millis(self.duration)),
            end: self.end,
            stop_id: self.stop_id,
            step: self.step.map(|step| Step {
                number: step.number,
                name: tidy(&step.name),
            }),
            error: self.error,
            files: self.files,
            rows_read: self.rows_read,
            rows_made: self.rows_made,
        }
    }

    /// An entry from a clock that ran far ahead must not stay for years.
    fn kept(&self, now: u64) -> bool {
        millis(self.started).abs_diff(now) <= KEEP_MS
    }

    fn ended(&self) -> u64 {
        millis(self.started).saturating_add(whole_millis(self.duration))
    }

    fn encode(&self) -> Value {
        let mut value = json!({
            "workflow": self.workflow,
            "started": millis(self.started),
            "duration": whole_millis(self.duration),
            "end": self.end.key(),
            "step": self.step.as_ref().map(|step| json!([step.number, step.name])),
            "error": self.error.map(Error::key),
            "files": self.files.names,
            "more_files": self.files.more,
            "folder": self.files.folder,
            "rows_read": self.rows_read,
            "rows_made": self.rows_made,
        });
        if let Some(Error::CompareColumn(place)) = self.error {
            value["compare_column"] = json!([place.kind as u8, place.side as u8, place.index]);
        }
        if let Some(id) = &self.flow {
            value["workflow_id"] = json!(id.as_str());
        }
        if let Some(place) = self.place {
            value["workflow_place"] = json!(place);
        }
        if let Some(body) = self.body {
            value["workflow_body"] = json!(body);
        }
        // Keep the original provisional field name so earlier rows still load.
        if let Some(id) = self.pending {
            value["pending_python"] = json!(id);
        }
        if self.end == End::WorkflowStopped {
            value["stop_id"] = json!(self.stop_id.as_ref().map(Id::as_str));
        }
        value
    }

    fn decode(value: &Value) -> Result<Self, Problem> {
        let authored = value["end"] == End::WorkflowStopped.key();
        let pending = value.get("pending_python").map(number).transpose()?;
        if pending.is_some()
            && (value["end"] != End::Failed.key()
                || (value["error"] != Error::PythonUncertain.key()
                    && value["error"] != Error::WebUncertain.key()))
        {
            return Err(Problem::Damaged);
        }
        let flow = value.get("workflow_id");
        let place = value.get("workflow_place").map(number).transpose()?;
        let body = value.get("workflow_body").map(number).transpose()?;
        let extra = [
            authored,
            pending.is_some(),
            flow.is_some(),
            place.is_some(),
            body.is_some(),
            value.get("compare_column").is_some(),
        ];
        fields(
            value,
            11 + extra.into_iter().map(usize::from).sum::<usize>(),
        )?;
        // Every field is there, also one without a value.
        let given = |key: &str| match value.get(key) {
            None => Err(Problem::Damaged),
            Some(Value::Null) => Ok(None),
            Some(value) => Ok(Some(value)),
        };
        let files = value["files"].as_array().ok_or(Problem::Damaged)?;
        let files = files.iter().map(|name| Ok(text(name)?.into()));
        let step = match &value["step"] {
            Value::Null if value.get("step").is_some() => None,
            Value::Array(step) if step.len() == 2 => Some(Step {
                number: step[0]
                    .as_u64()
                    .and_then(|n| n.try_into().ok())
                    .ok_or(Problem::Damaged)?,
                name: text(&step[1])?.into(),
            }),
            _ => return Err(Problem::Damaged),
        };
        Ok(Self {
            pending,
            workflow: text(&value["workflow"])?.into(),
            flow: flow
                .map(|id| Id::new(text(id)?).map_err(|_| Problem::Damaged))
                .transpose()?,
            place,
            body,
            started: UNIX_EPOCH
                .checked_add(Duration::from_millis(number(&value["started"])?))
                .ok_or(Problem::Damaged)?,
            duration: Duration::from_millis(number(&value["duration"])?),
            end: End::from_key(text(&value["end"])?).ok_or(Problem::Damaged)?,
            stop_id: if authored {
                given("stop_id")?
                    .map(|id| Id::new(text(id)?).map_err(|_| Problem::Damaged))
                    .transpose()?
            } else {
                None
            },
            step,
            // A kind of error that this version does not know.
            error: given("error")?
                .map(|error| {
                    let error = Error::from_key(text(error)?).ok_or(Problem::Newer)?;
                    Ok(match (error, compare_column(&value["compare_column"])) {
                        (Error::Column, Some(place)) => Error::CompareColumn(place),
                        (error, _) => error,
                    })
                })
                .transpose()?,
            files: Files {
                names: files.collect::<Result<_, _>>()?,
                more: number(&value["more_files"])?
                    .try_into()
                    .map_err(|_| Problem::Damaged)?,
                folder: value["folder"].as_bool().ok_or(Problem::Damaged)?,
            },
            rows_read: given("rows_read")?.map(number).transpose()?,
            rows_made: given("rows_made")?.map(number).transpose()?,
        })
    }
}

fn number(value: &Value) -> Result<u64, Problem> {
    value.as_u64().ok_or(Problem::Damaged)
}

fn text(value: &Value) -> Result<&str, Problem> {
    value.as_str().ok_or(Problem::Damaged)
}

/// A field this version does not know would be lost on the next save.
fn fields(value: &Value, known: usize) -> Result<(), Problem> {
    let object = value.as_object().ok_or(Problem::Damaged)?;
    if object.len() > known {
        return Err(Problem::Newer);
    }
    Ok(())
}

/// The content of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Log {
    /// Kept beside the entries, so that Off holds in every window.
    recording: bool,
    /// When the user last turned it on or off. A window that could save its
    /// own change only later must not undo a newer one.
    switched: u64,
    /// When the user last cleared the list, so that a window which could not
    /// save yet does not bring older entries back.
    cleared: u64,
    /// Newest first.
    runs: Vec<Run>,
}

impl Default for Log {
    fn default() -> Self {
        Self {
            recording: true,
            switched: 0,
            cleared: 0,
            runs: Vec::new(),
        }
    }
}

impl Log {
    fn decode(bytes: &[u8]) -> Result<Self, Problem> {
        let data: Value = serde_json::from_slice(bytes).map_err(|_| Problem::Damaged)?;
        match data["version"].as_u64() {
            Some(VERSION) => fields(&data, 5)?,
            Some(newer) if newer > VERSION => return Err(Problem::Newer),
            _ => return Err(Problem::Damaged),
        }
        Ok(Self {
            recording: data["recording"].as_bool().ok_or(Problem::Damaged)?,
            switched: number(&data["switched"])?,
            cleared: number(&data["cleared"])?,
            runs: data["runs"]
                .as_array()
                .ok_or(Problem::Damaged)?
                .iter()
                .map(Run::decode)
                .collect::<Result<_, _>>()?,
        })
    }

    fn encode(&self) -> Vec<u8> {
        json!({
            "version": VERSION,
            "recording": self.recording,
            "switched": self.switched,
            "cleared": self.cleared,
            "runs": self.runs.iter().map(Run::encode).collect::<Vec<_>>(),
        })
        .to_string()
        .into_bytes()
    }

    /// Age, count and bytes. The oldest entries go first.
    fn bound(&mut self, now: u64) {
        self.runs.retain(|run| run.kept(now));
        self.runs.sort_by_key(|run| std::cmp::Reverse(run.started));
        self.runs.truncate(MAX_RUNS);
        // Room for the other fields of the file.
        let mut bytes = 256;
        let fits = self.runs.iter().take_while(|run| {
            bytes += run.encode().to_string().len() + 1;
            bytes <= MAX_BYTES
        });
        let fits = fits.count();
        self.runs.truncate(fits);
    }
}

/// What the user and the runs asked for and the file does not hold yet, with
/// the time of each request: another window can have saved a newer one.
#[derive(Default)]
struct Pending {
    clear: Option<u64>,
    recording: Option<(bool, u64)>,
    // The queue time decides which side of a recording switch the run belongs to.
    runs: Vec<(u64, Run)>,
    settlements: Vec<(u64, Run)>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.clear.is_none()
            && self.recording.is_none()
            && self.runs.is_empty()
            && self.settlements.is_empty()
    }

    fn is_off(&self) -> bool {
        matches!(self.recording, Some((false, _)))
    }

    fn apply(&self, log: &mut Log, now: u64) {
        // A time in the future means that the clock was set back since.
        let past = |time: u64| if time > now { 0 } else { time };
        if let Some(at) = self.clear {
            log.runs
                .retain(|run| run.ended() > at && run.ended() <= now);
            log.cleared = at.max(past(log.cleared));
        }
        if let Some((recording, at)) = self.recording
            && at >= past(log.switched)
        {
            log.recording = recording;
            log.switched = at;
        }
        if log.recording {
            let cleared = past(log.cleared);
            let switched = past(log.switched);
            log.runs.extend(
                self.runs
                    .iter()
                    .filter(|(queued, run)| *queued > switched && run.ended() >= cleared)
                    .map(|(_, run)| run.clone()),
            );
        }
        // Never recreate a row removed by Clear, retention, or recording being off.
        for (id, run) in &self.settlements {
            if let Some(old) = log.runs.iter_mut().find(|old| {
                old.pending == Some(*id)
                    && old.started == run.started
                    && old.workflow == run.workflow
            }) {
                *old = run.clone();
            }
        }
        log.bound(now);
    }
}

struct Writer {
    dir: PathBuf,
    asked: Arc<AtomicBool>,
    /// The last content that could be read.
    saved: Option<Log>,
    pending: Pending,
    handled: u64,
    shared: Arc<Mutex<Snapshot>>,
}

impl Writer {
    fn serve(mut self, inbox: mpsc::Receiver<Command>) {
        use mpsc::RecvTimeoutError::{Disconnected, Timeout};
        let mut problem = self.sync();
        loop {
            let soon = matches!(problem, Some(Problem::Busy | Problem::Unavailable))
                && !self.pending.is_empty();
            let next = if soon {
                inbox.recv_timeout(RETRY)
            } else {
                inbox.recv().map_err(|_| Disconnected)
            };
            let mut acknowledge = None;
            match next {
                Ok(Command::Record(run, queued, done)) => {
                    // Another window may have enabled recording since this window
                    // last read the file. Never override a pending local switch.
                    if self.pending.recording.is_none()
                        && self.saved.as_ref().is_some_and(|log| !log.recording)
                        && let Ok((fresh, _)) = read(&self.dir)
                    {
                        self.saved = Some(fresh);
                    }
                    let on = self
                        .pending
                        .recording
                        .map(|(on, _)| on)
                        .or_else(|| self.saved.as_ref().map(|log| log.recording));
                    if on == Some(false) {
                        if let Some(done) = done {
                            let _ = done.send(true); // No write requested.
                        }
                    } else {
                        acknowledge = done;
                        self.pending.runs.push((queued, run.stored()));
                        let extra = self.pending.runs.len().saturating_sub(MAX_RUNS);
                        self.pending.runs.drain(..extra);
                    }
                }
                Ok(Command::Settle(id, run)) => {
                    self.pending.settlements.push((id, run.stored()));
                    let extra = self.pending.settlements.len().saturating_sub(MAX_RUNS);
                    self.pending.settlements.drain(..extra);
                }
                Ok(Command::Recording(on, at)) => {
                    self.handled += 1;
                    self.pending.recording = Some((on, at));
                    if !on {
                        self.pending.runs.clear();
                    }
                }
                Ok(Command::Clear(at)) => {
                    self.handled += 1;
                    self.pending.clear = Some(at);
                    self.pending.runs.clear();
                }
                Ok(Command::Refresh) => self.asked.store(false, Ordering::Release),
                Err(Timeout) => (),
                Ok(Command::Flush(done)) => {
                    if !self.pending.is_empty() {
                        problem = self.sync();
                    }
                    let _ = done.send(self.pending.is_empty());
                    continue;
                }
                Err(Disconnected) => {
                    self.sync_at_close();
                    return;
                }
            }
            problem = self.sync();
            if let Some(done) = acknowledge {
                let _ = done.send(problem.is_none());
            }
        }
    }

    /// Nothing comes after this. On Windows a reader, such as another window or
    /// a virus scanner, can hold the file for a moment and refuse its
    /// replacement, so one refusal is not the end of the last run.
    fn sync_at_close(&mut self) {
        let deadline = Instant::now() + CLOSE_WAIT;
        while !self.pending.is_empty()
            && matches!(self.sync(), Some(Problem::Busy | Problem::Unavailable))
            && Instant::now() + CLOSE_RETRY < deadline
        {
            thread::sleep(CLOSE_RETRY);
        }
    }

    fn sync(&mut self) -> Option<Problem> {
        let now = millis(SystemTime::now());
        let problem = self.save(now).err();
        let mut log = self.saved.clone().unwrap_or_default();
        self.pending.apply(&mut log, now);
        let recording = match problem {
            // Off holds in this window even when it could not be saved.
            _ if self.pending.is_off() => Some(false),
            Some(Problem::Damaged | Problem::Newer) => None,
            _ => self.saved.as_ref().map(|_| log.recording),
        };
        *hold(&self.shared) = Snapshot {
            runs: log.runs,
            recording,
            problem,
            unsaved: Unsaved {
                clear: self.pending.clear.is_some(),
                recording: self.pending.recording.map(|(on, _)| on),
            },
            handled: self.handled,
        };
        problem
    }

    fn save(&mut self, now: u64) -> Result<(), Problem> {
        if self.pending.is_empty() {
            let (log, _) = read(&self.dir)?;
            let outdated = log.runs.iter().any(|run| !run.kept(now));
            self.saved = Some(log);
            if !outdated {
                return Ok(());
            }
        }
        let _lock = lock(&self.dir)?;
        let (found, access) = match read(&self.dir) {
            // Only the user's own Clear replaces what this version cannot read.
            Err(Problem::Damaged | Problem::Newer) if self.pending.clear.is_some() => {
                let recording = self.saved.as_ref().is_some_and(|saved| saved.recording);
                let log = Log {
                    recording,
                    ..Log::default()
                };
                (log, Access::Replace)
            }
            found => found?,
        };
        let mut log = found.clone();
        self.pending.apply(&mut log, now);
        self.saved = Some(found);
        if self.saved.as_ref() != Some(&log) {
            match access {
                Access::ReadOnly => return Err(Problem::ReadOnly),
                Access::Create => write(&self.dir, &log.encode(), Mode::CreateNew)?,
                Access::Replace => write(&self.dir, &log.encode(), Mode::Replace)?,
            }
            self.saved = Some(log);
        }
        remove_stages(&self.dir);
        self.pending = Pending::default();
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Access {
    Create,
    Replace,
    ReadOnly,
}

fn read(dir: &Path) -> Result<(Log, Access), Problem> {
    use Problem::{Damaged, Unavailable};
    match dir.symlink_metadata() {
        Ok(meta) if meta.is_dir() => (),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        _ => return Err(Unavailable),
    }
    let path = dir.join(FILE);
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((Log::default(), Access::Create)),
        meta => meta.map_err(|_| Unavailable)?,
    };
    if !meta.is_file() {
        return Err(Unavailable);
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .and_then(|file| file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| Unavailable)?;
    if bytes.len() > MAX_BYTES {
        return Err(Damaged);
    }
    let access = if meta.permissions().readonly() {
        Access::ReadOnly
    } else {
        Access::Replace
    };
    Ok((Log::decode(&bytes)?, access))
}

/// The lock is a file of its own because the list itself is replaced whole.
fn lock(dir: &Path) -> Result<File, Problem> {
    use Problem::{Busy, Unavailable};
    fs::create_dir_all(dir).map_err(|_| Unavailable)?;
    if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err(Unavailable);
    }
    let path = dir.join(LOCK);
    if path.symlink_metadata().is_ok_and(|meta| !meta.is_file()) {
        return Err(Unavailable);
    }
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| Unavailable)?;
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(fs::TryLockError::WouldBlock) => return Err(Busy),
            Err(fs::TryLockError::Error(_)) => return Err(Unavailable),
        }
    }
}

fn write(dir: &Path, bytes: &[u8], mode: Mode) -> Result<(), Problem> {
    let mut stage = tempfile::Builder::new()
        .prefix(STAGE)
        .tempfile_in(dir)
        .map_err(|_| Problem::Unavailable)?;
    stage.write_all(bytes).map_err(|_| Problem::Unavailable)?;
    match publish(stage, &dir.join(FILE), mode) {
        // Visible already: saving the same runs again would list them twice.
        Ok(()) | Err(PublicationError::VisibleDurabilityUncertain(_)) => Ok(()),
        Err(PublicationError::BeforePublication(_)) => Err(Problem::Unavailable),
    }
}

/// A Studio that died while it wrote can leave a copy of the list behind.
/// Under the lock no other window is writing one.
fn remove_stages(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(STAGE) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60 * 1000;

    fn now() -> u64 {
        millis(SystemTime::now())
    }

    // An entry in the same millisecond as a switch is deliberately ambiguous.
    fn after_switch(log: &RunLog) {
        settle(log);
        thread::sleep(Duration::from_millis(2));
    }

    fn at(started: u64, workflow: &str) -> Run {
        Run {
            pending: None,
            workflow: workflow.into(),
            flow: None,
            place: None,
            body: None,
            started: UNIX_EPOCH + Duration::from_millis(started),
            // Real entries arrive after their end, never before it.
            duration: Duration::ZERO,
            end: End::Finished,
            stop_id: None,
            step: Some(Step {
                number: 2,
                name: "Filter rows".into(),
            }),
            error: None,
            files: Files::default(),
            rows_read: None,
            rows_made: None,
        }
    }

    #[test]
    fn compare_column_places_round_trip_in_numbers_only() {
        let mut run = at(now(), "Orders");
        run.end = End::Failed;
        run.error = Some(Error::Column);
        for place in [json!([0, 1, 7]), json!([1, 0, 15])] {
            let mut row = run.encode();
            row["compare_column"] = place.clone();
            let log = json!({
                "version": 1, "recording": true, "switched": 0, "cleared": 0, "runs": [row]
            });
            let loaded = Log::decode(log.to_string().as_bytes()).unwrap();
            assert_eq!(loaded.runs[0].encode()["compare_column"], place);
            assert_eq!(loaded.runs[0].encode()["error"], "column");
        }
    }

    #[test]
    fn old_entries_and_bad_compare_column_places_leave_the_failure_intact() {
        let mut run = at(now(), "Orders");
        run.end = End::Failed;
        run.error = Some(Error::Column);
        let old = run.encode();
        assert_eq!(Run::decode(&old), Ok(run.clone()));
        for place in [
            json!([2, 0, 0]),
            json!([0, 2, 0]),
            json!([0, 0, 8]),
            json!([1, 1, 16]),
            json!([1, 1, -1]),
            json!([0, 1]),
            json!([1, 0, 1, 0]),
            json!(["match", "B", "Price"]),
            Value::Null,
        ] {
            let mut row = old.clone();
            row["compare_column"] = place;
            assert_eq!(Run::decode(&row), Ok(run.clone()));
        }
    }

    #[test]
    fn python_settlement_is_specific_to_one_record_and_cannot_undo_clear() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        let mut initial = at(now(), "same");
        initial.end = End::Failed;
        initial.error = Some(Error::PythonUncertain);
        let (first, _) = log.begin_provisional(initial.clone());
        let (second, _) = log.begin_provisional(initial.clone());
        settle(&log);
        let mut done = initial.clone();
        done.end = End::Finished;
        done.error = None;
        second.settle(done.clone());
        settle(&log);
        let runs = open(dir.path()).snapshot().runs;
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].pending, Some(first.id));
        assert_eq!(runs[1], done);
        log.clear();
        settle(&log);
        first.settle(done);
        settle(&log);
        assert!(log.snapshot().runs.is_empty());
        log.set_recording(false);
        settle(&log);
        let (off, _) = log.begin_provisional(initial.clone());
        settle(&log);
        log.set_recording(true);
        settle(&log);
        off.settle(initial);
        settle(&log);
        assert!(log.snapshot().runs.is_empty());
    }

    fn settle(log: &RunLog) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !log.flush(Duration::from_secs(60)) {
            assert!(Instant::now() < deadline, "{:?}", log.snapshot());
        }
    }

    fn open(dir: &Path) -> RunLog {
        let log = RunLog::open(dir.into());
        log.flush(Duration::from_secs(60));
        log
    }

    fn names(log: &RunLog) -> Vec<String> {
        let runs = log.snapshot().runs;
        runs.into_iter().map(|run| run.workflow).collect()
    }

    fn put(dir: &Path, runs: Vec<Run>) {
        let log = Log {
            runs,
            ..Log::default()
        };
        fs::write(dir.join(FILE), log.encode()).unwrap();
    }

    #[test]
    fn only_a_workflow_stop_saves_a_valid_control_id() {
        let mut run = at(now(), "Orders");
        run.end = End::WorkflowStopped;
        run.stop_id = Some(Id::new("finish").unwrap());
        let mut wire = run.encode();
        assert_eq!(wire["end"], "workflow_stopped");
        assert_eq!(wire["stop_id"], "finish");
        assert_eq!(Run::decode(&wire), Ok(run));
        wire["stop_id"] = json!("../file");
        assert_eq!(Run::decode(&wire), Err(Problem::Damaged));
        wire["end"] = json!("stopped");
        assert_eq!(Run::decode(&wire), Err(Problem::Newer));
    }

    #[test]
    fn the_place_of_a_workflow_is_kept_without_its_path() {
        let [flow, other] = ["flow", "other"].map(|id| Id::new(id).unwrap());
        let [a, b] = ["/secret/A/x.lwflow", "/secret/B/x.lwflow"].map(Path::new);
        assert_eq!(place_of(&flow, a), place_of(&flow, a));
        assert_ne!(place_of(&flow, a), place_of(&flow, b));
        assert_ne!(place_of(&flow, a), place_of(&other, a));
        let run = Run {
            place: Some(place_of(&flow, a)),
            flow: Some(flow),
            ..at(now(), "x")
        };
        let wire = run.encode();
        assert!(!wire.to_string().contains("secret"));
        assert_eq!(Run::decode(&wire), Ok(run.stored()));
    }

    #[test]
    fn the_file_holds_exactly_the_agreed_fields_and_gives_them_back() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("Lensweft");
        let start = now();
        let log = open(&data);
        assert!(!data.exists(), "opening an empty list writes nothing");
        assert_eq!(log.snapshot().recording, Some(true));
        let ends = [
            End::Finished,
            End::Failed,
            End::Stopped,
            End::BusinessReason,
            End::FinishedAfterErrors,
        ];
        let chosen = |count| Files::of(vec![r"C:\secret\Đơn hàng.csv".into(); count], count == 5);
        let runs = ends.map(|end| Run {
            error: (end == End::Failed).then_some(Error::RepeatedKey),
            files: chosen(end as usize * 5),
            rows_read: (end == End::Finished).then_some(5_000_000_000),
            rows_made: (end == End::Finished).then_some(0),
            duration: Duration::from_micros(5_400),
            end,
            step: (end != End::Failed).then(|| Step {
                number: 7,
                name: "Đọc tệp CSV".into(),
            }),
            ..at(start + end as u64, "Đối soát hóa đơn")
        });
        for run in &runs {
            log.record(run.clone());
        }
        settle(&log);
        let mut newest_first = runs.map(Run::stored).to_vec();
        newest_first.reverse();
        assert_eq!(log.snapshot().runs, newest_first);
        assert_eq!(open(&data).snapshot().runs, newest_first);
        let step = json!([7, "Đọc tệp CSV"]);
        let entry = |ago: u64, end: &str, step: &Value| {
            json!({
                "workflow": "Đối soát hóa đơn", "started": start + ago,
                "duration": 5, "end": end, "step": step,
                "error": (end == "failed").then_some("repeated_key"),
                "files": vec!["Đơn hàng.csv"; (ago as usize * 5).min(8)],
                "more_files": (ago as usize * 5).saturating_sub(8),
                "folder": ago == 1,
                "rows_read": (ago == 0).then_some(5_000_000_000_u64),
                "rows_made": (ago == 0).then_some(0),
            })
        };
        let file: Value = serde_json::from_slice(&fs::read(data.join(FILE)).unwrap()).unwrap();
        assert_eq!(
            file,
            json!({
                "version": 1, "recording": true, "switched": 0, "cleared": 0,
                "runs": [
                    entry(4, "finished_after_errors", &step),
                    entry(3, "business_reason", &step), entry(2, "stopped", &step),
                    entry(1, "failed", &Value::Null), entry(0, "finished", &step),
                ],
            })
        );
    }

    #[test]
    fn a_name_is_one_bounded_line_and_never_a_full_path() {
        for (given, kept) in [
            ("  Invoices 10/2026 ", "Invoices 10/2026"),
            (r"C:\Users\sample\intake.lwflow", "intake.lwflow"),
            ("d:/work/intake.lwflow", "intake.lwflow"),
            (r"\\server\share\intake.lwflow", "intake.lwflow"),
            ("/home/sample/flows/", "flows"),
            ("two\nlines\tand\u{7}bell", "two lines and bell"),
            ("", ""),
            ("/", ""),
        ] {
            assert_eq!(tidy(given), kept);
        }
        let full = "ệ".repeat(MAX_NAME);
        assert_eq!(tidy(&full), full);
        assert_eq!(file_name("/orders/2026-10.csv"), "2026-10.csv");
        assert_eq!(file_name(r"C:\orders\2026-10.csv"), "2026-10.csv");
        assert_eq!(file_name("orders/2026-10.csv"), "2026-10.csv");
        let cut = tidy(&format!("{full}ệ"));
        assert_eq!(cut.chars().count(), MAX_NAME);
        assert!(cut.ends_with("ệ…"));

        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        let mut run = at(now(), "/home/sample/secret/intake.lwflow");
        run.step.as_mut().unwrap().name = r"C:\secret\rows.csv".into();
        log.record(run);
        settle(&log);
        let file = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!file.contains("secret"), "{file}");
    }

    #[test]
    fn entries_go_after_ninety_days_even_without_a_new_run() {
        let now = now();
        assert!(at(now - 90 * DAY, "").kept(now));
        assert!(!at(now - 90 * DAY - 1, "").kept(now));
        assert!(!at(now + 90 * DAY + 1, "").kept(now), "a clock far ahead");

        let dir = tempfile::tempdir().unwrap();
        put(
            dir.path(),
            vec![at(now - 89 * DAY, "young"), at(now - 91 * DAY, "old")],
        );
        assert_eq!(names(&open(dir.path())), ["young"]);
        let file = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(
            file.contains("young") && !file.contains("\"old\""),
            "{file}"
        );
    }

    #[test]
    fn count_and_bytes_are_bounded_and_the_oldest_go_first() {
        let start = now() - 2 * MAX_RUNS as u64;
        let mut many = Log {
            runs: (0..MAX_RUNS as u64 + 3)
                .map(|i| at(start + i, "x"))
                .collect(),
            ..Log::default()
        };
        many.bound(now());
        assert_eq!(many.runs.len(), MAX_RUNS);
        assert_eq!(
            many.runs[0].started,
            at(start + MAX_RUNS as u64 + 2, "").started
        );

        let dir = tempfile::tempdir().unwrap();
        // Two bytes in JSON for each quote, four for each of the others.
        let long = |i: u64| {
            let mut run = at(start + i, &"\"😀".repeat(MAX_NAME / 2));
            run.step.as_mut().unwrap().name = "😀".repeat(MAX_NAME);
            run
        };
        let mut wide = Log {
            runs: (0..MAX_RUNS as u64).map(long).collect(),
            switched: u64::MAX,
            cleared: u64::MAX,
            recording: false,
        };
        wide.bound(now());
        let kept = wide.runs.len();
        assert!((400..MAX_RUNS).contains(&kept), "{kept}");
        assert_eq!(wide.runs[0], long(MAX_RUNS as u64 - 1));
        let bytes = wide.encode();
        assert!(bytes.len() <= MAX_BYTES && bytes.len() > MAX_BYTES - 2048);
        fs::write(dir.path().join(FILE), &bytes).unwrap();
        assert_eq!(read(dir.path()).unwrap().0, wide);
    }

    #[test]
    fn off_holds_in_every_window_and_keeps_the_list_until_clear() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (open(dir.path()), open(dir.path()));
        a.record(at(now(), "before"));
        settle(&a);
        a.set_recording(false);
        a.record(at(now(), "a while off"));
        settle(&a);
        b.record(at(now(), "b while off"));
        settle(&b);
        for log in [&a, &b, &open(dir.path())] {
            assert_eq!(names(log), ["before"]);
            assert_eq!(log.snapshot().recording, Some(false));
        }
        a.clear();
        settle(&a);
        b.refresh();
        settle(&b);
        assert!(names(&b).is_empty());
        assert_eq!(b.snapshot().recording, Some(false), "Clear is not On");
        b.set_recording(true);
        after_switch(&b);
        b.record(at(now(), "on again"));
        settle(&b);
        assert_eq!(names(&open(dir.path())), ["on again"]);
        a.record(at(now(), "other window"));
        settle(&a);
        assert_eq!(names(&open(dir.path())).len(), 2);
    }

    #[test]
    fn a_run_queued_in_the_switch_millisecond_is_not_recorded() {
        let time = now();
        let mut log = Log {
            switched: time,
            ..Log::default()
        };
        Pending {
            runs: vec![(time, at(time, "ambiguous"))],
            ..Pending::default()
        }
        .apply(&mut log, time);
        assert!(log.runs.is_empty());
    }

    #[test]
    fn two_windows_writing_at_once_keep_every_entry() {
        let dir = tempfile::tempdir().unwrap();
        let start = now();
        let windows = [open(dir.path()), open(dir.path())];
        let barrier = std::sync::Barrier::new(2);
        thread::scope(|scope| {
            for (w, log) in windows.iter().enumerate() {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    for i in 0..20 {
                        log.record(at(start + i, &format!("{w}-{i}")));
                    }
                    settle(log);
                });
            }
        });
        let mut saved = names(&open(dir.path()));
        saved.sort();
        let mut expected: Vec<_> = (0..2)
            .flat_map(|w| (0..20).map(move |i| format!("{w}-{i}")))
            .collect();
        expected.sort();
        assert_eq!(saved, expected);
    }

    #[test]
    fn turning_recording_back_on_never_recovers_runs_queued_while_off() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        log.set_recording(false);
        settle(&log);
        let held = lock(dir.path()).unwrap();
        let (receipt, saved) = log.begin_provisional(at(now(), "off"));
        log.record(at(now(), "also off"));
        log.set_recording(true);
        assert!(saved.recv_timeout(LAST_WAIT).unwrap());
        assert!(!log.flush(Duration::from_secs(5)));
        drop(held);
        receipt.settle(at(now(), "off"));
        settle(&log);
        assert!(names(&open(dir.path())).is_empty());

        let held = lock(dir.path()).unwrap();
        log.record(at(now(), "queued"));
        log.set_recording(false);
        log.set_recording(true);
        assert!(!log.flush(Duration::from_secs(5)));
        drop(held);
        settle(&log);
        assert!(names(&open(dir.path())).is_empty());
    }

    #[test]
    fn a_busy_file_keeps_the_entry_here_and_saves_it_later() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        let other = lock(dir.path()).unwrap();
        log.record(at(now(), "waits"));
        assert!(!log.flush(Duration::from_secs(60)));
        assert_eq!(log.snapshot().problem, Some(Problem::Busy));
        assert_eq!(names(&log), ["waits"]);
        assert!(!dir.path().join(FILE).exists());
        drop(other);
        // No command: the list tries again by itself.
        let deadline = Instant::now() + Duration::from_secs(60);
        while log.snapshot().problem.is_some() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(names(&open(dir.path())), ["waits"]);

        // Off holds from the moment the user asks, saved or not.
        let other = lock(dir.path()).unwrap();
        log.set_recording(false);
        log.record(at(now(), "while off"));
        assert!(!log.flush(Duration::from_secs(60)));
        assert_eq!(log.snapshot().recording, Some(false));
        log.set_recording(true);
        drop(other);
        settle(&log);
        assert_eq!(names(&open(dir.path())), ["waits"]);
    }

    #[test]
    fn closing_the_window_still_saves_what_was_handed_over() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        log.record(at(now(), "last"));
        drop(log);
        let deadline = Instant::now() + Duration::from_secs(60);
        while names(&open(dir.path())) != ["last"] {
            assert!(Instant::now() < deadline);
        }

        // Also what could not be saved until now.
        let file = dir.path().join(FILE);
        let writable = fs::metadata(&file).unwrap().permissions();
        let mut fixed = writable.clone();
        fixed.set_readonly(true);
        fs::set_permissions(&file, fixed).unwrap();
        let log = open(dir.path());
        log.record(at(now() + 1000, "later"));
        assert!(!log.flush(Duration::from_secs(60)));
        assert_eq!(log.snapshot().problem, Some(Problem::ReadOnly));
        fs::set_permissions(&file, writable).unwrap();
        drop(log);
        while names(&open(dir.path())) != ["later", "last"] {
            assert!(Instant::now() < deadline);
        }
    }

    /// Another window holds the lock for longer than one try waits.
    fn hold_the_lock(dir: &Path) -> thread::JoinHandle<()> {
        let held = lock(dir).unwrap();
        thread::spawn(move || {
            thread::sleep(LOCK_WAIT * 3);
            drop(held);
        })
    }

    #[test]
    fn a_window_that_is_gone_tries_again_while_another_one_is_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        settle(&log);
        let other = hold_the_lock(dir.path());
        log.record(at(now(), "last"));
        drop(log);
        other.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while names(&open(dir.path())) != ["last"] {
            assert!(Instant::now() < deadline);
        }
    }

    #[test]
    fn the_end_of_the_application_waits_for_the_list_but_not_for_ever() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        settle(&log);
        let other = hold_the_lock(dir.path());
        log.record(at(now(), "last"));
        assert!(log.close(Duration::from_secs(60)));
        assert_eq!(names(&open(dir.path())), ["last"]);
        other.join().unwrap();

        // What waiting cannot help returns at once.
        fs::write(dir.path().join(FILE), b"{").unwrap();
        let log = open(dir.path());
        log.record(at(now(), "after"));
        let start = Instant::now();
        assert!(!log.close(Duration::from_secs(600)));
        assert!(start.elapsed() < Duration::from_secs(300));

        // The other one never lets go.
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        settle(&log);
        let held = lock(dir.path()).unwrap();
        log.record(at(now(), "kept waiting"));
        assert!(!log.close(LOCK_WAIT * 3));
        drop(held);
    }

    #[test]
    fn clear_reaches_entries_another_window_could_not_save_yet() {
        let cleared = now() - 1000;
        let waiting = Pending {
            runs: vec![
                (now(), at(cleared - 500, "older")),
                (now(), at(cleared + 500, "newer")),
            ],
            ..Pending::default()
        };
        let mut log = Log {
            cleared,
            ..Log::default()
        };
        waiting.apply(&mut log, now());
        assert_eq!(log.runs, [at(cleared + 500, "newer")]);
        // The clock was set back after that Clear: it says nothing about now.
        log.runs.clear();
        waiting.apply(&mut log, cleared - 100);
        assert_eq!(log.runs.len(), 2);

        // Through the file: this window waits for the lock while another clears.
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        let other = lock(dir.path()).unwrap();
        log.record(at(now() - 1000, "before the clear"));
        assert!(!log.flush(Duration::from_secs(60)));
        let mut emptied = Log::default();
        Pending {
            clear: Some(now()),
            ..Pending::default()
        }
        .apply(&mut emptied, now());
        write(dir.path(), &emptied.encode(), Mode::CreateNew).unwrap();
        drop(other);
        settle(&log);
        assert!(names(&log).is_empty());
        assert!(names(&open(dir.path())).is_empty());
    }

    #[test]
    fn a_request_saved_late_does_not_undo_a_newer_one_of_another_window() {
        let now = now();
        let ask = |clear, recording| Pending {
            clear,
            recording,
            ..Pending::default()
        };
        let file = Log {
            recording: false,
            switched: now - 100,
            cleared: now - 100,
            runs: vec![at(now - 50, "after"), at(now - 200, "before")],
        };
        let after = |pending: Pending, now: u64| {
            let mut log = file.clone();
            pending.apply(&mut log, now);
            log
        };
        assert!(!after(ask(None, Some((true, now - 101))), now).recording);
        assert!(after(ask(None, Some((true, now - 100))), now).recording);
        // The clock was set back after the newer change.
        assert!(after(ask(None, Some((true, now - 300))), now - 250).recording);

        let late = after(ask(Some(now - 150), None), now);
        assert_eq!(late.runs, [at(now - 50, "after")]);
        assert_eq!(late.cleared, now - 100);
        assert!(after(ask(Some(now), None), now).runs.is_empty());
        // An entry from a clock that ran ahead is not newer than the Clear.
        assert!(after(ask(Some(now - 60), None), now - 60).runs.is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_read_stays_as_it_is_until_the_user_clears_it() {
        use Problem::{Damaged, Newer};
        let entry = |field: &str, value: Value| {
            let mut data: Value = serde_json::from_slice(
                &Log {
                    runs: vec![at(now(), "kept")],
                    ..Log::default()
                }
                .encode(),
            )
            .unwrap();
            data["runs"][0][field] = value;
            data.to_string().into_bytes()
        };
        assert!(Log::decode(&entry("duration", 6.into())).is_ok());
        let mut too_long = Log::default().encode();
        too_long.resize(MAX_BYTES + 1, b' ');
        for (bytes, problem) in [
            (Vec::new(), Damaged),
            (
                br#"{"version":1,"recording":true,"switched":0,"cleared":0,"runs":["#.to_vec(),
                Damaged,
            ),
            (
                br#"{"version":1,"recording":true,"switched":0,"cleared":0}"#.to_vec(),
                Damaged,
            ),
            (b"[]".to_vec(), Damaged),
            (br#"{"version":0}"#.to_vec(), Damaged),
            (too_long, Damaged),
            (entry("duration", (-1).into()), Damaged),
            (entry("end", "vanished".into()), Damaged),
            (entry("step", json!(["2", "name"])), Damaged),
            (entry("rows_read", (-1).into()), Damaged),
            (entry("files", json!([1])), Damaged),
            (entry("error", 1.into()), Damaged),
            (entry("error", "from later".into()), Newer),
            (entry("note", "from later".into()), Newer),
            (br#"{"version":2}"#.to_vec(), Newer),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join(FILE);
            fs::write(&file, &bytes).unwrap();
            let log = open(dir.path());
            assert_eq!(log.snapshot().problem, Some(problem));
            assert_eq!(log.snapshot().recording, None);
            log.record(at(now(), "only here"));
            assert!(!log.flush(Duration::from_secs(60)));
            assert_eq!(names(&log), ["only here"]);
            log.set_recording(true);
            assert!(!log.flush(Duration::from_secs(60)));
            log.set_recording(false);
            log.record(at(now(), "while off"));
            assert!(!log.flush(Duration::from_secs(60)));
            assert!(names(&log).is_empty());
            assert_eq!(log.snapshot().recording, Some(false));
            drop(log);
            assert_eq!(fs::read(&file).unwrap(), bytes);

            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join(FILE), &bytes).unwrap();
            let log = open(dir.path());
            log.clear();
            settle(&log);
            let after = log.snapshot();
            assert_eq!((after.problem, after.recording), (None, Some(false)));
            log.set_recording(true);
            after_switch(&log);
            log.record(at(now(), "new list"));
            settle(&log);
            assert_eq!(names(&open(dir.path())), ["new list"]);
        }
    }

    #[test]
    fn a_window_that_saw_recording_on_keeps_it_after_replacing_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        let log = open(dir.path());
        log.record(at(now(), "first"));
        settle(&log);
        fs::write(dir.path().join(FILE), b"{").unwrap();
        log.record(at(now(), "second"));
        assert!(!log.flush(Duration::from_secs(60)));
        assert_eq!(log.snapshot().problem, Some(Problem::Damaged));
        log.clear();
        log.record(at(now(), "third"));
        settle(&log);
        assert_eq!(names(&open(dir.path())), ["third"]);
        assert_eq!(log.snapshot().recording, Some(true));
    }

    #[test]
    fn a_folder_or_file_the_system_refuses_only_affects_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("a file, not a folder");
        fs::write(&blocked, b"other").unwrap();
        let folder = dir.path().join("folder in the way");
        fs::create_dir_all(folder.join(FILE)).unwrap();
        for place in [&blocked, &folder] {
            let log = open(place);
            log.record(at(now(), "only here"));
            assert!(!log.flush(Duration::from_secs(60)));
            assert_eq!(log.snapshot().problem, Some(Problem::Unavailable));
            assert_eq!(names(&log), ["only here"]);
        }
        assert_eq!(fs::read(&blocked).unwrap(), b"other");
        assert!(folder.join(FILE).is_dir());

        put(dir.path(), vec![at(now(), "saved")]);
        let file = dir.path().join(FILE);
        let before = fs::read(&file).unwrap();
        let writable = fs::metadata(&file).unwrap().permissions();
        let mut fixed = writable.clone();
        fixed.set_readonly(true);
        fs::set_permissions(&file, fixed).unwrap();
        let log = open(dir.path());
        log.record(at(now() + 1, "only here"));
        log.clear();
        assert!(!log.flush(Duration::from_secs(60)));
        assert_eq!(log.snapshot().problem, Some(Problem::ReadOnly));
        assert_eq!(fs::read(&file).unwrap(), before);
        fs::set_permissions(&file, writable).unwrap();
        settle(&log);
        assert!(names(&open(dir.path())).is_empty());
    }

    #[test]
    fn the_next_save_removes_a_copy_that_a_crash_left_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".run-log-orphan"), b"old names").unwrap();
        fs::write(dir.path().join("ui-prefs.json"), b"{}").unwrap();
        let log = open(dir.path());
        log.record(at(now(), "x"));
        settle(&log);
        let mut left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, [FILE, LOCK, "ui-prefs.json"]);
    }

    /// The reader of a workflow's file lists all fields that it knows.
    #[test]
    fn every_field_of_a_workflow_counts_or_is_only_seen() {
        const DOES: [&[&str]; 3] = [
            &[
                "schema_version",
                "variables",
                "resources",
                "subflows",
                "body",
            ],
            &["id", "variables", "body"],
            &[
                "kind",
                "id",
                "action",
                "version",
                "inputs",
                "outputs",
                "policy",
                "items",
                "item",
                "cells",
                "body",
                "subflow",
                "attempts",
                "wait_seconds",
                "catch",
                "condition",
                "then",
                "else",
            ],
        ];
        let reader = include_str!("../../crates/lensweft-editor/src/workflow/v1.rs");
        let fields = |of: &str| {
            let lists = reader.split("only(").skip(1).filter_map(|call| {
                let (value, rest) = call.split_once(',')?;
                (value.trim() == of).then(|| rest.split_once(']').unwrap().0)
            });
            let names = lists.flat_map(|list| list.split('"').skip(1).step_by(2));
            names.collect::<std::collections::BTreeSet<_>>()
        };
        for (at, of) in ["root", "wire", "node"].into_iter().enumerate() {
            let known: std::collections::BTreeSet<_> =
                DOES[at].iter().chain(SEEN[at]).copied().collect();
            assert_eq!(
                known.len(),
                DOES[at].len() + SEEN[at].len(),
                "{of}: on one side"
            );
            assert_eq!(fields(of), known, "{of}");
        }
    }

    #[test]
    fn only_what_a_workflow_does_changes_its_fingerprint() {
        let wire = |change: &dyn Fn(&mut Value)| {
            let mut wire = json!({
                "schema_version": 1, "workflow_id": "a", "revision": 1, "name": "A",
                "layout": {"positions": {}}, "variables": [], "resources": [],
                "subflows": [{"id": "s", "name": "S", "variables": [], "layout": {}, "body": [
                    {"kind": "stop", "id": "inner", "label": "Inner", "version": 1},
                ]}],
                "body": [{"kind": "if", "id": "i", "label": "I", "condition": true, "then": [
                    {"kind": "action", "id": "log", "label": "Log", "action": "system.log",
                     "version": 1, "inputs": {"label": "given"}, "outputs": {}},
                ], "else": []}],
            });
            change(&mut wire);
            body_of(&serde_json::to_vec(&wire).unwrap()).unwrap()
        };
        let was = wire(&|_| {});
        for (at, change) in [
            (
                0,
                &(|w: &mut Value| w["name"] = json!("B")) as &dyn Fn(&mut Value),
            ),
            (1, &|w| w["revision"] = json!(2)),
            (2, &|w| w["layout"]["positions"]["i"] = json!([1, 2])),
            (3, &|w| w["body"][0]["then"][0]["label"] = json!("Other")),
            (4, &|w| w["subflows"][0]["name"] = json!("T")),
            (5, &|w| {
                w["subflows"][0]["body"][0]["label"] = json!("Other")
            }),
        ] {
            assert_eq!(wire(change), was, "seen {at}");
        }
        for (at, change) in [
            (
                0,
                &(|w: &mut Value| w["body"][0]["condition"] = json!(false)) as &dyn Fn(&mut Value),
            ),
            (1, &|w| {
                w["body"][0]["then"][0]["inputs"]["label"] = json!("other")
            }),
            (2, &|w| w["subflows"][0]["body"][0]["kind"] = json!("break")),
            (3, &|w| w["variables"] = json!([{"id": "v"}])),
        ] {
            assert_ne!(wire(change), was, "does {at}");
        }
    }
}
