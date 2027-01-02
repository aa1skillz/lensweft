//! The rows beside an open form: what the step would give with the settings as
//! they stand now. The steps before it run once and stay in memory while the
//! form is open, so a change of the form runs only this step again. Nothing in
//! the workflow changes, and nothing here is saved or written to a log.
use super::compare_preview::CompareRowsView;
use super::*;
use crate::parts::{Button, Density, Parts};
use crate::studio::tabular_authoring::given::{long_column, long_column_words};
use crate::ui::rows::RowsView;
use gpui::AnyWindowHandle;
use in_memory_run::files::Files;
use lensweft_editor::{
    Scope,
    workflow::{
        OpenedWorkflow,
        column_identity::{SortDirection, authoring_provider::StagedWire, saved::decode_for_run},
        typed_join::CompareRows,
        typed_table::CellCompare,
        typed_table::EmptyKeys,
    },
};
use lensweft_runtime::{
    csv::DataTable,
    file_grants::FileGrants,
    runtime_v1::{
        ColumnSummary, CompareColumnProblem, Failure, Host, Request, RunKey, StepCells,
        StepPreview, Terminal, UnreadCells, Value, column_summary, preview_step,
    },
};
use lensweft_wait::{Deadline, StopSignal, WaitError};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use waiting::Stage;

/// Typing goes on for a moment before rows are worth making.
const PAUSE: Duration = Duration::from_millis(250);
/// A file of the largest size takes seconds to read.
const LONGEST: Duration = Duration::from_secs(30);

pub(super) const CHOOSE_FILE: Msg = Msg::Source(
    "Choose the file to see its rows here. Only the steps before this one run.",
    "Chọn tệp để xem các hàng ở đây. Chỉ các bước trước bước này được chạy.",
);
const ASKS: Msg = Msg::Source(
    "The steps before this one ask for a value when the workflow starts, so there are no rows to show yet.",
    "Các bước trước bước này cần một giá trị khi quy trình bắt đầu, nên chưa có hàng để xem.",
);
const ASKS_HERE: Msg = Msg::Source(
    "This step uses a value that is asked for when the workflow starts, so there are no rows to show yet.",
    "Bước này dùng một giá trị được hỏi khi quy trình bắt đầu, nên chưa có hàng để xem.",
);
pub(super) const ALLOW_FILE: Msg = Msg::Source(
    "Studio opens a file only when you say so.",
    "Studio chỉ mở tệp khi bạn cho phép.",
);
const ASKED_LATER: Msg = Msg::Source(
    "A rule uses a value that is asked for when the workflow starts, so every row is shown.",
    "Một quy tắc dùng giá trị được hỏi khi quy trình bắt đầu, nên mọi hàng đều được hiện.",
);
const FIRST_ROUND: Msg = Msg::Source(
    "This step is in a loop. These are the rows of its first round.",
    "Bước này nằm trong vòng lặp. Đây là các hàng của vòng đầu tiên.",
);
const NOT_REACHED: Msg = Msg::Source(
    "The steps before this one did not come to it, so there are no rows to show.",
    "Các bước trước không đi tới bước này, nên không có hàng để xem.",
);
pub(super) const NO_ROWS: Msg = Msg::Source(
    "The rows cannot be shown here. Run the workflow to see what stops it.",
    "Không xem được các hàng ở đây. Hãy chạy quy trình để biết điều gì chặn lại.",
);

const NOT_WAITED: Msg = Msg::Source(
    "Stopped. You can press Apply without the rows.",
    "Đã dừng. Vẫn nhấn Áp dụng được khi chưa có các hàng.",
);
pub(super) const RESUME_FOR_OMISSIONS: Msg = Msg::Source(
    "Preview stopped. Resume it to see which columns are left out before applying.",
    "Đã dừng xem trước. Hãy tiếp tục để xem các cột bị bỏ qua trước khi áp dụng.",
);
const CODE_STOPPED: Msg = Msg::Source(
    "Stopped. You can press Apply without trying the code.",
    "Đã dừng. Vẫn nhấn Áp dụng được khi chưa chạy thử code.",
);
const CODE_TOO_LONG: Msg = Msg::Source(
    "The steps and the code took too long, so Studio stopped.",
    "Các bước và code chạy quá lâu nên Studio đã dừng.",
);
const CODE_ASKS: Msg = Msg::Source(
    "The steps before this one ask for a value when the workflow starts, so the code cannot be tried here.",
    "Các bước trước bước này cần một giá trị khi quy trình bắt đầu, nên chưa chạy thử code ở đây được.",
);
const CODE_NOT_REACHED: Msg = Msg::Source(
    "The steps before this one did not come to it, so the code did not run.",
    "Các bước trước không đi tới bước này, nên code chưa chạy.",
);
const CODE_NOT_TRIED: Msg = Msg::Source(
    "The code cannot be tried here. Run the workflow to see what stops it.",
    "Không chạy thử code ở đây được. Hãy chạy quy trình để biết điều gì chặn lại.",
);
const TOO_LONG: Msg = Msg::Source(
    "The rows took longer than 30 seconds, so Studio stopped. You can press Apply without them.",
    "Các hàng cần hơn 30 giây nên Studio đã dừng. Vẫn nhấn Áp dụng được khi chưa có chúng.",
);

pub(super) enum State {
    /// Nothing has been asked yet.
    Waiting,
    /// A file on the way is not chosen.
    Files,
    Working,
    /// The user did not want to wait for the rows, or they took too long. One
    /// press makes them after all.
    Stopped(Msg),
    Shown,
    /// Why there are no rows.
    None(SharedString),
}

pub(super) struct Shown {
    /// How many rows come into the step.
    pub(super) total: String,
    /// Where the rows go. Empty as long as the settings are not finished.
    pub(super) piles: Vec<Pile>,
    /// Every row that comes in, when there are no piles.
    pub(super) every: Option<RowsView>,
    pub(super) compare: Option<CompareRowsView>,
    /// What else the user has to know.
    pub(super) notes: Vec<SharedString>,
    pub(super) effect: effect::Effect,
    pub(super) diagram: Option<paired_rows::Diagram>,
}

/// Rows with one fate, and how many there are.
pub(super) struct Pile {
    pub(super) id: &'static str,
    pub(super) name: &'static str,
    pub(super) count: usize,
    pub(super) rows: RowsView,
    pub(super) note: Option<&'static str>,
    /// Cells are counted, where the other piles count rows.
    pub(super) cells: bool,
}

impl Pile {
    /// "Stay 4", "Could not read 8 cells".
    pub(super) fn words(&self, locale: Locale) -> String {
        let words = format!("{} {}", self.name, locale.quantity(self.count));
        match (self.cells, locale, self.count) {
            (false, ..) => words,
            (true, Locale::En, 1) => format!("{words} cell"),
            (true, Locale::En, _) => format!("{words} cells"),
            (true, Locale::Vi, _) => format!("{words} ô"),
        }
    }
}

pub(super) struct Preview {
    pub(super) files: Option<Files>,
    pub(super) state: State,
    pub(super) shown: Option<Shown>,
    pub(super) duplicate: Option<String>,
    compare_left_out: Option<matching::Omissions>,
    /// The pile that is open now.
    pub(super) pile: &'static str,
    pub(super) piles: [FocusHandle; 3],
    /// A rule takes a value that is asked for when the workflow starts.
    asked_later: bool,
    /// Another number after every new choice of a file.
    pub(super) selection: u64,
    /// Whole tables of the user. The work has it while it runs, and it goes
    /// with the form.
    kept: Option<StepPreview>,
    visit: Rc<()>,
    /// The same as long as this form is open.
    pub(super) own: Rc<()>,
    window: AnyWindowHandle,
    stop: StopSignal,
    cancel_match: Arc<AtomicBool>,
    /// When the work on the rows began, as long as it goes on.
    pub(super) since: Option<Instant>,
    /// The files are read, and not only this step run again.
    reads: bool,
    /// The step is code of the user.
    pub(super) script: bool,
    /// The one button for the rows, before there are any.
    pub(super) see: FocusHandle,
    /// It is on the screen.
    pub(super) offered: std::cell::Cell<bool>,
    /// The user asked for the rows: what is in the way is told.
    pub(super) asked: bool,
    /// The files that the settings name are opened as soon as they are known.
    wants: bool,
    /// Stop, and show the rows after all.
    pub(super) press: FocusHandle,
    /// When it was last pressed: the second half of a double click does not undo
    /// the first press.
    pub(super) pressed: Option<Instant>,
    /// The files that were being opened when the user stopped. They stay for
    /// the next look, and their arrival is no reason for one.
    left: Vec<Rc<()>>,
    /// How long a test lets the work take.
    #[cfg(test)]
    pub(super) hold: Duration,
    #[cfg(test)]
    pub(super) stop_after_reads: bool,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel_match.store(true, Ordering::Relaxed);
        self.stop.stop();
    }
}

struct Job {
    /// The settings to try, one after the other.
    wires: Vec<StagedWire>,
    grants: Vec<FileGrants>,
    workflow: Id,
    step: Id,
    /// The tables that the step gives.
    outputs: Vec<Id>,
    pub(super) selection: u64,
    /// For each of the settings only what it uses: a run takes nothing else.
    inputs: Vec<HashMap<Id, Value>>,
    columns: Vec<(ColumnRef, String)>,
    /// The name of the column of each rule and how it is read.
    rules: Vec<(String, CellCompare)>,
    sample_sources: Vec<Id>,
    sort_key: Option<(String, CellCompare)>,
    pairs: Option<PairPreview>,
    shape_source: Option<(Id, Vec<String>)>,
    /// The two tables to find the columns in that belong together. The settings
    /// are only there to read the tables then.
    guess: Option<[Id; 2]>,
    stop: StopSignal,
    /// The step is code of the user: any kind of value comes out of it.
    script: bool,
    longest: Duration,
    #[cfg(test)]
    stop_after_reads: bool,
}

