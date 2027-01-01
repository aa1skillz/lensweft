//! One line of the list of runs, from the start of a run to its end. It holds
//! names, times and counts only: no value, no path and no text of an error.
use super::{Draft, Locale, files::Files};
use crate::{
    run_log::{End, Error, Files as FileNames, Keeper, Receipt, Run, Step, place_of},
    studio::Document,
};
use lensweft_editor::{Action, Id, Input, Node, Scalar};
use lensweft_runtime::{
    ReadError,
    runtime_v1::{Failure, Phase, RunReport, Terminal},
};
use lensweft_wait::WaitError;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Instant, SystemTime},
};

/// The provisional row survives both a lost worker and a lost
/// window. A report dropped on its way to the UI still settles that same row.
pub(super) struct ProvisionalRecord {
    receipt: Receipt,
    saved: std::sync::mpsc::Receiver<bool>,
    pub(super) unsaved: bool,
    run: Option<Run>,
    clock: Instant,
}

impl ProvisionalRecord {
    pub(super) fn before_dispatch(&mut self) {
        self.unsaved = !self
            .saved
            .recv_timeout(crate::run_log::LAST_WAIT)
            .unwrap_or(false);
    }

    pub(super) fn reported(&mut self, report: &RunReport, uncertain: bool) {
        let run = self.run.as_mut().expect("one worker report");
        (run.end, run.error) = outcome(report, false, uncertain);
        run.duration = self.clock.elapsed();
        if run.end == End::WorkflowStopped {
            run.stop_id = report.events.last().map(|event| event.node.clone());
        }
    }
}

impl Drop for ProvisionalRecord {
    fn drop(&mut self) {
        if let Some(run) = self.run.take() {
            self.receipt.settle(run);
        }
    }
}

fn outcome(report: &RunReport, stopped: bool, uncertain: bool) -> (End, Option<Error>) {
    match end(report.terminal) {
        _ if uncertain => (End::Failed, Some(Error::PythonUncertain)),
        (End::Finished, _) if stopped => (End::Stopped, None),
        (End::Finished, _) if report.caught.iter().any(|caught| caught.gave_up > 0) => {
            (End::FinishedAfterErrors, None)
        }
        (End::Failed, Some(Error::Column)) => (
            End::Failed,
            Some(
                report
                    .compare_column_place()
                    .map_or(Error::Column, Error::CompareColumn),
            ),
        ),
        ended => ended,
    }
}

pub(super) struct Entry {
    /// None before the run begins and as soon as it is in the list.
    log: Option<Rc<Keeper>>,
    receipt: Option<Receipt>,
    workflow: String,
    flow: Option<Id>,
    place: Option<u64>,
    body: Option<u64>,
    files: FileNames,
    export_names: HashMap<Id, String>,
    started: SystemTime,
    utc_offset_seconds: Option<i32>,
    clock: Instant,
}

fn step_of(draft: &Draft, wanted: &Id, locale: Locale) -> Option<Step> {
    fn find<'a>(nodes: &'a [Node], wanted: &Id, number: &mut u32) -> Option<&'a Node> {
        for node in nodes {
            *number += 1;
            if node.id() == wanted {
                return Some(node);
            }
            for (_, nodes) in node.arms() {
                if let Some(found) = find(nodes, wanted, number) {
                    return Some(found);
                }
            }
        }
        None
    }
    let mut number = 0;
    let node = find(draft.document().body(), wanted, &mut number)?;
    let name = draft.localized_title(node, locale).to_owned();
    Some(Step { number, name })
}

fn error(failure: Failure) -> Error {
    match failure {
        Failure::File(ReadError::TooLarge | ReadError::OverLimit(_)) => Error::FileTooLarge,
        Failure::File(_) => Error::File,
        Failure::Limit
        | Failure::OverLimit(_)
        | Failure::LoopItemLimit
        | Failure::ExecutedStepLimit
        | Failure::WaitsTooLong => Error::Limit,
        Failure::UnknownColumn | Failure::MissingColumn | Failure::ColumnCollision => Error::Column,
        Failure::UnfitCell | Failure::UnfitValue | Failure::ZeroDivisor => Error::Cell,
        Failure::DuplicateKey => Error::RepeatedKey,
        Failure::Wait(WaitError::TimedOut) => Error::Time,
        Failure::StaleRevision
        | Failure::InvalidWorkflow
        | Failure::UnsupportedAction
        | Failure::UnsupportedOption(_)
        | Failure::InvalidBinding
        | Failure::MissingValue
        | Failure::EmptyPattern
        | Failure::NoDate
        | Failure::NoPerson
        | Failure::OutOfRange
        | Failure::NotRepeatable
        | Failure::NoRow
        | Failure::SeveralRows
        | Failure::BusinessException
        | Failure::Wait(_)
        | Failure::Web(_)
        | Failure::NoScripts
        | Failure::Script => Error::Step,
    }
}

