//! The result of one step while its form is open. What the steps before it gave
//! is kept, so a changed form runs only that step again.
use super::{
    execute, rounds, Branch, Budget, Date, Failure, FileClaim, FileHost, FileInfo, FileRead,
    FileVersion, Flow, Host, Id, Node, Operation, Scalar, Step, Trace, Value, WorkflowDocument,
};
use super::{ReadCheck, ReadPlace, RunKey};
use crate::{csv::DataTable, ReadError};
use lensweft_editor::{workflow::column_identity::ColumnRef, Retry, Subflow};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    time::Duration,
};

/// Everything the steps before one step gave, in memory only: whole tables of the
/// user, intentionally without Debug. The host drops it when the form or the
/// workflow is closed, and must not log or store it.
#[derive(Default)]
pub struct StepPreview {
    kept: Option<Kept>,
    prefix_verified: bool,
    sample_sources: Vec<Id>,
    sampled: bool,
    /// The loops around the step, when the last call ran on kept tables and so
    /// has no event of them.
    pub(super) reused: Vec<(Id, usize)>,
}

impl StepPreview {
    pub const SAMPLE_ROWS: usize = 200;

    /// Let an authoring preview run the real step on at most this many rows
    /// from each selected table. Cached upstream tables stay whole.
    pub fn sample_tables(&mut self, sources: Vec<Id>) {
        self.sample_sources = sources;
    }

    pub fn sampled(&self) -> bool {
        self.sampled
    }

    /// Whether the next preview may need to read the files again.
    pub fn is_empty(&self) -> bool {
        self.kept.is_none()
    }

    /// A table that a step before this one gave.
    #[must_use]
    pub fn table(&self, id: &Id) -> Option<&DataTable> {
        match self.kept.as_ref()?.values.get(id)? {
            Value::Table(table) => Some(table),
            _ => None,
        }
    }

    /// A prefix table whose contributing versions were verified during this
    /// attempt, even if the target step was interrupted.
    #[must_use]
    pub fn verified_table(&self, id: &Id) -> Option<&DataTable> {
        self.prefix_verified.then(|| self.table(id)).flatten()
    }

    pub(super) fn begin_attempt(&mut self) {
        self.prefix_verified = false;
        self.sampled = false;
        self.reused.clear();
    }

    /// Forget everything, to read the files again.
    pub fn clear(&mut self) {
        self.kept = None;
        self.prefix_verified = false;
    }