struct PairPreview {
    ids: [Id; 2],
    names: [String; 2],
    keys: [String; 2],
    differences_only: bool,
}

/// The workflows to run, the step and its tables.
type Wires = (Vec<StagedWire>, Id, Vec<Id>);

struct ComparisonEvidence {
    left_out: matching::Omissions,
    too_many: bool,
    advice: Option<matching::Advice>,
}

struct Made {
    /// What the step gave with each of the settings.
    tables: Vec<Vec<Arc<DataTable>>>,
    /// Cells that a rule cannot read, and the first rows with one.
    unread: (usize, Vec<usize>),
    /// The most rounds of a loop around the step.
    rounds: usize,
    /// Of the last settings: the rows of the tables that came in, those of the
    /// second table without a match, and the cells that were compared.
    source_rows: Vec<usize>,
    right_alone: Option<usize>,
    cells: Vec<StepCells>,
    sampled: bool,
    sort_ties: Option<bool>,
    pairs: Option<paired_rows::Sample>,
    compare_changes: Vec<Vec<String>>,
    shape_source: Vec<(String, String)>,
    shape_output: Vec<(String, String)>,
    shape_empty: Vec<(String, usize)>,
}

enum Ending {
    Made(Box<Made>),
    Guessed(Option<pairs::Found>),
    Incomplete(&'static str),
    Tried(script::Tried),
    NotReached,
    /// Rejected before the upstream steps or their cache were used.
    Rejected(Failure, bool),
    /// Why, and whether it was this step that stopped.
    Failed(Failure, bool),
    CompareColumn(String, String, CompareColumnProblem),
    Duplicate(lensweft_runtime::runtime_v1::DuplicateKeyRows),
    Stopped,
}

impl Ending {
    fn with_incomplete(self, incomplete: Option<&'static str>) -> Self {
        match (self, incomplete) {
            (
                Self::Made(_)
                | Self::Duplicate(..)
                | Self::Rejected(_, true)
                | Self::Failed(_, true),
                Some(words),
            ) => Self::Incomplete(words),
            (ending, _) => ending,
        }
    }
}

#[cfg(test)]
#[test]
fn compare_probe_keeps_a_source_read_failure_before_a_missing_key() {
    let failure = Failure::File(lensweft_runtime::ReadError::MissingSheet);
    let incomplete = Some("Choose a key");
    assert!(matches!(
        Ending::Failed(failure, false).with_incomplete(incomplete),
        Ending::Failed(found, false) if found == failure
    ));
    assert!(matches!(
        Ending::Failed(Failure::UnknownColumn, true).with_incomplete(incomplete),
        Ending::Incomplete("Choose a key")
    ));
}

impl Job {
    fn run(mut self, kept: &mut StepPreview) -> Ending {
        let mut made = Made {
            tables: Vec::with_capacity(self.wires.len()),
            unread: (0, Vec::new()),
            rounds: 1,
            source_rows: Vec::new(),
            right_alone: None,
            cells: Vec::new(),
            sampled: false,
            sort_ties: None,
            pairs: None,
            compare_changes: Vec::new(),
            shape_source: Vec::new(),
            shape_output: Vec::new(),
            shape_empty: Vec::new(),
        };
        let shape = self.shape_source.take();
        kept.sample_tables(std::mem::take(&mut self.sample_sources));
        let deadline = Deadline::after(self.longest).expect("valid fixed duration");
        let control = self.stop.control();
        let given = self.grants.iter().zip(&self.inputs);
        for (wire, (grants, inputs)) in self.wires.iter().zip(given) {
            let request = Request {
                workflow: &wire.bytes,
                workflow_id: &self.workflow,
                revision: wire.revision,
                revision_hash: Sha256::digest(&wire.bytes).into(),
                generation: 1,
                inputs,
                control: &control,
                deadline,
            };
            let host = Host {
                columns: &self.columns,
                files: grants,
                today: crate::today::today(),
                person: None,
                web: None,
                script: crate::script::runner(),
                stepper: None,
            };
            #[cfg(test)]
            let deliver = |update: lensweft_runtime::runtime_v1::StepUpdate| {
                if self.stop_after_reads
                    && update.event.node == self.step
                    && update.event.phase == lensweft_runtime::runtime_v1::Phase::Started
                {
                    self.stop.stop();
                }
            };
            #[cfg(not(test))]
            let deliver = |_| {};
            let run = preview_step(request, host, &self.step, self.selection, kept, &deliver);
            let here = run.report.rejected_node.as_ref() == Some(&self.step);
            if let Some(guess) = &self.guess
                && (here || matches!(run.report.terminal, Terminal::Succeeded))
                && let [Some(left), Some(right)] = guess.each_ref().map(|id| kept.table(id))
            {
                let late = || control.check().is_err() || deadline.remaining().is_zero();
                return Ending::Guessed(pairs::found([left, right], &late));
            }
            let failed = matches!(
                run.report.terminal,
                Terminal::Rejected(Failure::Script) | Terminal::Failed(Failure::Script)
            );
            let worked = matches!(run.report.terminal, Terminal::Succeeded) && run.reached;
            if self.script && (worked || here && failed) {
                let report = run.report;
                let lines = report.log.entries.into_iter();
                let lines = lines.filter(|line| line.node == self.step);
                return Ending::Tried(script::Tried {
                    values: report.outputs.into_iter().collect(),
                    lines: lines.map(|line| line.text.to_string()).collect(),
                    omitted: report.log.omitted,
                    problem: report.script_problem,
                    rounds: { run.rounds.iter() }
                        .map(|(_, rounds)| *rounds)
                        .max()
                        .unwrap_or(1),
                });
            }
            match run.report.terminal {
                Terminal::Succeeded => {}
                Terminal::WorkflowStopped => return Ending::NotReached,
                Terminal::Stopped | Terminal::Cancelled => return Ending::Stopped,
                Terminal::TimedOut => {
                    return Ending::Failed(Failure::Wait(WaitError::TimedOut), false);
                }
                Terminal::Rejected(failure) => return Ending::Rejected(failure, here),
                Terminal::Failed(failure) => {
                    if here && let Some(rows) = run.report.first_rows.duplicate_key_rows(&self.step)
                    {
                        return Ending::Duplicate(lensweft_runtime::runtime_v1::DuplicateKeyRows {
                            right: rows.right,
                            lines: rows.lines,
                            keys: rows.keys.clone(),
                        });
                    }
                    if let Some((table, shared, problem)) =
                        run.report.first_rows.compare_column_problem()
                        && let Some(column) = run.report.refused_column
                    {
                        let table = file_form::variable_label_with_duplicate(table, shared);
                        return Ending::CompareColumn(table, column, problem);
                    }
                    return Ending::Failed(failure, here);
                }
            }
            if !run.reached {
                return Ending::NotReached;
            }
            let rounds = run.rounds.iter().map(|(_, rounds)| *rounds);
            made.rounds = rounds.max().unwrap_or(1);
            let report = run.report;
            let mut tables: Vec<_> = self.outputs.iter().map(|_| None).collect();
            for (id, value) in report.outputs {
                let at = self.outputs.iter().position(|output| *output == id);
                if let (Some(at), Value::Table(table)) = (at, value) {
                    tables[at] = Some(Arc::new(table));
                }
            }
            let Some(tables) = tables.into_iter().collect() else {
                return Ending::NotReached;
            };
            made.tables.push(tables);
            made.sampled = kept.sampled();
            made.cells = report.cells;
            made.cells.retain(|cells| cells.node == self.step);
            if let Some(size) = report.tables.iter().find(|size| size.node == self.step) {
                made.source_rows = size.source_rows.clone();
                made.right_alone = size.right_alone;
            }
        }
        // Counting the cells has the same time as everything else.
        let late = || deadline.remaining().is_zero();
        let stopped = || control.check().is_err() || late();
        if let Some((id, calculations)) = shape {
            if let Some(table) = kept.verified_table(&id) {
                made.shape_source = first_values(table);
            }
            let output = &made.tables[0][0];
            made.shape_output = first_values(output);
            for name in calculations {
                let Some(column) = output.columns().find(|column| column.name == name) else {
                    continue;
                };
                let empty = output
                    .rows()
                    .iter()
                    .take_while(|_| !stopped())
                    .filter(|row| row.cells()[column.index].is_empty())
                    .count();
                if empty > 0 {
                    made.shape_empty.push((name, empty));
                }
            }
        }
        if let Some(summary) = made.cells.first().and_then(|step| step.compare.as_ref()) {
            made.compare_changes = made.tables[0][0]
                .rows()
                .iter()
                .enumerate()
                .take_while(|_| !stopped())
                .map(|(at, row)| summary.numeric_differences(at, row.cells()))
                .collect();
        }
        if let Some(PairPreview {
            ids,
            names,
            keys,
            differences_only,
        }) = self.pairs
            && let [Some(left), Some(right)] = ids.each_ref().map(|id| kept.verified_table(id))
            && let Some(cells) = made.cells.first()
        {
            let links = if let Some(join) = &cells.join {
                join.first.into_iter().flatten().collect()
            } else if let Some(pairs) = cells
                .compare
                .as_ref()
                .and_then(|summary| summary.pairs.as_deref())
            {
                [true, false]
                    .into_iter()
                    .filter(|&different| different || !differences_only)
                    .flat_map(|different| {
                        pairs
                            .iter()
                            .copied()
                            .filter(move |pair| pair.differs() == different)
                            .filter_map(|pair| Some([pair.left()?, pair.right()?]))
                    })
                    .take(4)
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            made.pairs = paired_rows::Sample::from_pairs(
                [left, right],
                names,
                &keys,
                links.into_iter(),
                !differences_only,
            );
        }
        if let Some((name, compare)) = &self.sort_key
            && let Some(table) = made.tables.first().and_then(|tables| tables.first())
            && let Some(column) = table.columns().position(|column| column.name == name)
            && let Ok(summary) = column_summary(table, column, *compare, &stopped)
        {
            made.sort_ties = Some(
                summary.different < summary.rows - summary.unfit - summary.empty
                    || summary.unfit + summary.empty > 1,
            );
        }
        let unread = &mut made.unread;
        let every = &made.tables[0][0];
        for (name, compare) in std::mem::take(&mut self.rules) {
            let Some(column) = every.columns().position(|column| column.name == name) else {
                continue;
            };
            let found: Result<ColumnSummary, _> = column_summary(every, column, compare, &stopped);
            let Ok(found) = found else { continue };
            unread.0 += found.unfit;
            unread.1.extend(found.unfit_rows);
        }
        unread.1.sort_unstable();
        unread.1.dedup();
        if control.check().is_err() {
            return Ending::Stopped;
        }
        if late() {
            return Ending::Failed(Failure::Wait(WaitError::TimedOut), false);
        }
        Ending::Made(Box::new(made))
    }
}

impl Preview {
    pub(super) fn new(window: &Window, cx: &mut Context<Studio>) -> Self {
        Self {
            files: None,
            state: State::Waiting,
            shown: None,
            duplicate: None,
            compare_left_out: None,
            pile: "",
            piles: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            asked_later: false,
            selection: 0,
            kept: Some(StepPreview::default()),
            visit: Rc::new(()),
            own: Rc::new(()),
            window: window.window_handle(),
            stop: StopSignal::default(),
            cancel_match: Arc::default(),
            since: None,
            reads: true,
            script: false,
            see: cx.focus_handle().tab_stop(true),
            offered: std::cell::Cell::default(),
            asked: false,
            wants: false,
            press: cx.focus_handle().tab_stop(true),
            pressed: None,
            left: Vec::new(),
            #[cfg(test)]
            hold: Duration::ZERO,
            #[cfg(test)]
            stop_after_reads: false,
        }
    }