fn end(terminal: Terminal) -> (End, Option<Error>) {
    match terminal {
        Terminal::Succeeded => (End::Finished, None),
        Terminal::Failed(Failure::BusinessException) => (End::BusinessReason, None),
        Terminal::Rejected(failure) | Terminal::Failed(failure) => {
            (End::Failed, Some(error(failure)))
        }
        Terminal::WorkflowStopped => (End::WorkflowStopped, None),
        Terminal::Stopped | Terminal::Cancelled => (End::Stopped, None),
        Terminal::TimedOut => (End::Failed, Some(Error::Time)),
    }
}

/// The rows that the workflow began with, and those of its last table. None
/// when a loop made such a table: the report has the tables of its last round
/// only, and that round can have made none.
fn rows(draft: &Draft, report: &RunReport) -> (Option<u64>, Option<u64>) {
    struct TableStep {
        reads: bool,
        repeated: bool,
    }
    fn find(
        nodes: &[Node],
        is_table: &dyn Fn(&Id) -> bool,
        repeated: bool,
        steps: &mut HashMap<Id, TableStep>,
    ) {
        for node in nodes {
            if let Node::Action {
                id,
                action: Action::Catalog(action),
            } = node
            {
                let bindings = action.bindings();
                if bindings.outputs.values().any(is_table) {
                    let mut inputs = bindings.inputs.values();
                    let works = inputs
                        .any(|input| matches!(&input, Input::Variable(table) if is_table(table)));
                    let reads = !works;
                    steps.insert(id.clone(), TableStep { reads, repeated });
                }
            }
            let repeated = repeated || matches!(node, Node::ForEach { .. });
            for (_, nodes) in node.arms() {
                find(nodes, is_table, repeated, steps);
            }
        }
    }
    let document = draft.document();
    let tables = document.variables().iter();
    let tables: HashSet<_> = tables
        .filter(|variable| variable.ty == Scalar::DataTable)
        .map(|variable| &variable.id)
        .collect();
    let mut steps = HashMap::new();
    find(
        document.body(),
        &|id: &Id| tables.contains(id),
        false,
        &mut steps,
    );

    let events = report.events.iter();
    let completed = events.filter(|event| event.phase == Phase::Completed);
    let made: Vec<_> = completed
        .filter_map(|event| Some((&event.node, steps.get(&event.node)?)))
        .collect();
    // The first table of a step is its result.
    let count = |node: &Id| {
        let table = report.tables.iter().find(|table| &table.node == node)?;
        u64::try_from(table.rows).ok()
    };
    // A step in a Try can have completed in more than one attempt.
    let mut seen = HashSet::new();
    let read: Vec<_> = made
        .iter()
        .filter(|(node, step)| step.reads && seen.insert(*node))
        .collect();
    let known = |(node, step): &&(&Id, &TableStep)| (!step.repeated).then(|| count(node))?;
    let all = read.iter().map(&known).sum::<Option<u64>>();
    (
        all.filter(|_| !read.is_empty()),
        made.last().as_ref().and_then(known),
    )
}