    /// Run the last step of `plan`, which was cut after it, on what the steps
    /// before it gave: kept from the last time, or made now. The values that are
    /// returned are only those of the step, and none when it was not reached.
    pub(super) fn execute(
        &mut self,
        mut plan: Vec<Step<'_>>,
        made_from: MadeFrom,
        inputs: &HashMap<Id, Value>,
        files: &dyn FileHost,
        trace: &mut Trace<'_>,
        budget: &mut Budget<'_>,
    ) -> Result<(Flow, HashMap<Id, Value>), Failure> {
        let Some((last, way)) = take_last(&mut plan, &made_from.step) else {
            // An If or a loop: its form shows no table of its own.
            return Err(Failure::UnsupportedAction);
        };
        let place = way.map(|(id, branch)| (id.clone(), branch));
        // Taken out, so that nothing half done stays after a panic. The old
        // tables are freed before new ones are made: both could be too much.
        let check = || budget.poll().map_err(ReadError::Wait);
        let kept = self.kept.take().filter(|kept| {
            kept.place == place
                && kept.made_from.still_holds(&made_from)
                && kept.cacheable
                && verify_versions(files, &check, kept.files.iter())
        });
        let mut kept = if let Some(kept) = kept {
            self.prefix_verified = true;
            self.reused.clone_from(&kept.rounds);
            let spent = budget
                .charge(kept.bytes)
                .and_then(|()| budget.charge_data(kept.data));
            if let Err(error) = spent {
                self.kept = Some(kept);
                return Err(error);
            }
            kept
        } else {
            skip_waits(&mut plan);
            let (bytes, data) = (budget.bytes, budget.data);
            let mut values = HashMap::new();
            let observed = ReadVersions::new(files);
            let flow = execute(&plan, inputs, &observed, &mut values, trace, budget, None)?;
            if flow != Flow::Next {
                return Ok((flow, HashMap::new()));
            }
            if !way.is_none_or(|(id, branch)| trace.took(id, branch)) {
                return Ok((Flow::Next, HashMap::new()));
            }
            let versions = observed.versions.into_inner();
            let check = || budget.poll().map_err(ReadError::Wait);
            if observed.changed.get() || !verify_versions(files, &check, versions.iter()) {
                budget.check()?;
                return Err(Failure::File(ReadError::Changed));
            }
            self.prefix_verified = !observed.unknown.get();
            Kept {
                made_from,
                cacheable: self.prefix_verified && versions.len() <= 256,
                files: versions,
                place,
                values,
                bytes: budget.bytes - bytes,
                data: budget.data - data,
                rounds: rounds(trace.events, trace.around),
            }
        };
        let Step::Action { operation, .. } = &last else {
            unreachable!("only an action is taken")
        };
        let outputs: Vec<_> = operation.outputs().into_iter().map(|(id, _)| id).collect();
        // The step can give a new value to a variable that a step before it set.
        let covered: Vec<_> = outputs
            .iter()
            .filter_map(|id| kept.values.remove_entry(*id))
            .collect();
        let mut whole = Vec::new();
        for id in &self.sample_sources {
            if let Some(Value::Table(table)) = kept.values.get_mut(id) {
                if table.rows.len() <= Self::SAMPLE_ROWS {
                    continue;
                }
                let sample = DataTable {
                    columns: table.columns.clone(),
                    kinds: table.kinds.clone(),
                    rows: table.rows[..Self::SAMPLE_ROWS].to_vec(),
                };
                whole.push((id.clone(), Value::Table(std::mem::replace(table, sample))));
            }
        }
        self.sampled = !whole.is_empty();
        let mut last = [last];
        skip_waits(&mut last);
        let values = &mut kept.values;
        let observed = ReadVersions::new(files);
        let result = execute(&last, inputs, &observed, values, trace, budget, None);
        let target = observed.versions.into_inner();
        let given = outputs
            .iter()
            .filter_map(|id| kept.values.remove_entry(*id))
            .collect();
        kept.values.extend(whole);
        kept.values.extend(covered);
        if let Err(error) = budget.check() {
            // The prefix was complete before the interruption. The next visit
            // still checks its versions before reusing it.
            self.kept = Some(kept);
            return Err(error);
        }
        let check = || budget.poll().map_err(ReadError::Wait);
        if observed.changed.get()
            || !verify_versions(files, &check, kept.files.iter().chain(&target))
        {
            budget.check()?;
            return Err(Failure::File(ReadError::Changed));
        }
        self.kept = Some(kept);
        result.map(|flow| (flow, given))
    }
}

/// The innermost container around a step, and the arm that has the step.
type Way<'a> = Option<(&'a Id, Branch)>;

/// Take the step out of a plan that was cut after it. None for an If or a loop.
fn take_last<'a>(plan: &mut Vec<Step<'a>>, step: &Id) -> Option<(Step<'a>, Way<'a>)> {
    match plan.last_mut()? {
        Step::Action { id, .. } if *id == step => plan.pop().map(|step| (step, None)),
        Step::ForEach { id, body, .. } if *id != step => {
            let id = *id;
            take_last(body, step).map(|(step, way)| (step, way.or(Some((id, Branch::Body)))))
        }
        Step::If {
            id,
            then_steps,
            else_steps,
            ..
        } if *id != step => {
            let id = *id;
            let (branch, steps) = if then_steps.is_empty() {
                (Branch::Else, else_steps)
            } else {
                (Branch::Then, then_steps)
            };
            take_last(steps, step).map(|(step, way)| (step, way.or(Some((id, branch)))))
        }
        Step::Try {
            id,
            body,
            catch_steps,
            ..
        } if *id != step => {
            let id = *id;
            let (branch, steps) = if body.is_empty() {
                (Branch::Catch, catch_steps)
            } else {
                (Branch::Try, body)
            };
            take_last(steps, step).map(|(step, way)| (step, way.or(Some((id, branch)))))
        }
        _ => None,
    }
}