    pub(super) fn compare_left_out(&self) -> Option<&matching::Omissions> {
        // A file picker or hold can be pending before the next preview starts.
        self.compare_left_out
            .as_ref()
            .filter(|_| self.files.as_ref().is_some_and(Files::all_chosen))
    }

    pub(super) fn stage(&self, cx: &App) -> Option<Stage> {
        let since = self
            .since
            .filter(|_| matches!(self.state, State::Working))?;
        let now = cx.background_executor().now();
        Some(Stage::after(now.duration_since(since)))
    }

    pub(super) fn trial_stop(&mut self) -> StopSignal {
        self.stop = StopSignal::default();
        self.script = true;
        self.stop.clone()
    }

    // A Python process may still have made changes. Only its report can
    // distinguish a verified stop from an uncertain outcome.
    pub(super) fn request_trial_stop(&mut self, locale: Locale) {
        self.stop.stop();
        self.since = None;
        self.state = State::None(
            locale
                .label(Msg::Source(
                    "Waiting for Python to stop.",
                    "Đang chờ Python dừng.",
                ))
                .into(),
        );
    }

    /// The user does not want to wait.
    pub(super) fn halt(&mut self) {
        self.cancel_match.store(true, Ordering::Relaxed);
        self.stop.stop();
        self.left = self.files.iter().flat_map(Files::opening).collect();
        let words = if self.script {
            CODE_STOPPED
        } else {
            NOT_WAITED
        };
        (self.state, self.since, self.shown) = (State::Stopped(words), None, None);
    }

    /// "Reading orders.csv", or that the rows are made again.
    pub(super) fn work_words(&self, locale: Locale) -> String {
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let names = self.files.as_ref().map(Files::names).unwrap_or_default();
        let short = |path: &String| {
            let name = std::path::Path::new(path).file_name();
            let name = name.and_then(|name| name.to_str()).unwrap_or(path);
            run_results::readable(name)
        };
        if self.script {
            return say("Running the code", "Đang chạy code").into();
        }
        match (names.as_slice(), self.reads, locale) {
            (_, false, _) => say("Working out the rows", "Đang tính các hàng").into(),
            ([], ..) => say("Reading the rows", "Đang đọc các hàng").into(),
            ([one], _, Locale::En) => format!("Reading {}", short(one)),
            ([one], _, Locale::Vi) => format!("Đang đọc {}", short(one)),
            (more, _, Locale::En) => format!("Reading {} files", more.len()),
            (more, _, Locale::Vi) => format!("Đang đọc {} tệp", more.len()),
        }
    }

    /// The pile that is open now. The first one, until the user chose.
    pub(super) fn open_pile(&self) -> Option<&Pile> {
        let piles = &self.shown.as_ref()?.piles;
        piles.iter().find(|p| p.id == self.pile).or(piles.first())
    }

    pub(super) fn rows(&self) -> Option<&RowsView> {
        let pile = self.open_pile().map(|pile| &pile.rows);
        pile.or(self.shown.as_ref()?.every.as_ref())
    }

    fn compare_rows(&self) -> Option<&CompareRowsView> {
        self.shown.as_ref()?.compare.as_ref()
    }

    fn row_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.rows()
            .map(|rows| rows.focus_handle(cx))
            .or_else(|| self.compare_rows().map(|rows| rows.focus_handle(cx)))
    }

    pub(super) fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let mut stops = Vec::new();
        if self.offered.get() {
            stops.push(self.see.clone());
            return stops;
        }
        let waits = self.stage(cx).is_some_and(|stage| stage >= Stage::Words);
        if waits || matches!(self.state, State::Stopped(_)) {
            stops.push(self.press.clone());
        }
        stops.extend(self.piles.iter().cloned());
        if let Some(diagram) = self.shown.as_ref().and_then(|shown| shown.diagram.as_ref()) {
            stops.extend(diagram.stops());
        }
        stops.extend(self.row_focus(cx));
        if let Some(files) = &self.files {
            if matches!(self.state, State::Files) {
                stops.extend(files.controls().map(|(_, focus)| focus));
            } else {
                stops.extend(files.others());
            }
        }
        stops
    }
}

impl Kind {
    /// The settings to try for the rows beside the form. The first ones of a
    /// Filter let every row pass, so there are rows before there is a rule.
    /// A saved step can only be tried as what it is, so until its settings are
    /// finished it says what is missing.
    fn tries(&self, saved: bool, locale: Locale, cx: &App) -> Result<Vec<Config>, &'static str> {
        let say = |words: Msg| locale.label(words);
        let one = |table: &OneTable, now: Result<_, Problem>| match now {
            Ok(now) => Ok(vec![Config::Table(now)]),
            Err(problem) if saved => Err(problem.words),
            // The rows as they come in.
            Err(_) => Ok(vec![Config::Table(
                table.every_row().ok_or_else(|| say(NO_ROWS))?,
            )]),
        };
        match self {
            Self::Filter(filter) => {
                let every = filter.table.every_row().ok_or_else(|| say(NO_ROWS))?;
                let mut tries = vec![Config::Table(every)];
                if let Ok(now) = filter.config(locale, cx) {
                    let gone = Filter::turned_around(&now);
                    tries.push(Config::Table(now));
                    tries.extend(gone.map(Config::Table));
                }
                Ok(tries)
            }
            Self::Sort(sort) => one(&sort.table, sort.config(locale)),
            Self::Group(group) => one(&group.table, group.config(locale, cx)),
            Self::Shape(shape) => one(&shape.table, shape.config(locale, cx)),
            Self::Rows(rows) => {
                let every = rows.table.every_row().ok_or_else(|| say(NO_ROWS))?;
                Ok(vec![Config::Table(every)])
            }
            Self::Join(join) if join.comparison.is_some() => match self.config(locale, cx) {
                Ok(config) => Ok(vec![config]),
                Err(problem) => join
                    .compare_probe()
                    .map(|p| vec![Config::Compare(p)])
                    .ok_or(problem.words),
            },
            Self::Join(join) if join.guesses() => join
                .probe()
                .map(|probe| vec![Config::Join(probe)])
                .ok_or_else(|| say(join::CHOOSE_PAIR)),
            Self::Join(join) => match join.config(locale) {
                Ok(now) => Ok(vec![Config::Join(now)]),
                Err(problem) if problem.at == Spot::Columns => Err(problem.words),
                Err(_) => Err(say(join::CHOOSE_PAIR)),
            },
            Self::Read(read) => match read.waits(cx) {
                Some(words) => Err(say(words)),
                None => read
                    .config(locale, cx)
                    .map(|now| vec![Config::Read(now)])
                    .map_err(|p| p.words),
            },
            // The form shows the text itself.
            Self::Compose(_) | Self::Formula(_) | Self::If(_) => Err(""),
            // It has a workflow of its own to try.
            Self::Script(_) => Err(""),
        }
    }

    /// Why there are no rows, in the words of the settings when it is this step
    /// that stops.
    fn failure_words(&self, failure: Failure, here: bool, locale: Locale) -> Option<String> {
        match (self, failure) {
            (_, Failure::File(lensweft_runtime::ReadError::Changed)) => Some(
                locale.label(Msg::Source(
                    "A file is changing. Choose it again when it is stable to preview the rows.",
                    "Một tệp đang thay đổi. Hãy chọn lại khi tệp ổn định để xem trước các hàng.",
                )).into(),
            ),
            (Self::Join(_), Failure::DuplicateKey) if here => {
                Some(locale.label(join::SEVERAL).into())
            }
            (Self::Join(_), Failure::ColumnCollision) if here => {
                Some(locale.label(join::SAME_NAME).into())
            }
            (Self::Read(_), Failure::File(error)) if here => Some(read::file_words(error, locale)),
            (Self::Group(_), Failure::UnfitCell) if here => Some(locale.label(group::UNFIT).into()),
            (Self::Shape(_), Failure::UnfitCell) if here => Some(locale.label(shape::UNFIT).into()),
            _ => run_results::data_message(failure, locale),
        }
    }

    /// The rows as the user sees them. Until the settings are `set`, those are
    /// the rows that come in.
    /// Which table each column is from, where two tables come in.
    fn origins(&self) -> Option<join::Origins> {
        match self {
            Self::Join(join) if join.comparison.is_none() => Some(join.origins()),
            _ => None,
        }
    }

    fn shown(&self, made: Made, set: bool, locale: Locale, view: View<'_>) -> Shown {
        match self {
            Self::Filter(_) => filter_rows(made, locale, view),
            Self::Sort(sort) => sorted_rows(sort, set, made, locale, view),
            Self::Group(group) => grouped_rows(group, set, made, locale, view),
            Self::Shape(_) => shaped_rows(set, made, locale, view),
            Self::Join(join) if join.comparison.is_none() => join_rows(join, made, locale, view),
            Self::Join(_) => read_rows(made, locale, view),
            Self::Read(_)
            | Self::Compose(_)
            | Self::Formula(_)
            | Self::Script(_)
            | Self::If(_)
            | Self::Rows(_) => read_rows(made, locale, view),
        }
    }
}