impl Entry {
    pub(super) fn begin(document: &Document, files: &Files) -> Self {
        let title = document.title();
        let started = SystemTime::now();
        let utc_offset_seconds = jiff::Timestamp::try_from(started).ok().and_then(|stamp| {
            let zone = jiff::tz::TimeZone::try_system().ok()?;
            Some(zone.to_offset(stamp).seconds())
        });
        let flow = { document.editable() }.map(|draft| draft.document().id().clone());
        Self {
            log: None,
            receipt: None,
            workflow: title.strip_suffix(".lwflow").unwrap_or(&title).to_owned(),
            place: flow
                .as_ref()
                .zip(document.path())
                .map(|(flow, path)| place_of(flow, path)),
            body: { document.editable() }
                .and_then(|draft| crate::run_log::body_of(&draft.portable_test_wire().ok()?)),
            flow,
            files: FileNames::of(files.names(), files.any_folder()),
            export_names: files.export_names(),
            started,
            utc_offset_seconds,
            clock: Instant::now(),
        }
    }

    pub(super) fn workflow(&self) -> &str {
        &self.workflow
    }

    pub(super) fn started(&self) -> SystemTime {
        self.started
    }

    pub(super) fn utc_offset_seconds(&self) -> Option<i32> {
        self.utc_offset_seconds
    }

    pub(super) fn take_export_names(&mut self) -> HashMap<Id, String> {
        std::mem::take(&mut self.export_names)
    }

    /// The run begins. Before that nothing goes into the list.
    pub(super) fn listed(mut self, log: Option<&Rc<Keeper>>) -> Self {
        self.log = log.cloned();
        self
    }

    pub(super) fn begin_uncertain(&mut self, error: Error) -> Option<ProvisionalRecord> {
        let log = self.log.take()?;
        let run = Run {
            pending: None,
            workflow: self.workflow.clone(),
            flow: self.flow.clone(),
            place: self.place,
            body: self.body,
            started: self.started,
            duration: Default::default(),
            end: End::Failed,
            error: Some(error),
            files: self.files.clone(),
            step: None,
            stop_id: None,
            rows_read: None,
            rows_made: None,
        };
        let (receipt, saved) = log.begin_provisional(run.clone());
        Some(ProvisionalRecord {
            receipt,
            saved,
            unsaved: false,
            run: Some(run),
            clock: self.clock,
        })
    }

    pub(super) fn accept(&mut self, mut record: ProvisionalRecord) {
        record.run = None;
        self.receipt = Some(record.receipt.clone());
    }

    /// `stopped`: the user asked to stop. A run that came to its end all the
    /// same is a stopped one, as in Results.
    pub(super) fn finish(
        &mut self,
        draft: Option<&Draft>,
        report: &RunReport,
        stop_id: Option<Id>,
        stopped: bool,
        uncertain: bool,
        locale: Locale,
    ) {
        let (end, error) = outcome(report, stopped, uncertain);
        // Where the run was, when it did not come to its end.
        let running = || {
            let last = report.events.last();
            last.filter(|event| event.phase != Phase::Completed)
                .map(|event| &event.node)
        };
        let step = match end {
            End::Finished | End::FinishedAfterErrors => None,
            // A completed Stop or, for a subflow, its visible call.
            End::WorkflowStopped => report.events.last().map(|event| &event.node),
            _ => report.rejected_node.as_ref().or_else(running),
        };
        let step = step.and_then(|node| step_of(draft?, node, locale));
        // A run that ended early has only a part of them.
        let rows = draft
            .filter(|_| matches!(end, End::Finished | End::FinishedAfterErrors))
            .map(|draft| rows(draft, report));
        self.record(end, error, step, stop_id, rows.unwrap_or_default());
    }

    /// The run ended without a report.
    pub(super) fn lost(&mut self) {
        self.record(End::Failed, Some(Error::Lost), None, None, (None, None));
    }

    fn record(
        &mut self,
        end: End,
        error: Option<Error>,
        step: Option<Step>,
        stop_id: Option<Id>,
        (rows_read, rows_made): (Option<u64>, Option<u64>),
    ) {
        let run = Run {
            pending: None,
            workflow: std::mem::take(&mut self.workflow),
            flow: self.flow.take(),
            place: self.place,
            body: self.body,
            started: self.started,
            duration: self.clock.elapsed(),
            end,
            stop_id,
            step,
            error,
            files: std::mem::take(&mut self.files),
            rows_read,
            rows_made,
        };
        if let Some(receipt) = self.receipt.take() {
            receipt.settle(run);
        } else if let Some(log) = self.log.take() {
            log.record(run);
        }
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        if self.log.is_some() {
            self.record(End::Stopped, None, None, None, (None, None));
        }
    }
}