/// A pause changes no value, and nobody waits for one while a form is open.
fn skip_waits(steps: &mut [Step<'_>]) {
    for step in steps {
        match step {
            Step::Action {
                operation: Operation::Wait(pause),
                ..
            } => *pause = Duration::ZERO,
            Step::Control { .. } | Step::Action { .. } => {}
            Step::ForEach { body, .. } | Step::Call { body, .. } => skip_waits(body),
            Step::Try {
                retry,
                body,
                catch_steps,
                ..
            } => {
                *retry = Retry::new(retry.attempts(), 0).unwrap_or(Retry::ONCE);
                skip_waits(body);
                skip_waits(catch_steps);
            }
            Step::If {
                then_steps,
                else_steps,
                ..
            } => {
                skip_waits(then_steps);
                skip_waits(else_steps);
            }
        }
    }
}

struct Kept {
    made_from: MadeFrom,
    files: Versions,
    cacheable: bool,
    /// The innermost If or loop around the step, and the arm with the step. The
    /// steps before it alone do not tell where it stands.
    place: Option<(Id, Branch)>,
    values: HashMap<Id, Value>,
    /// What the values cost of the limits of a run.
    bytes: usize,
    data: usize,
    rounds: Vec<(Id, usize)>,
}

type Versions = HashMap<(ReadPlace, String), FileVersion>;

/// Record the actual reads of the prefix, including resolved paths in loops
/// and call identities in subflows. Unknown versions prevent reuse.
struct ReadVersions<'a> {
    host: &'a dyn FileHost,
    versions: RefCell<Versions>,
    unknown: Cell<bool>,
    changed: Cell<bool>,
}

impl<'a> ReadVersions<'a> {
    fn new(host: &'a dyn FileHost) -> Self {
        Self {
            host,
            versions: RefCell::default(),
            unknown: Cell::default(),
            changed: Cell::default(),
        }
    }

    fn observe<T>(
        &self,
        read: FileRead<'_>,
        check: &ReadCheck<'_>,
        perform: impl FnOnce() -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        let before = self.host.version(read, check);
        let result = perform();
        if result.is_ok() {
            match before {
                Some(version) if self.host.version(read, check).as_ref() == Some(&version) => {
                    let place = ReadPlace {
                        calls: read.calls.to_vec(),
                        node: read.node.clone(),
                    };
                    let mut versions = self.versions.borrow_mut();
                    let first = versions
                        .entry((place, read.path.to_owned()))
                        .or_insert_with(|| version.clone());
                    self.changed.set(self.changed.get() || *first != version);
                }
                Some(_) => self.changed.set(true),
                None => self.unknown.set(true),
            }
        } else if matches!(result, Err(ReadError::Changed)) {
            self.changed.set(true);
        } else {
            self.unknown.set(true);
        }

        result
    }
}