type View<'v> = &'v mut dyn FnMut(&Arc<DataTable>, Option<Vec<usize>>) -> RowsView;

fn filter_rows(made: Made, locale: Locale, view: View<'_>) -> Shown {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let every = &made.tables[0][0];
    let total = locale.quantity(every.rows().len());
    let mut piles = Vec::new();
    let named = [
        ("table-form-stay", say("Stay", "Giữ")),
        ("table-form-go", say("Go", "Bỏ")),
    ];
    for ((id, name), tables) in named.into_iter().zip(&made.tables[1..]) {
        piles.push(Pile {
            id,
            name,
            count: tables[0].rows().len(),
            rows: view(&tables[0], None),
            note: None,
            cells: false,
        });
    }
    let sorted = !piles.is_empty();
    let (cells, rows) = made.unread;
    if sorted && cells > 0 {
        piles.push(Pile {
            id: "table-form-unread",
            name: say("Could not read", "Không đọc được"),
            count: cells,
            rows: view(every, Some(rows)),
            cells: true,
            note: Some(say(
                "A rule is not true for a cell that it cannot read. These are the first rows with one.",
                "Quy tắc không đúng với ô mà nó không đọc được. Đây là những hàng đầu tiên có ô như vậy.",
            )),
        });
    }
    Shown {
        diagram: None,
        effect: effect::Effect::default(),
        total: match (sorted, locale) {
            (true, Locale::En) => format!("of {total} rows"),
            (true, Locale::Vi) => format!("trong {total} hàng"),
            (false, Locale::En) => format!("{total} rows come in"),
            (false, Locale::Vi) => format!("{total} hàng đi vào"),
        },
        piles,
        every: (!sorted).then(|| view(every, None)),
        compare: None,
        notes: Vec::new(),
    }
}

/// Every row in its new place, or as it comes in while there is no order yet.
fn sorted_rows(
    sort: &sort::Sort,
    sorted: bool,
    made: Made,
    locale: Locale,
    view: View<'_>,
) -> Shown {
    let table = &made.tables[0][0];
    let first_key = sort.primary();
    let title = first_key
        .as_ref()
        .filter(|_| sorted && !table.rows().is_empty())
        .map(|(name, compare, direction)| {
            format!(
                "{name}, {}",
                sort::way_words(*compare, *direction, locale).to_lowercase()
            )
            .into()
        });
    let one = table.rows().len() == 1;
    let total = locale.quantity(table.rows().len());
    let mut notes = Vec::new();
    let keys = made.cells.iter().flat_map(|step| &step.keys);
    for ((at, one), key) in keys.enumerate().zip(&sort.keys) {
        let count = one.unfit + one.empty;
        if !sorted || count == 0 {
            continue;
        }
        // Every cell is a text, and one with nothing in it is before all others.
        let is_text = matches!(one.compare, CellCompare::Text { .. });
        let first = is_text && key.direction == SortDirection::Asc;
        let count = locale.quantity(count as usize);
        let name = run_results::readable(&one.column);
        let how = rules::reading_words(one.compare, locale);
        // A later column only gives the order of rows that agree before it.
        let place = locale.label(match (at, first) {
            (0, true) => Msg::Source("come first", "đứng đầu"),
            (0, false) => Msg::Source("come last", "đứng cuối"),
            (_, true) => Msg::Source(
                "come first among those that agree in the columns before",
                "đứng đầu trong số các hàng giống nhau ở những cột trước",
            ),
            (_, false) => Msg::Source(
                "come last among those that agree in the columns before",
                "đứng cuối trong số các hàng giống nhau ở những cột trước",
            ),
        });
        notes.push(match (locale, one.unfit) {
            (Locale::En, 0) => format!("Rows with nothing in {name} {place}: {count}."),
            (Locale::En, _) => {
                format!("Rows whose {name} cannot be read {how} {place}: {count}.")
            }
            (Locale::Vi, 0) => format!("Hàng không có gì ở {name} {place}: {count}."),
            (Locale::Vi, _) => {
                format!("Hàng có {name} không đọc được {how} {place}: {count}.")
            }
        });
    }
    Shown {
        diagram: None,
        effect: effect::Effect {
            sorted_by: title
                .is_some()
                .then(|| first_key.map(|(name, ..)| name))
                .flatten(),
            title,
            sort_ties: made.sort_ties,
            ..Default::default()
        },
        total: match (sorted, locale) {
            (true, Locale::En) if one => "1 row in the new order".to_owned(),
            (false, _) => rows_in(table.rows().len(), locale),
            (true, Locale::En) => format!("{total} rows in the new order"),
            (true, Locale::Vi) => format!("{total} hàng theo thứ tự mới"),
        },
        piles: Vec::new(),
        every: Some(view(table, None)),
        compare: None,
        notes: notes.into_iter().map(SharedString::from).collect(),
    }
}

/// One row for each group, or the rows that come in while the settings are not
/// finished.
fn grouped_rows(
    group: &group::Group,
    grouped: bool,
    made: Made,
    locale: Locale,
    view: View<'_>,
) -> Shown {
    let table = &made.tables[0][0];
    let count = table.rows().len();
    let total = locale.quantity(count);
    let from = made.source_rows.first().copied().unwrap_or_default();
    let title = (grouped && from > 0).then(|| match locale {
        Locale::En => format!(
            "{} {} {total} {}",
            locale.quantity(from),
            if from == 1 {
                "row becomes"
            } else {
                "rows become"
            },
            if count == 1 { "group" } else { "groups" }
        )
        .into(),
        Locale::Vi => format!("{} hàng thành {total} nhóm", locale.quantity(from)).into(),
    });
    let from = locale.quantity(from);
    let mut notes = Vec::new();
    let mut told = Vec::new();
    let leaves_out = group.empty == EmptyKeys::LeaveOut;
    let cells = made.cells.iter().flat_map(|step| &step.keys);
    let keys = cells.clone().take(group.keys.len());
    let empty_keys = keys.clone().any(|key| key.empty > 0);
    for one in keys.filter(|one| grouped && leaves_out && one.empty > 0) {
        let count = locale.quantity(one.empty as usize);
        let name = run_results::readable(&one.column);
        notes.push(SharedString::from(match locale {
            Locale::En => format!("Rows with nothing in {name} are left out: {count}."),
            Locale::Vi => format!("Hàng không có gì ở {name} được bỏ ra: {count}."),
        }));
    }
    for one in cells {
        // Two calculations can read one column, and its cells count once.
        let cells = (&one.column, one.compare);
        if !grouped || one.unfit == 0 || told.contains(&cells) {
            continue;
        }
        told.push(cells);
        let count = locale.quantity(one.unfit as usize);
        let name = run_results::readable(&one.column);
        let how = rules::reading_words(one.compare, locale);
        notes.push(SharedString::from(match locale {
            Locale::En => {
                format!("Cells of {name} that cannot be read {how}: {count}. They are passed over.")
            }
            Locale::Vi => {
                format!("Ô của {name} không đọc được {how}: {count}. Các ô này được bỏ qua.")
            }
        }));
    }
    Shown {
        diagram: None,
        effect: effect::Effect {
            title,
            bars: grouped
                .then(|| effect::Bars::from_groups(table, group.keys.len()))
                .flatten(),
            empty_keys: grouped.then_some(empty_keys),
            ..Default::default()
        },
        total: match (grouped, locale) {
            (false, _) => rows_in(count, locale),
            (true, Locale::En) if count == 1 => format!("1 row from {from}"),
            (true, Locale::En) => format!("{total} rows from {from}"),
            (true, Locale::Vi) => format!("{total} hàng từ {from} hàng"),
        },
        piles: Vec::new(),
        every: Some(view(table, None)),
        compare: None,
        notes,
    }
}

/// Every row with its new columns, or as it comes in while the settings are not
/// finished.
fn first_values(table: &DataTable) -> Vec<(String, String)> {
    table.rows().first().map_or_else(Vec::new, |row| {
        table
            .columns()
            .zip(row.cells())
            .map(|(column, value)| (column.name.to_owned(), value.chars().take(72).collect()))
            .collect()
    })
}

fn shaped_rows(shaped: bool, made: Made, locale: Locale, view: View<'_>) -> Shown {
    let table = &made.tables[0][0];
    let count = table.rows().len();
    let mut notes = Vec::new();
    for one in made.cells.iter().flat_map(|step| &step.keys) {
        if !shaped || one.unfit == 0 {
            continue;
        }
        let count = locale.quantity(one.unfit as usize);
        let name = run_results::readable(&one.column);
        let how = rules::reading_words(one.compare, locale);
        let note = SharedString::from(match locale {
            Locale::En => format!(
                "Cells of {name} that cannot be read {how}, or that are a zero to divide by: {count}. The result is empty there."
            ),
            Locale::Vi => format!(
                "Ô của {name} không đọc được {how}, hoặc là số 0 ở chỗ chia: {count}. Kết quả ở đó để trống."
            ),
        });
        // Two calculations can have the same cells.
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    let columns = locale.quantity(table.columns().count());
    let rows = locale.quantity(count);
    Shown {
        diagram: None,
        effect: effect::Effect {
            title: (count > 0 && shaped).then(|| match locale {
                Locale::En if columns == "1" => "1 column in the result".into(),
                Locale::En => format!("{columns} columns in the result").into(),
                Locale::Vi => format!("{columns} cột trong kết quả").into(),
            }),
            column_values: made.shape_output,
            source_values: made.shape_source,
            empty_calculations: made.shape_empty,
            ..Default::default()
        },
        total: match (shaped, locale) {
            (false, _) => rows_in(count, locale),
            (true, Locale::En) if count == 1 => format!("1 row, {columns} columns"),
            (true, Locale::En) => format!("{rows} rows, {columns} columns"),
            (true, Locale::Vi) => format!("{rows} hàng, {columns} cột"),
        },
        piles: Vec::new(),
        every: Some(view(table, None)),
        compare: None,
        notes,
    }
}

/// The rows of the file as the step reads them.
fn read_rows(made: Made, locale: Locale, view: View<'_>) -> Shown {
    let table = &made.tables[0][0];
    let (rows, columns) = (table.rows().len(), table.columns().count());
    let count = |n: usize, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        _ => format!("{} {many}", locale.quantity(n)),
    };
    Shown {
        diagram: None,
        effect: effect::Effect::default(),
        total: match locale {
            Locale::En => format!(
                "{}, {}",
                count(rows, "row", "rows"),
                count(columns, "column", "columns")
            ),
            Locale::Vi => format!(
                "{}, {}",
                count(rows, "hàng", "hàng"),
                count(columns, "cột", "cột")
            ),
        },
        piles: Vec::new(),
        every: Some(view(table, None)),
        compare: None,
        notes: Vec::new(),
    }
}

fn rows_in(count: usize, locale: Locale) -> String {
    match (locale, count) {
        (Locale::En, 1) => "1 row comes in".to_owned(),
        (Locale::En, _) => format!("{} rows come in", locale.quantity(count)),
        (Locale::Vi, _) => format!("{} hàng đi vào", locale.quantity(count)),
    }
}

fn comparison_rows(
    join: &Join,
    made: Made,
    locale: Locale,
    theme: Theme,
    window: &mut Window,
    cx: &mut Context<Studio>,
) -> Shown {
    let [left, right] = join
        .sides
        .each_ref()
        .map(|side| run_results::readable(&side.name));
    let mut notes = compare_key_notes(&made.cells, [&left, &right], locale);
    let summary = made
        .cells
        .into_iter()
        .find_map(|cells| cells.compare)
        .unwrap_or_default();
    notes.extend(unread_notes(&summary.unread, [&left, &right], locale));
    if results::none_matched(
        summary.same + summary.different,
        summary.only_left,
        summary.only_right,
    ) {
        let words = Msg::Source(
            "No row matched. Check the columns to match by.",
            "Không hàng nào khớp. Hãy kiểm tra cột dùng để ghép.",
        );
        notes.insert(0, locale.label(words).into());
    }
    let counts = results::compare_counts(&summary, [&left, &right], locale);
    let matched = summary.same + summary.different;
    let number = |count| locale.quantity(count);
    let title = match (locale, matched, summary.different) {
        (Locale::En, 0, _) => "No matching rows".to_owned(),
        (Locale::En, 1, 0) => "The matching row is the same".to_owned(),
        (Locale::En, _, 0) => format!("All {} matching rows are the same", number(matched)),
        (Locale::En, _, 1) => format!("1 of {} matching rows differs", number(matched)),
        (Locale::En, _, different) => format!(
            "{} of {} matching rows differ",
            number(different),
            number(matched)
        ),
        (Locale::Vi, 0, _) => "Không có hàng khớp".to_owned(),
        (Locale::Vi, _, 0) => format!("Cả {} hàng khớp đều giống nhau", number(matched)),
        (Locale::Vi, _, different) => format!(
            "{} trong {} hàng khớp có chênh lệch",
            number(different),
            number(matched)
        ),
    };
    let from = made
        .source_rows
        .first()
        .copied()
        .unwrap_or(matched + summary.only_left);
    let key = join
        .preview_keys()
        .map(|[left, _]| run_results::readable(&left))
        .unwrap_or_default();
    let detail = match locale {
        Locale::En => format!("{} of {} match by {key}", number(matched), number(from)),
        Locale::Vi => format!(
            "{} trong {} hàng khớp theo {key}",
            number(matched),
            number(from)
        ),
    };
    let has_rows = from + summary.only_right > 0;
    let table = made.tables.into_iter().flatten().next();
    Shown {
        diagram: None,
        effect: effect::Effect {
            title: has_rows.then(|| title.into()),
            detail: has_rows.then(|| detail.into()),
            ..Default::default()
        },
        total: counts.join(" · "),
        piles: Vec::new(),
        every: None,
        compare: table.map(|table| {
            CompareRowsView::new(
                table,
                join,
                (summary.changed, made.compare_changes),
                counts,
                (locale, theme),
                window,
                cx,
            )
        }),
        notes,
    }
}

fn compare_key_notes(cells: &[StepCells], tables: [&str; 2], locale: Locale) -> Vec<SharedString> {
    // The engine alternates the two sides of every match pair. Count cells
    // rather than rows because a row may have more than one bad key cell.
    let mut totals = [[0, 0]; 2];
    for step in cells {
        for (at, key) in step.keys.iter().enumerate() {
            totals[at % 2][0] += key.empty;
            totals[at % 2][1] += key.unfit;
        }
    }
    totals
        .into_iter()
        .zip(tables)
        .filter(|([empty, unreadable], _)| *empty > 0 || *unreadable > 0)
        .map(|([empty, unreadable], table)| {
            let mut counts = Vec::with_capacity(2);
            let say = |en, vi| locale.label(Msg::Source(en, vi));
            for (count, words) in [
                (empty, say("empty", "trống")),
                (unreadable, say("unreadable", "không đọc được")),
            ] {
                if count > 0 {
                    counts.push(format!("{} {words}", locale.quantity(count as usize)));
                }
            }
            let next = say(
                "Rows with these match cells appear without a match.",
                "Các hàng có những ô ghép này được hiển thị là không có hàng khớp.",
            );
            format!("{table} · {}. {next}", counts.join(" · ")).into()
        })
        .collect()
}

/// The compared numbers and dates that could not be read, by table and column.
fn unread_notes(cells: &[UnreadCells], tables: [&str; 2], locale: Locale) -> Vec<SharedString> {
    // The rows below have to stay in view.
    const SHOWN: usize = 3;
    let mut notes: Vec<_> = cells
        .iter()
        .take(SHOWN)
        .map(|one| {
            let count = locale.quantity(one.count as usize);
            let column = run_results::readable(&one.column);
            let table = tables[one.side];
            let how = rules::reading_words(one.compare, locale);
            let example = run_results::readable(&one.example).replace('\n', " ");
            match locale {
                Locale::En => format!(
                    "{count} {} of {column} in {table} cannot be read {how}. Example: “{example}”.",
                    if one.count == 1 { "cell" } else { "cells" }
                ),
                Locale::Vi => format!(
                    "{count} ô của {column} trong {table} không đọc được {how}. Ví dụ: “{example}”."
                ),
            }
        })
        .collect();
    let more = cells.len().saturating_sub(SHOWN);
    if more > 0 {
        let mut columns = HashSet::new();
        let distinct = cells
            .iter()
            .all(|one| columns.insert((one.side, &one.column)));
        notes.push(match (distinct, locale) {
            (true, Locale::En) if more == 1 => {
                "1 more column has cells that cannot be read.".into()
            }
            (true, Locale::En) => format!("{more} more columns have cells that cannot be read."),
            (true, Locale::Vi) => format!("Còn {more} cột khác có ô không đọc được."),
            (false, Locale::En) if more == 1 => {
                "1 more warning about cells that cannot be read.".into()
            }
            (false, Locale::En) => format!("{more} more warnings about cells that cannot be read."),
            (false, Locale::Vi) => format!("Còn {more} cảnh báo về ô không đọc được."),
        });
    }
    if !notes.is_empty() {
        notes.push(
            locale
                .label(Msg::Source(
                    "Such a cell never equals a number or date. Change how the column is read, or correct the file.",
                    "Ô như vậy không bao giờ bằng một số hay ngày. Hãy đổi cách đọc cột hoặc sửa tệp.",
                ))
                .into(),
        );
    }
    notes.into_iter().map(SharedString::from).collect()
}

#[test]
fn extra_reading_formats_are_described_as_warnings() {
    use lensweft_editor::workflow::typed_table::{NumberFormat, Separator};
    let formats = [
        NumberFormat::PLAIN,
        NumberFormat::new(Separator::Dot, Some(Separator::Comma)).unwrap(),
        NumberFormat::new(Separator::Comma, None).unwrap(),
        NumberFormat::new(Separator::Comma, Some(Separator::Dot)).unwrap(),
    ];
    let warnings = formats.map(|format| UnreadCells {
        side: 0,
        column: "amount".into(),
        compare: CellCompare::Number(format),
        count: 1,
        example: "?".into(),
    });
    for (locale, text) in [
        (
            Locale::En,
            "1 more warning about cells that cannot be read.",
        ),
        (Locale::Vi, "Còn 1 cảnh báo về ô không đọc được."),
    ] {
        let notes = unread_notes(&warnings, ["One", "Two"], locale);
        assert_eq!(notes[3].as_ref(), text);
    }
}