impl FileHost for ReadVersions<'_> {
    fn grants(&self, run: &RunKey, claim: FileClaim<'_>) -> bool {
        self.host.grants(run, claim)
    }

    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        self.observe(read, check, || self.host.content(read, limit, check))
    }

    fn info(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
        self.observe(read, check, || self.host.info(read, check))
    }

    fn exists(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<bool, ReadError> {
        self.unknown.set(true);
        self.host.exists(read, check)
    }

    fn list(
        &self,
        read: FileRead<'_>,
        keep: &dyn Fn(&str) -> bool,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<String>, ReadError> {
        self.unknown.set(true);
        self.host.list(read, keep, check)
    }
}

fn verify_versions<'a>(
    host: &dyn FileHost,
    check: &ReadCheck<'_>,
    versions: impl Iterator<Item = (&'a (ReadPlace, String), &'a FileVersion)>,
) -> bool {
    let mut by_path = HashMap::new();
    for ((place, path), version) in versions {
        if *by_path.entry(&version.path).or_insert(version) != version {
            return false;
        }
        let read = FileRead {
            calls: &place.calls,
            node: &place.node,
            path,
        };
        if host.version(read, check).as_ref() != Some(version) {
            return false;
        }
    }
    true
}

/// Values made from the same are the same, but for files whose content changed
/// since. The types of the variables follow from the steps.
pub(super) struct MadeFrom {
    step: Id,
    selection: u64,
    before: Vec<Node>,
    subflows: Vec<Subflow>,
    inputs: HashMap<Id, (Scalar, String)>,
    columns: Vec<(ColumnRef, String)>,
    today: Option<Date>,
}

impl MadeFrom {
    /// `cut` ends after `step`, and `inputs` are exactly those it uses.
    pub(super) fn new(
        cut: &WorkflowDocument,
        step: &Id,
        selection: u64,
        inputs: &HashMap<Id, Value>,
        host: &Host<'_>,
    ) -> Self {
        let mut before = cut.body().to_vec();
        remove_last(&mut before, step);
        let inputs = inputs.iter();
        Self {
            step: step.clone(),
            selection,
            before,
            subflows: cut.subflows().to_vec(),
            inputs: inputs
                .map(|(id, value)| (id.clone(), (value.kind(), spelled(value))))
                .collect(),
            columns: host.columns.to_vec(),
            today: host.today,
        }
    }

    /// The changed step may use other answers and columns than before. The whole
    /// document was admitted, so all that the steps before it need is there: only
    /// a new meaning of something known matters.
    fn still_holds(&self, now: &Self) -> bool {
        self.step == now.step
            && self.selection == now.selection
            && self.before == now.before
            && self.subflows == now.subflows
            && self.today == now.today
            && self
                .inputs
                .iter()
                .all(|(id, value)| now.inputs.get(id).is_none_or(|now| now == value))
            && self.columns.iter().all(|(column, name)| {
                let mut now = now.columns.iter().filter(|(c, _)| c.same_identity(column));
                now.all(|(_, now)| now == name)
            })
    }
}

/// The host gives only these kinds, and the kind is compared beside the text.
fn spelled(value: &Value) -> String {
    match value {
        Value::Text(text) | Value::FilePath(text) | Value::FolderPath(text) => text.clone(),
        Value::Boolean(value) => value.to_string(),
        Value::Integer(value) => value.to_string(),
        Value::Date(value) => value.to_string(),
        Value::Json(_) | Value::ListText(_) | Value::Table(_) | Value::Record(_) => {
            unreachable!("refused before")
        }
    }
}

fn remove_last(nodes: &mut Vec<Node>, step: &Id) {
    if nodes.last().is_some_and(|node| node.id() == step) {
        nodes.pop();
        return;
    }
    match nodes.last_mut() {
        Some(Node::ForEach { body, .. }) => remove_last(body, step),
        Some(
            Node::If {
                then_body,
                else_body,
                ..
            }
            | Node::IfV2 {
                then_body,
                else_body,
                ..
            }
            | Node::Try {
                body: then_body,
                catch_body: else_body,
                ..
            },
        ) => remove_last(
            if then_body.is_empty() {
                else_body
            } else {
                then_body
            },
            step,
        ),
        Some(Node::Control { .. } | Node::Action { .. } | Node::Call { .. }) | None => {}
    }
}