fn join_rows(join: &Join, made: Made, locale: Locale, view: View<'_>) -> Shown {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let [left, right] = join.sides.each_ref().map(|side| side.name.clone());
    let tables = &made.tables[0];
    let named = [
        ("table-form-joined", say("Result", "Kết quả")),
        ("table-form-alone", say("No match", "Không khớp")),
    ];
    let piles = named
        .into_iter()
        .zip(tables)
        .map(|((id, name), table)| Pile {
            id,
            name,
            count: table.rows().len(),
            rows: view(table, None),
            note: None,
            cells: false,
        });
    let piles = piles.collect();
    let rows = made.source_rows.first().copied().unwrap_or_default();
    let unmatched = tables.get(1).map_or(0, |table| table.rows().len());
    let multiple = made
        .cells
        .iter()
        .find_map(|step| step.join)
        .map_or(0, |join| join.multiple);
    let matched = rows.saturating_sub(unmatched);
    let title = (rows > 0).then(|| match locale {
        Locale::En => format!(
            "{} of {} rows in {left} match {right}",
            locale.quantity(matched),
            locale.quantity(rows)
        )
        .into(),
        Locale::Vi => format!(
            "{} trong {} hàng của {left} khớp với {right}",
            locale.quantity(matched),
            locale.quantity(rows)
        )
        .into(),
    });
    let one = rows == 1;
    let rows = locale.quantity(rows);
    let mut notes = Vec::new();
    if let Some(alone) = made.right_alone.filter(|alone| *alone > 0) {
        let count = locale.quantity(alone);
        notes.push(match locale {
            Locale::En if alone == 1 => format!("1 row of {right} matches no row of {left}."),
            Locale::En => format!("{count} rows of {right} match no row of {left}."),
            Locale::Vi => format!("{count} hàng của {right} không khớp hàng nào của {left}."),
        });
    }
    for one in made.cells.iter().flat_map(|step| &step.keys) {
        if one.unfit == 0 {
            continue;
        }
        let count = locale.quantity(one.unfit as usize);
        let name = run_results::readable(&one.column);
        let how = rules::reading_words(one.compare, locale);
        notes.push(match locale {
            Locale::En if one.unfit == 1 => {
                format!("1 cell of {name} cannot be read {how}, so it matches nothing.")
            }
            Locale::En => {
                format!("{count} cells of {name} cannot be read {how}, so they match nothing.")
            }
            Locale::Vi => format!("{count} ô của {name} không đọc được {how}, nên không khớp gì."),
        });
    }
    Shown {
        diagram: None,
        effect: effect::Effect {
            title,
            join_counts: Some([unmatched, multiple]),
            ..Default::default()
        },
        total: match locale {
            Locale::En if one => format!("from 1 row of {left}"),
            Locale::En => format!("from {rows} rows of {left}"),
            Locale::Vi => format!("từ {rows} hàng của {left}"),
        },
        piles,
        every: None,
        compare: None,
        notes: notes.into_iter().map(SharedString::from).collect(),
    }
}

impl Studio {
    pub(in crate::studio) fn preview_files(&mut self) -> Option<&mut Files> {
        let form = self.picker.as_mut()?.table_form.as_mut()?;
        form.preview.files.as_mut()
    }

    /// A file was chosen, or could not be opened.
    pub(in crate::studio) fn preview_file_settled(
        &mut self,
        ticket: &Rc<()>,
        kept: bool,
        cx: &mut Context<Self>,
    ) {
        let mut stopped = false;
        if let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) {
            let preview = &mut form.preview;
            // The same file as before is no reason to read what the user stopped.
            if kept && matches!(preview.state, State::Stopped(_)) {
                cx.notify();
                return;
            }
            preview.selection += 1;
            stopped = matches!(preview.state, State::Stopped(_))
                && preview.left.iter().any(|left| Rc::ptr_eq(left, ticket));
            if !kept
                && let Some(compare) = form.join_mut().and_then(|join| join.comparison.as_mut())
            {
                compare.columns_accepted = false;
                compare.too_many = None;
                form.preview.compare_left_out = None;
                form.preview.shown = None;
            }
        }
        self.allow_read_file(cx);
        if !stopped {
            self.refresh_preview(cx);
        }
    }

    /// The one button for the rows. It says yes to the files that the settings
    /// name, and asks for one that they do not.
    fn see_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_rows_of_step();
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        let preview = &mut form.preview;
        (preview.asked, preview.wants) = (true, true);
        if matches!(preview.state, State::Files) {
            preview.wants = false;
            let open = preview
                .files
                .as_ref()
                .map(|files| files.to_open().collect());
            let open: Vec<_> = open.unwrap_or_default();
            for row in open {
                self.open_run_file(&row, window, cx);
            }
            cx.notify();
            return;
        }
        self.refresh_preview(cx);
        cx.notify();
    }

    /// One button for the rows as long as there are none, so that the fields do
    /// not stand beside an empty place.
    pub(super) fn rows_offer(
        &self,
        form: &TableForm,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let preview = &form.preview;
        preview.offered.set(false);
        if !form.has_rows() || self.form_shows_more() {
            return None;
        }
        let locale = form.place.locale;
        let opens = preview.files.as_ref().is_some_and(Files::only_opens);
        // It stays until there is something else to say.
        let soon = match preview.state {
            State::Waiting => true,
            State::Files => !preview.asked || opens,
            State::Working if preview.asked => {
                preview.stage(cx).is_none_or(|stage| stage < Stage::Words)
            }
            _ => false,
        };
        if !self.step_form_entered() || soon {
            preview.offered.set(true);
            let words = locale.label(Msg::Source("See the rows", "Xem các hàng"));
            let hint = locale.label(match form.kind {
                Kind::Read(_) => ALLOW_FILE,
                _ => Msg::Source(
                    "Only the steps before this one run.",
                    "Chỉ các bước trước bước này được chạy.",
                ),
            });
            let button = Parts::new(theme, Density::Compact)
                .button(
                    "table-form-see-rows",
                    Button::Secondary,
                    words,
                    Some(Icon::Table),
                )
                .debug_selector(|| "table-form-see-rows".into())
                .track_focus(&preview.see)
                .tooltip(commands::tip(theme, hint))
                .on_click(cx.listener(|studio, _, window, cx| studio.see_rows(window, cx)));
            return Some(
                div()
                    .id("table-form-offer")
                    .flex()
                    .flex_none()
                    .child(button),
            );
        }
        let quiet = match &preview.state {
            State::Waiting => true,
            // What is wrong with a saved step is told. That a run asks for a
            // value first is only news to somebody who wants the rows.
            State::None(words) => {
                let asks = [ASKS, ASKS_HERE].map(|asks| locale.label(asks));
                let given = preview.files.as_ref().is_some_and(Files::all_chosen);
                let told = self.shows_step_form() || given;
                !preview.asked && (!told || asks.contains(&words.as_ref()))
            }
            _ => false,
        };
        (!quiet).then(|| {
            let width = px(super::form_place::FIELDS);
            self.rows_body(form, width, theme, cx)
                .id("table-form-offer")
                .flex_none()
        })
    }

    /// The button was pressed and made room for something else: the keyboard
    /// goes on there.
    pub(in crate::studio) fn settle_rows_offer(&self, window: &mut Window, cx: &mut App) {
        let Some(form) = self.table_form() else {
            return;
        };
        let preview = &form.preview;
        if !preview.see.is_focused(window) || preview.offered.get() {
            return;
        }
        let next = preview.stops(cx).into_iter().next();
        let next = next.or_else(|| form.blocks(cx).into_iter().flatten().next());
        if let Some(next) = next {
            window.focus(&next, cx);
        }
    }

    /// Make the rows again, a moment after the last change.
    pub(in crate::studio) fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        // Looking at a step reads no file.
        if self.opens_quietly() || !self.step_form_entered() {
            return;
        }
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        // A text has no rows, and is shown as it is typed.
        if matches!(form.kind, Kind::Compose(_) | Kind::If(_)) {
            return;
        }
        // A formula is worked out at once for the examples in the form.
        if matches!(form.kind, Kind::Formula(_)) {
            self.refresh_formula(cx);
            return;
        }
        // Code runs only when the user asks for it. What waits for a file goes on
        // when the file is there, and a try that runs is not disturbed.
        if let Kind::Script(script) = &form.kind {
            let waits = matches!(form.preview.state, State::Files | State::Working);
            if !script.is_javascript() || !script.asked || !waits || form.preview.kept.is_none() {
                return;
            }
        }
        form.reset_match();
        let preview = &mut form.preview;
        preview.duplicate = None;
        // What is there belongs to the settings before.
        if matches!(preview.state, State::Shown | State::Stopped(_)) {
            preview.state = State::Working;
            cx.notify();
        }
        let visit = Rc::new(());
        preview.visit = visit.clone();
        preview.stop.stop();
        let in_window = preview.window;
        let timer = cx.background_executor().timer(PAUSE);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = in_window.update(cx, |_, window, app| {
                this.update(app, |studio, cx| studio.make_preview(&visit, window, cx))
            });
        })
        .detach();
    }

    /// The user asked for it by name, so it does not wait for the typing.
    pub(super) fn preview_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        if form.script().is_some_and(|script| !script.is_javascript()) {
            return;
        }
        let visit = Rc::new(());
        form.reset_match();
        form.preview.visit = visit.clone();
        form.preview.stop.stop();
        self.preview_begins(false, cx);
        self.make_preview(&visit, window, cx);
    }

    fn make_preview(&mut self, visit: &Rc<()>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.table_form() else {
            return;
        };
        let preview = &form.preview;
        if !Rc::ptr_eq(&preview.visit, visit) || matches!(preview.state, State::Stopped(_)) {
            return;
        }
        // The next work of a row of changes goes on with the time of the first.
        if !matches!(preview.state, State::Working) || preview.since.is_none() {
            self.preview_begins(false, cx);
        }
        let form = self.table_form().expect("the same form");
        // While older work still has the tables, its end starts this again.
        if form.preview.kept.is_none() {
            return;
        }
        let locale = form.place.locale;
        self.match_from_run(cx);
        self.name_read_table(window, cx);
        let form = self.table_form().expect("the same form");
        let script = form.script().is_some();
        let words = |rows: Msg, code: Msg| locale.label(if script { code } else { rows });
        let (mut wires, step, outputs) = match self.preview_wires(form, cx) {
            Ok(ready) => ready,
            Err(words) => {
                let form = self.picker.as_mut().and_then(|p| p.table_form.as_mut());
                if let Some(form) = form {
                    form.preview.state = State::None(words);
                    form.preview.shown = None;
                    cx.notify();
                }
                return;
            }
        };
        let cut = match decode_for_run(&wires[0].bytes) {
            Ok(OpenedWorkflow::Editable(staged)) => staged.editor().document().up_to(&step),
            _ => None,
        };
        let Some(cut) = cut else {
            let form = self.picker.as_mut().and_then(|p| p.table_form.as_mut());
            if let Some(form) = form {
                form.preview.state = State::None(words(NO_ROWS, CODE_NOT_TRIED).into());
                form.preview.shown = None;
                cx.notify();
            }
            return;
        };
        let draft = self.document.editable().expect("the form has a draft");
        let mut files = Files::of(draft, &cut, locale, cx);
        if matches!(&form.kind, Kind::Read(read) if read.typed_path(cx).is_some()) {
            files.keep_paths();
        }
        let asked = in_memory_run::referenced(cut.body());
        let saved = |id: &Id| draft.document().saved_value(id);
        let mut variables = cut.variables().iter();
        let asks = variables.any(|variable| {
            variable.scope == Scope::Input
                && asked.contains(&variable.id)
                && !files.covers(&variable.id)
                && saved(&variable.id).is_none()
        });
        // A rule can ask for a value that only a run has. Then the rows that come
        // in are all there is to see.
        let form = self.table_form().expect("checked above");
        let later = |id: &Id| {
            let mut inputs = draft.document().variables().iter();
            inputs.any(|one| one.id == *id && one.scope == Scope::Input)
                && !files.covers(id)
                && saved(id).is_none()
        };
        let asked_later = form
            .filter()
            .is_some_and(|filter| filter.variables().any(later));
        let asks_here = match &form.kind {
            Kind::Shape(shape) => shape.variables().any(later),
            _ => false,
        };
        if asked_later {
            wires.truncate(1);
        }
        // The first settings can lack the rule that uses such a value.
        let mut inputs: Vec<HashMap<_, _>> = Vec::with_capacity(wires.len());
        for wire in &wires {
            let cut = match decode_for_run(&wire.bytes) {
                Ok(OpenedWorkflow::Editable(staged)) => staged.editor().document().up_to(&step),
                _ => None,
            };
            let used = cut.map(|cut| in_memory_run::referenced(cut.body()));
            let used = used.iter().flatten();
            let known =
                used.filter_map(|id| Some((id.clone(), data_page::saved::for_a_run(saved(id)?))));
            inputs.push(known.collect());
        }
        let columns = self.run_columns();
        let known = self.given_columns.chosen_files().clone();
        let (workflow, stop) = (cut.id().clone(), StopSignal::default());
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        let comparison = form.compare_sources();
        let current = form.join().map(Join::current_match).unwrap_or_default();
        let incomplete = comparison
            .as_ref()
            .and_then(|_| form.kind.config(locale, cx).err().map(|p| p.words));
        let cancel = form.preview.cancel_match.clone();
        let rules = form.filter().map(Filter::readings).unwrap_or_default();
        let sample_sources = if effect::preview_kind(&form.kind) {
            form.join().map_or_else(
                || form.place.known.iter().map(|(id, _)| id.clone()).collect(),
                |join| join.sources().into_iter().cloned().collect(),
            )
        } else {
            Vec::new()
        };
        let sort_key = match &form.kind {
            Kind::Sort(sort) => sort.primary().map(|(name, compare, _)| (name, compare)),
            _ => None,
        };
        let pairs = form.join().and_then(|join| {
            Some(PairPreview {
                ids: join.sources().map(Id::clone),
                names: join.preview_names(),
                keys: join.preview_keys()?,
                differences_only: join
                    .comparison
                    .as_ref()
                    .is_some_and(|compare| compare.rows == CompareRows::Different),
            })
        });
        let guess = form.join().filter(|join| join.guesses());
        let guess = guess.map(|join| join.sources().map(Id::clone));
        form.preview.asked_later = asked_later;
        let preview = &mut form.preview;
        preview.stop = stop.clone();
        if preview
            .files
            .as_ref()
            .is_none_or(|old| !old.asks_like(&files))
        {
            let open: Vec<_> = files.known(&known).collect();
            preview.files = Some(files);
            if !open.is_empty() {
                // Chosen before in this session, so it only has to be opened.
                for row in open {
                    self.open_run_file(&row, window, cx);
                }
                return;
            }
        }
        if asks {
            let words = words(if asks_here { ASKS_HERE } else { ASKS }, CODE_ASKS);
            preview.state = State::None(words.into());
            preview.shown = None;
            cx.notify();
            return;
        }
        let chosen = preview.files.as_mut().expect("just made");
        if !chosen.all_chosen() {
            let wants = std::mem::take(&mut preview.wants);
            let open = chosen.to_open().filter(|_| wants).collect::<Vec<_>>();
            preview.state = State::Files;
            preview.shown = None;
            for row in open {
                self.open_run_file(&row, window, cx);
            }
            cx.notify();
            return;
        }
        let mut grants = Vec::with_capacity(wires.len());
        for (wire, inputs) in wires.iter().zip(&mut inputs) {
            let lent = chosen.lend(RunKey {
                workflow_id: workflow.clone(),
                revision: wire.revision,
                revision_hash: Sha256::digest(&wire.bytes).into(),
                generation: 1,
            });
            let Ok((granted, values)) = lent else {
                // The row says what is wrong with its file.
                preview.state = State::Files;
                cx.notify();
                return;
            };
            grants.push(granted);
            for value in values {
                let path = if value.folder {
                    Value::FolderPath(value.path)
                } else {
                    Value::FilePath(value.path)
                };
                inputs.insert(value.id, path);
            }
        }
        let selection = preview.selection;
        let time = form
            .script_mut()
            .map(|one| one.runs(selection, &outputs, cx));
        let preview = &mut form.preview;
        let job = Job {
            script,
            longest: time.map_or(LONGEST, |time| time + LONGEST),
            #[cfg(test)]
            stop_after_reads: preview.stop_after_reads,
            wires,
            grants,
            workflow,
            step,
            outputs,
            selection,
            inputs,
            columns,
            rules,
            shape_source: match &form.kind {
                Kind::Shape(shape) => sample_sources
                    .first()
                    .cloned()
                    .map(|source| (source, shape.calculation_names(cx))),
                _ => None,
            },
            sample_sources,
            sort_key,
            pairs,
            guess,
            stop,
        };
        let Some(mut kept) = preview.kept.take() else {
            return;
        };
        preview.reads = matches!(form.kind, Kind::Read(_)) || kept.is_empty();
        cx.notify();
        #[cfg(test)]
        let hold = cx.background_executor().timer(preview.hold);
        let work = cx.background_spawn(async move {
            #[cfg(test)]
            hold.await;
            let ending = job.run(&mut kept);
            let evidence = comparison.and_then(|ids| {
                let compare_finished = matches!(
                    ending,
                    Ending::Made(_)
                        | Ending::Duplicate(..)
                        | Ending::CompareColumn(..)
                        | Ending::Failed(_, true)
                );
                let tables = ids.each_ref().map(|id| {
                    if compare_finished {
                        kept.table(id)
                    } else {
                        kept.verified_table(id)
                    }
                });
                let [Some(left), Some(right)] = tables else {
                    return None;
                };
                let tables = [left, right];
                let (left_out, too_many) = matching::preview_omissions(tables, &current, locale);
                Some(ComparisonEvidence {
                    left_out,
                    too_many,
                    advice: compare_finished
                        .then(|| matching::with_current_rules(tables, &current, locale, &cancel))
                        .flatten(),
                })
            });
            // A probe exists only to read the two inputs, never to show a
            // result or a duplicate-key error from invented settings.
            let ending = ending.with_incomplete(incomplete);
            (ending, kept, evidence)
        });
        let (visit, own) = (visit.clone(), preview.own.clone());
        cx.spawn_in(window, async move |this, cx| {
            let (ending, kept, evidence) = work.await;
            let _ = this.update_in(cx, |studio, window, cx| {
                studio.show_preview((&own, &visit), (ending, evidence), kept, window, cx);
            });
        })
        .detach();
    }

    /// The workflow with the step in it, for each of the settings to try, and
    /// the tables that the step gives.
    fn preview_wires(&self, form: &TableForm, cx: &App) -> Result<Wires, SharedString> {
        if form.script().is_some() {
            let (wire, step, outputs) = self.script_wire(form, cx)?;
            return Ok((vec![wire], step, outputs));
        }
        let locale = form.place.locale;
        let say = |words: Msg| SharedString::from(locale.label(words));
        let saved = self
            .picker
            .as_ref()
            .is_some_and(|p| p.saved_table.is_some());
        let tries = form.kind.tries(saved, locale, cx)?;
        let draft = self.document.editable().ok_or_else(|| say(NO_ROWS))?;
        // A name is not finished yet perhaps, and the rows do not need it.
        let mut declare = Vec::new();
        let mut outputs = Vec::with_capacity(form.result.len());
        for (at, (field, gives)) in form.result.iter().zip(form.kind.gives()).enumerate() {
            outputs.push(field.variable.clone().unwrap_or_else(|| {
                let name = draft.free_name(locale.label(gives.name), &[]);
                let table = new_result(draft, at, name, Scalar::DataTable);
                let id = table.id.clone();
                declare.push(table);
                id
            }));
        }
        // A loop gives no table. Its rows need one here, and nowhere else.
        if matches!(form.kind, Kind::Rows(_)) {
            let table = new_result(draft, 0, draft.free_name("Rows", &[]), Scalar::DataTable);
            outputs.push(table.id.clone());
            declare.push(table);
        }
        let mut wires = Vec::with_capacity(tries.len());
        let mut step = None;
        for config in tries {
            let staged = self.stage_table_form(form, &outputs, declare.clone(), config);
            let (target, staged) = match staged {
                Ok(ready) => ready,
                // Nothing to show with these settings, and why.
                Err(problem) if wires.is_empty() => return Err(problem.words.into()),
                // Rules that are not finished have no rows of their own yet.
                Err(_) => break,
            };
            step = Some(match target {
                TypedTableTarget::Insert { node_id, .. } => node_id,
                TypedTableTarget::Saved(target) => target.node_id,
            });
            let wire = match staged {
                Staged::Read(action, table) => {
                    self.read_form_wire(form, step.as_ref().expect("just set"), (action, table))
                }
                staged => self.table_form_wire(form, &staged),
            };
            wires.push(wire.ok_or_else(|| say(NO_ROWS))?);
        }
        if wires.len() == 2 {
            wires.pop();
        }
        let step = step.ok_or_else(|| say(NO_ROWS))?;
        Ok((wires, step, outputs))
    }

    fn show_preview(
        &mut self,
        (own, visit): (&Rc<()>, &Rc<()>),
        (ending, evidence): (Ending, Option<ComparisonEvidence>),
        kept: StepPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme();
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        let locale = form.place.locale;
        let preview = &mut form.preview;
        // Another form may be open by now. It has its own tables.
        if !Rc::ptr_eq(&preview.own, own) {
            return;
        }
        preview.kept = Some(kept);
        let stopped = matches!(preview.state, State::Stopped(_));
        if !Rc::ptr_eq(&preview.visit, visit) {
            if !stopped {
                let newest = preview.visit.clone();
                self.make_preview(&newest, window, cx);
            }
            return;
        }
        if (!stopped || evidence.is_some())
            && let Kind::Join(join) = &mut form.kind
            && let Some(compare) = &mut join.comparison
        {
            preview.cancel_match.store(true, Ordering::Relaxed);
            let (left_out, advice) = evidence.map_or((None, None), |evidence| {
                compare.too_many = Some(evidence.too_many);
                (Some(evidence.left_out), evidence.advice)
            });
            preview.compare_left_out = left_out;
            if !stopped {
                compare.advice = advice.map(Rc::new);
            }
        }
        // A stopped preview can finish checking the column choices.
        if stopped {
            cx.notify();
            return;
        }
        if let Ending::Guessed(found) = ending {
            if let Some(join) = form.join_mut() {
                join.guessed(found);
            }
            // The tables are there, so the rows follow at once.
            self.make_preview(visit, window, cx);
            cx.notify();
            return;
        }
        if let Kind::Script(script) = &mut form.kind {
            script.asked = false;
            let none = |words: Msg| State::None(locale.label(words).into());
            preview.state = match ending {
                Ending::Tried(tried) => {
                    script.tried(tried, locale, window, cx);
                    State::Shown
                }
                Ending::Failed(Failure::Wait(WaitError::TimedOut), _) => {
                    State::Stopped(CODE_TOO_LONG)
                }
                Ending::Rejected(failure, _) | Ending::Failed(failure, _) => {
                    run_results::data_message(failure, locale)
                        .map_or_else(|| none(CODE_NOT_TRIED), |words| State::None(words.into()))
                }
                Ending::NotReached => none(CODE_NOT_REACHED),
                _ => none(CODE_NOT_TRIED),
            };
            preview.since = None;
            cx.notify();
            return;
        }
        let none = |words: Msg| State::None(locale.label(words).into());
        let asked_later = preview.asked_later;
        // New rows take the place of those that have the keyboard.
        let held = preview
            .row_focus(cx)
            .is_some_and(|focus| focus.contains_focused(window, cx));
        (preview.state, preview.shown) = match ending {
            Ending::Stopped => (State::Stopped(NOT_WAITED), None),
            Ending::Guessed(_) | Ending::Tried(_) => return,
            Ending::Failed(Failure::Wait(WaitError::TimedOut), _) => {
                (State::Stopped(TOO_LONG), None)
            }
            Ending::NotReached => (none(NOT_REACHED), None),
            Ending::Incomplete(words) => (State::None(words.into()), None),
            Ending::Duplicate(rows) => {
                let side = usize::from(rows.right);
                let key = run_results::duplicate_keys(&rows, locale);
                let Kind::Join(join) = &form.kind else { return };
                let table = run_results::readable(&join.sides[side].name);
                let reason = match locale {
                    Locale::En => format!("{table} has more than one row with key {key}."),
                    Locale::Vi => format!("{table} có nhiều hàng với khóa {key}."),
                };
                let next = locale.label(Msg::Source(
                    "Add another match column or make the key unique in this table.",
                    "Hãy thêm cột ghép hoặc sửa để khóa là duy nhất trong bảng này.",
                ));
                preview.duplicate = Some(format!("{reason} {next}"));
                (State::None(reason.into()), None)
            }
            Ending::Rejected(failure, here) | Ending::Failed(failure, here) => {
                let words = form.kind.failure_words(failure, here, locale);
                if here
                    && failure == Failure::DuplicateKey
                    && let Kind::Join(join) = &mut form.kind
                {
                    join.open_policies();
                }
                let state = words.map_or_else(|| none(NO_ROWS), |words| State::None(words.into()));
                (state, None)
            }
            Ending::CompareColumn(table, column, problem) => {
                let words = run_results::compare_column_words(&table, &column, problem, locale);
                (State::None(words.into()), None)
            }
            Ending::Made(made) => {
                let mut made = *made;
                if let Kind::Filter(filter) = &mut form.kind {
                    filter.graph_source = Some((preview.selection, made.tables[0][0].clone()));
                }
                let set = form.kind.config(locale, cx).is_ok();
                let origins = form.kind.origins();
                let long_name = match &form.kind {
                    Kind::Read(_) => {
                        long_column(made.tables[0][0].columns().map(|column| column.name))
                    }
                    _ => None,
                };
                let mut view = |table: &Arc<DataTable>, rows: Option<Vec<usize>>| {
                    let rows = RowsView::new(table.clone(), rows, locale, window, cx);
                    match &origins {
                        Some(origins) => rows.with_tables(|name| origins.table_of(name), cx),
                        None => rows,
                    }
                };
                let rounds = made.rounds;
                let sampled = made.sampled;
                let diagram = made.pairs.take();
                let mut shown = match &form.kind {
                    Kind::Join(join) if join.comparison.is_some() => {
                        comparison_rows(join, made, locale, theme, window, cx)
                    }
                    _ => form.kind.shown(made, set, locale, &mut view),
                };
                shown.diagram = diagram.map(|sample| paired_rows::Diagram::new(sample, cx));
                if let (Some(rows), Some(column)) = (&shown.every, &shown.effect.sorted_by) {
                    rows.highlight_column(column, cx);
                }
                if let Kind::Group(group) = &mut form.kind {
                    group.empty_seen = shown.effect.empty_keys;
                }
                if let Kind::Join(join) = &mut form.kind {
                    join.policy_counts = shown.effect.join_counts;
                }
                if let Some(column) = long_name {
                    shown
                        .notes
                        .push(long_column_words(column, None, locale).into());
                }
                if asked_later {
                    shown.notes.push(locale.label(ASKED_LATER).into());
                }
                if rounds > 1 {
                    shown.notes.push(locale.label(FIRST_ROUND).into());
                }
                if sampled {
                    let most = locale.quantity(StepPreview::SAMPLE_ROWS);
                    let words = match (locale, matches!(form.kind, Kind::Join(_))) {
                        (Locale::En, false) => format!("Preview of the first {most} rows."),
                        (Locale::En, true) => {
                            format!("Preview of up to the first {most} rows of each table.")
                        }
                        (Locale::Vi, false) => format!("Xem trước {most} hàng đầu."),
                        (Locale::Vi, true) => {
                            format!("Xem trước tối đa {most} hàng đầu của mỗi bảng.")
                        }
                    };
                    shown.notes.insert(0, words.into());
                }
                (State::Shown, Some(shown))
            }
        };
        preview.since = None;
        let held = held || preview.press.is_focused(window) || preview.see.is_focused(window);
        if held && let Some(focus) = preview.row_focus(cx) {
            window.focus(&focus, cx);
        }
        cx.notify();
    }
}

impl TableForm {
    fn compare_sources(&self) -> Option<[Id; 2]> {
        let join = self.join()?;
        join.comparison.as_ref()?;
        Some(join.sources().map(Id::clone))
    }

    fn reset_match(&mut self) {
        if let Some(compare) = self.join_mut().and_then(|join| join.comparison.as_mut()) {
            compare.advice = None;
            self.preview.compare_left_out = None;
            self.preview.cancel_match.store(true, Ordering::Relaxed);
            self.preview.cancel_match = Arc::default();
        }
    }
}

impl Studio {
    // A current run can supply evidence even while the preview is waiting
    // for a file. Once the user picks a file, only that preview may answer.
    fn match_from_run(&self, cx: &mut Context<Self>) {
        let Some(form) = self.table_form() else {
            return;
        };
        let Some(ids) = form.compare_sources() else {
            return;
        };
        if form.preview.selection != 0 || self.last_run_is_old() {
            return;
        }
        let Some((report, identity)) = self.last_run() else {
            return;
        };
        let locale = form.place.locale;
        let current = form.join().map(Join::current_match).unwrap_or_default();
        let token = form.preview.cancel_match.clone();
        let cancel = token.clone();
        let work = cx.background_spawn(async move {
            matching::finished(&report, ids.each_ref(), &current, locale, &cancel)
        });
        cx.spawn(async move |this, cx| {
            let Some(advice) = work.await else { return };
            let _ = this.update(cx, |studio, cx| {
                if token.load(Ordering::Relaxed)
                    || studio.last_run_is_old()
                    || studio
                        .last_run()
                        .is_none_or(|(_, current)| current != identity)
                {
                    return;
                }
                let Some(form) = studio.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
                    return;
                };
                if !Arc::ptr_eq(&token, &form.preview.cancel_match) || form.preview.selection != 0 {
                    return;
                }
                if let Some(compare) = form.join_mut().and_then(|join| join.comparison.as_mut()) {
                    compare.advice = Some(Rc::new(advice));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
