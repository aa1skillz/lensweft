//! What a finished run gave. It stays while the user goes on editing, until the
//! next report arrives or another workflow opens.
use super::*;
use crate::ui::rows::{Cells, RowsView};
use in_memory_run::{ExecutionStatus, run_summary::Summary};
use lensweft_runtime::{
    run_control::RunIdentity,
    runtime_v1::{CompareSummary, Phase, RunReport, StepTable, Terminal, Value},
};
use run_results::SentInput;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

pub(super) use view::{
    ITEM, first_rows_words, row_words, shown_text, took_words, value_icon, with_dots,
};
#[path = "results_filter.rs"]
mod filter;
#[path = "results_menu.rs"]
pub(super) mod results_menu;
#[path = "results_shown_first.rs"]
mod shown_first;
#[path = "results_view.rs"]
mod view;
pub(super) use view::INSET;

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "results_test.rs"]
pub(super) mod tests;

/// Run takes the place of Stop when a run ends. Longer than a double click and
/// than it takes to see that the button changed.
const RUN_AFTER_STOP: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Results,
    Steps,
    Earlier,
}

/// One thing to look at in the page Results and in the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    /// Why the run did not come to its end.
    Problem,
    /// The failures that a Try took over, so the run went on.
    Caught,
    /// The result at this place in the report.
    Output(usize),
    /// The first rows of a table that a step gave on the way, by its place in the
    /// report. The run does not hold on to the rest.
    Rows(usize),
    Log,
    /// What the user entered before the run.
    Answers,
    /// The result at this place in the report of the run before, which is still
    /// there because this one gave none.
    Previous(usize),
}

/// What the last run that ended well gave.
struct Previous {
    report: Arc<RunReport>,
    identity: RunIdentity,
    workbook: result_export::workbook::Run,
    /// It ended after a step that the user chose.
    part: bool,
    names: HashMap<Id, String>,
}

/// What the run hands over when it ends.
pub(super) struct Ended {
    pub(super) pin: DraftPin,
    pub(super) started: SystemTime,
    pub(super) utc_offset_seconds: Option<i32>,
    pub(super) export_names: HashMap<Id, String>,
    pub(super) identity: RunIdentity,
    pub(super) report: RunReport,
    /// The step of a subflow in which it ended. The report names its call.
    pub(super) inside: Option<Id>,
    pub(super) python: Option<python_run::Outcome>,
    pub(super) unsaved: bool,
    /// The user asked to stop. Results that came all the same are not shown.
    pub(super) stopped: bool,
    pub(super) sent_inputs: Vec<SentInput>,
    pub(super) files: dropped_run::GivenFiles,
    pub(super) took: Duration,
    pub(super) until: Option<Until>,
}

/// A run that ended after a step that the user chose.
pub(super) struct Until {
    pub(super) step: Id,
    pub(super) title: String,
    /// The run came to the step.
    pub(super) reached: bool,
    /// How many rounds each loop around the step has. Only the first one ran.
    pub(super) rounds: Vec<usize>,
}

/// The first rows of the step that is chosen in the page Steps.
struct Peek {
    step: Id,
    tables: Vec<(String, RowsView)>,
}

pub(super) struct Results {
    pin: DraftPin,
    identity: RunIdentity,
    pub(super) comparisons: HashMap<usize, super::results_compare::ResultsCompare>,
    /// The rule that would tie more rows of the two tables.
    pub(super) rule_offer: Option<table_form::RuleOffer>,
    pub(super) rule_asked: table_form::Asked,
    /// What the steps of the workflow read in this run.
    pub(super) files: dropped_run::GivenFiles,
    report: Arc<RunReport>,
    inside: Option<Id>,
    workbook: result_export::workbook::Run,
    python: Option<python_run::Outcome>,
    unsaved: bool,
    stopped: bool,
    sent_inputs: Vec<SentInput>,
    took: Duration,
    until: Option<Until>,
    ended: Instant,
    summary: Summary,
    loop_steps: HashSet<Id>,
    scalar_sources: HashMap<Id, usize>,
    card_times: HashMap<Id, Duration>,
    /// Which loop values survived the run.
    origins: HashMap<Id, (Id, Option<Round>)>,
    /// The names of the results and of the tables of the steps.
    names: HashMap<Id, String>,
    /// The table and the key that stopped a comparison.
    /// Why a comparison or a join found one key twice.
    repeated_key: Option<String>,
    pub(super) page: Page,
    items: Vec<(Item, FocusHandle)>,
    pub(super) item: Option<Item>,
    has_final_table: bool,
    show_items: bool,
    pub(super) table_view: Option<FullTable>,
    rows: Option<RowsView>,
    check: Option<filter::Check>,
    /// The open table read in pairs, where Compare tables made it.
    differences: Option<results_differences::Differences>,
    /// The chosen value as it is read, when it is no table.
    text: String,
    /// The open table does not fit in the clipboard.
    too_large_to_copy: bool,
    peek: Option<Peek>,
    /// Another run began after this one.
    pub(super) older: bool,
    /// The previous-run caption that was visible before a rerun started.
    showed_previous_status: Cell<bool>,
    previous: Option<Previous>,
    focus: ResultsFocus,
    /// The list, what is chosen in it, and the steps.
    scroll: [ScrollHandle; 3],
}

struct ResultsFocus {
    pages: [FocusHandle; 3],
    reading: FocusHandle,
    source: FocusHandle,
    show: FocusHandle,
    /// "Show the step" of each failure that a Try took over.
    caught: Vec<FocusHandle>,
    save: FocusHandle,
    log: FocusHandle,
    full_table: FocusHandle,
    close_table: FocusHandle,
}

gpui::actions!(result_table, [OpenFullTable]);

pub(super) fn bind_table_view_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "ctrl-enter",
        OpenFullTable,
        Some("ResultTable"),
    )]);
}

pub(super) struct FullTable {
    pub title: String,
    pub detail: Option<String>,
    pub view: Entity<table_view::TableView>,
    pub return_focus: FocusHandle,
    pub close: FocusHandle,
}

/// Borrow a completed table or the bounded prefix already kept by the run.
struct ResultTable {
    report: Arc<RunReport>,
    item: Item,
}

impl ResultTable {
    fn table(&self) -> Option<&lensweft_runtime::csv::DataTable> {
        match self.item {
            Item::Output(at) | Item::Previous(at) => match &self.report.outputs.get(at)?.1 {
                Value::Table(table) => Some(table),
                _ => None,
            },
            _ => None,
        }
    }

    fn prefix(&self) -> Option<&lensweft_runtime::runtime_v1::StepRows> {
        let Item::Rows(at) = self.item else {
            return None;
        };
        let table = self.report.tables.get(at)?;
        self.report.first_rows.get(&table.node, &table.output)
    }
}

impl table_view::Source for ResultTable {
    fn column_count(&self) -> usize {
        self.table().map_or_else(
            || self.prefix().map_or(0, |rows| rows.columns.len()),
            |table| table.columns().len(),
        )
    }

    fn column_name(&self, col: usize) -> &str {
        self.table()
            .and_then(|table| table.columns().nth(col).map(|column| column.name))
            .or_else(|| {
                self.prefix()?
                    .columns
                    .get(col)
                    .map(|name| name.text.as_str())
            })
            .unwrap_or_default()
    }

    fn column_cut(&self, col: usize) -> bool {
        self.prefix()
            .and_then(|rows| rows.columns.get(col))
            .is_some_and(|name| name.cut)
    }

    fn row_count(&self) -> usize {
        self.table().map_or_else(
            || self.prefix().map_or(0, |rows| rows.rows.len()),
            |table| table.rows().len(),
        )
    }

    fn cell(&self, row: usize, col: usize) -> &str {
        self.table()
            .and_then(|table| Some(table.rows().get(row)?.cells().get(col)?.as_str()))
            .or_else(|| {
                self.prefix()?
                    .rows
                    .get(row)?
                    .get(col)
                    .map(|cell| cell.text.as_str())
            })
            .unwrap_or_default()
    }

    fn column_kind(&self, col: usize) -> Option<table_view::ColumnKind> {
        match self.table()?.columns().nth(col)?.ty {
            lensweft_editor::Scalar::Integer => Some(table_view::ColumnKind::Number),
            // CSV and worksheet cells can all have the Text tag.
            lensweft_editor::Scalar::Text => None,
            _ => Some(table_view::ColumnKind::Text),
        }
    }

    fn cell_cut(&self, row: usize, col: usize) -> bool {
        self.prefix()
            .and_then(|rows| rows.rows.get(row)?.get(col))
            .is_some_and(|cell| cell.cut)
    }

    fn allows_copy(&self) -> bool {
        matches!(self.item, Item::Output(_))
    }
}

/// What a step writes. A loop writes the item of the round.
pub(super) fn made_by(node: &Node) -> Vec<&Id> {
    match node {
        Node::Action {
            action: Action::Catalog(action),
            ..
        } => action.bindings().outputs.values().collect(),
        Node::Call { outputs, .. } => outputs.values().collect(),
        _ => node.loop_locals().collect(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Round {
    Last,
    Earlier,
}

/// Capture provenance before the workflow can change. An iteration that began
/// after the write makes it earlier, even if a jump ended the loop early.
fn origins(draft: &Draft, report: &RunReport) -> HashMap<Id, (Id, Option<Round>)> {
    let mut steps = HashMap::new();
    let mut pending: Vec<_> = { draft.document().body().iter() }
        .map(|node| (node, Vec::new()))
        .collect();
    while let Some((node, mut loops)) = pending.pop() {
        if matches!(node, Node::ForEach { .. }) {
            loops.push(node.id());
        }
        let arms = node.arms().flat_map(|(_, nodes)| nodes);
        pending.extend(arms.map(|node| (node, loops.clone())));
        steps.insert(node.id(), (loops, made_by(node)));
    }
    let mut later = HashSet::new();
    let mut last = HashMap::new();
    let mut events = report.events.iter().rev();
    while let Some(event) = events.next() {
        // Catch and retry roll back all preceding attempts of this Try.
        // Skip their writes and iterations, including those in nested steps.
        if matches!(event.phase, Phase::Selected(lensweft_editor::Branch::Catch))
            || matches!(event.phase, Phase::Attempt { number, .. } if number > 1)
        {
            let _ = events.find(|start| {
                start.node == event.node && matches!(start.phase, Phase::Attempt { number: 1, .. })
            });
            continue;
        }
        let wrote = matches!(event.phase, Phase::Completed | Phase::Iteration { .. });
        if let Some((loops, made)) = steps.get(&event.node).filter(|_| wrote) {
            let earlier = loops.iter().any(|id| later.contains(*id));
            let round = if earlier { Round::Earlier } else { Round::Last };
            for id in made {
                last.entry(*id)
                    .or_insert((&event.node, (!loops.is_empty()).then_some(round)));
            }
        }
        if matches!(event.phase, Phase::Iteration { .. }) {
            later.insert(&event.node);
        }
    }
    // Failed attempts leave events, but their tables have been taken back.
    for table in &report.tables {
        let Some((loops, _)) = steps.get(&table.node) else {
            continue;
        };
        let round = if table.overwritten_in_loop {
            Some(Round::Earlier)
        } else {
            (!loops.is_empty()).then_some(Round::Last)
        };
        last.insert(&table.output, (&table.node, round));
    }
    last.into_iter()
        .map(|(id, (step, round))| (id.clone(), (step.clone(), round)))
        .collect()
}

/// Both tables have rows, and none of them has a partner. That is most often
/// the wrong column to match by, and seldom what one wanted to know.
pub(super) fn none_matched(pairs: usize, only_left: usize, only_right: usize) -> bool {
    pairs == 0 && only_left > 0 && only_right > 0
}

/// "2 same", "1 different", and what each table has alone.
pub(super) fn compare_counts(
    found: &CompareSummary,
    [left, right]: [&str; 2],
    locale: Locale,
) -> [String; 4] {
    let count = |number| locale.quantity(number);
    let (same, different) = (count(found.same), count(found.different));
    let (only_left, only_right) = (count(found.only_left), count(found.only_right));
    match locale {
        Locale::En => [
            format!("{same} same"),
            format!("{different} different"),
            format!("{only_left} only in {left}"),
            format!("{only_right} only in {right}"),
        ],
        Locale::Vi => [
            format!("{same} giống"),
            format!("{different} khác"),
            format!("{only_left} chỉ trong {left}"),
            format!("{only_right} chỉ trong {right}"),
        ],
    }
}

/// A retained step can still offer its own preview after losing the variable.
pub(super) fn current_table<'a>(report: &'a RunReport, id: &Id) -> Option<&'a StepTable> {
    let table = report.tables.iter().rfind(|table| table.output == *id)?;
    (!table.overwritten_in_loop).then_some(table)
}

impl Results {
    fn new(
        ended: Ended,
        before: Option<Self>,
        draft: &Draft,
        locale: Locale,
        now: Instant,
        cx: &App,
    ) -> Self {
        let Ended {
            pin,
            identity,
            started,
            utc_offset_seconds,
            export_names,
            mut report,
            inside,
            python,
            unsaved,
            stopped,
            sent_inputs,
            files,
            took,
            until,
        } = ended;
        // A stopped run gives nothing, not even by its steps. The log stays.
        if stopped
            || python.is_some_and(python_run::Outcome::uncertain)
            || matches!(
                report.terminal,
                Terminal::Stopped | Terminal::WorkflowStopped | Terminal::Cancelled
            )
        {
            report.outputs.clear();
            report.tables.clear();
            report.first_rows = Default::default();
        }
        // A run that gave nothing takes nothing away.
        let failed = stopped || report.terminal != Terminal::Succeeded;
        let show_items = before
            .as_ref()
            .is_some_and(|old| Rc::ptr_eq(&old.pin.session, &pin.session) && old.show_items);
        let previous = before.filter(|_| failed).and_then(Self::into_previous);
        let summary = Summary::capture(draft, &report, cx);
        let mut items = Vec::new();
        let problem = python.is_some()
            || run_results::problem(&report, locale).is_some()
            || (failed && (report.rejected_node.is_some() || summary.failed_step().is_some()))
            || (previous.is_some() && report.log.entries.is_empty() && report.caught.is_empty());
        items.extend(problem.then_some(Item::Problem));
        items.extend((!report.caught.is_empty()).then_some(Item::Caught));
        items.extend((0..report.outputs.len()).map(Item::Output));
        let steps = (0..report.tables.len()).filter_map(|at| item_at(&report, at));
        items.extend(steps.filter(|item| matches!(item, Item::Rows(_))));
        items.extend((!report.log.entries.is_empty()).then_some(Item::Log));
        items.extend((!sent_inputs.is_empty()).then_some(Item::Answers));
        let kept = previous.iter().flat_map(|old| 0..old.report.outputs.len());
        items.extend(kept.map(Item::Previous));
        let final_table = shown_first::table(draft, &report).map(Item::Output);
        // The user asked for this step.
        let chosen = until.as_ref().and_then(|until| {
            let at = { report.tables.iter() }.rposition(|table| table.node == until.step)?;
            let chosen = item_at(&report, at)?;
            items.iter().find(|item| **item == chosen)
        });
        let item = problem
            .then_some(Item::Problem)
            .or(chosen.copied())
            .or(final_table)
            .or_else(|| {
                items
                    .iter()
                    .rev()
                    .copied()
                    .find(|item| matches!(item, Item::Output(_)))
            })
            .or_else(|| items.first().copied());
        if final_table.is_some()
            && let Some(item @ Item::Output(_)) = item
            && let Some(at) = items.iter().position(|other| *other == item)
        {
            items[..=at].rotate_right(1);
        }
        let workbook = result_export::workbook::Run::capture(
            draft,
            &report,
            &export_names,
            started,
            utc_offset_seconds,
            until.is_some() || failed,
        );
        let stop = || cx.focus_handle().tab_stop(true);
        let caught = report.caught.iter().map(|_| stop()).collect();
        Self {
            pin,
            identity,
            until,
            repeated_key: repeated_key(
                draft,
                &report,
                inside.as_ref().or(summary.failed_step()),
                locale,
            ),
            inside,
            names: names(draft),
            summary,
            loop_steps: flowchart_run::loop_steps(draft.root().nodes),
            scalar_sources: flowchart_run::scalar_sources(draft, &report),
            card_times: HashMap::new(),
            origins: origins(draft, &report),
            comparisons: super::results_compare::capture(draft, &report),
            rule_offer: None,
            rule_asked: Default::default(),
            files,
            report: Arc::new(report),
            workbook,
            python,
            unsaved,
            stopped,
            sent_inputs,
            took,
            ended: now,
            page: Page::Results,
            items: items.into_iter().map(|item| (item, stop())).collect(),
            item,
            has_final_table: final_table.is_some(),
            show_items,
            table_view: None,
            rows: None,
            check: None,
            differences: None,
            text: String::new(),
            too_large_to_copy: false,
            peek: None,
            older: false,
            showed_previous_status: Cell::new(false),
            previous,
            focus: ResultsFocus {
                pages: std::array::from_fn(|_| stop()),
                reading: stop(),
                source: stop(),
                show: stop(),
                caught,
                save: stop(),
                log: stop(),
                full_table: stop(),
                close_table: stop(),
            },
            scroll: std::array::from_fn(|_| ScrollHandle::new()),
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn give_answers(&mut self, answers: Vec<SentInput>) {
        self.sent_inputs = answers;
    }

    /// The variable with the table that the run ended with.
    pub(super) fn last_table(&self) -> Option<Id> {
        let whole = self.report.outputs.iter().rev();
        let whole = whole.filter(|(_, value)| matches!(value, Value::Table(_)));
        let counted = self.report.tables.iter().rev();
        let counted = counted
            .filter(|table| !table.overwritten_in_loop)
            .map(|table| &table.output);
        whole.map(|(id, _)| id).chain(counted).next().cloned()
    }

    /// What the next run keeps of this one when it gives nothing itself.
    fn into_previous(self) -> Option<Previous> {
        if self.report.terminal != Terminal::Succeeded || self.report.outputs.is_empty() {
            return self.previous;
        }
        Some(Previous {
            report: self.report,
            identity: self.identity,
            workbook: self.workbook,
            part: self.until.is_some(),
            names: self.names,
        })
    }

    pub(super) fn status(&self) -> ExecutionStatus {
        if self.python.is_some_and(python_run::Outcome::uncertain) {
            return ExecutionStatus::Uncertain;
        }
        match self.report.terminal {
            Terminal::Succeeded if self.stopped => ExecutionStatus::Stopped,
            terminal => ExecutionStatus::ended(terminal),
        }
    }

    /// The step that the run could not finish or did not take.
    fn failed_step(&self) -> Option<&Id> {
        let refused = self.report.rejected_node.as_ref();
        refused.or_else(|| self.summary.failed_step())
    }

    /// The step a failure is about, with its item where a loop is involved.
    fn failed_words(&self, locale: Locale) -> Option<String> {
        let failed = self.failed_step()?;
        let loops = self.summary.loop_failure(&self.report, locale);
        loops.or_else(|| {
            let caption = locale.label(match self.report.terminal {
                Terminal::Rejected(_) => Msg::Source("Step", "Bước"),
                _ => Msg::Source("Stopped at step", "Dừng ở bước"),
            });
            Some(format!("{caption}: {}", self.summary.title(failed, locale)))
        })
    }

    /// Some of the work was not done, and the run went on all the same.
    fn went_on(&self) -> bool {
        self.report.caught.iter().any(|caught| caught.gave_up > 0)
    }

    fn name(&self, id: &Id) -> String {
        let name = self.names.get(id);
        name.cloned().unwrap_or_else(|| id.as_str().to_owned())
    }

    fn item_focus(&self, wanted: Item) -> Option<&FocusHandle> {
        let mut items = self.items.iter();
        items.find(|(item, _)| *item == wanted).map(|(_, f)| f)
    }

    fn shows_item_list(&self) -> bool {
        self.items.len() > 1 && (self.show_items || !self.folds())
    }

    /// One thing is the answer, a table or what went wrong, and the others wait
    /// behind a button.
    fn folds(&self) -> bool {
        let problem = matches!(self.items.first(), Some((Item::Problem, _)));
        self.items.len() > 1 && (self.has_final_table || problem)
    }

    /// Focus the selected row when the list is visible, or the reader otherwise.
    pub(super) fn first_focus(
        &self,
        sheet: &results_sheet::Sheet,
        plain: bool,
        cx: &App,
    ) -> FocusHandle {
        if self.shows_item_list()
            && let Some(focus) = self.item.and_then(|item| self.item_focus(item))
        {
            return focus.clone();
        }
        match &self.rows {
            Some(_) => self.grid_focus(plain, cx),
            None if self.item.is_some() => self.focus.reading.clone(),
            None => sheet.bar.clone(),
        }
    }

    fn is_grid(&self, focus: &FocusHandle, cx: &App) -> bool {
        [false, true]
            .map(|plain| self.grid_focus(plain, cx))
            .contains(focus)
    }

    /// The table as it is read now: the differences, or its plain rows.
    fn grid_focus(&self, plain: bool, cx: &App) -> FocusHandle {
        let differences = self
            .differences()
            .filter(|shown| !plain && !shown.is_empty(cx));
        if let Some(differences) = differences {
            return differences.focus_handle(cx);
        }
        match &self.rows {
            Some(rows) => rows.focus_handle(cx),
            None => self.focus.reading.clone(),
        }
    }

    /// Another page than the output of the run is open.
    pub(super) fn shows_pages(&self) -> bool {
        self.page != Page::Results
    }

    /// The chosen item is in sight in a list that is longer than its room.
    fn show_item(&self) {
        let at = self
            .items
            .iter()
            .position(|(item, _)| Some(*item) == self.item);
        if let Some(at) = at {
            self.scroll[0].scroll_to_item(at);
        }
    }

    fn reader_words(&self, item: Item, locale: Locale) -> (String, Option<String>) {
        let (_, title, caption) = self.item_words(item, locale);
        let detail = match item {
            Item::Rows(at) => {
                let total = &self.report.tables[at];
                let kept = self.report.first_rows.get(&total.node, &total.output);
                Some(preview_limits(
                    locale,
                    kept.map_or(0, |r| r.rows.len()),
                    total.rows,
                    kept.map_or(0, |r| r.columns.len()),
                    total.columns,
                ))
            }
            Item::Previous(_) => Some(caption),
            _ => None,
        };
        (title, detail)
    }

    fn table_source(&self, item: Item) -> Option<ResultTable> {
        let report = match item {
            Item::Previous(_) => &self.previous.as_ref()?.report,
            Item::Output(_) | Item::Rows(_) => &self.report,
            _ => return None,
        };
        let source = ResultTable {
            report: Arc::clone(report),
            item,
        };
        (source.table().is_some() || source.prefix().is_some()).then_some(source)
    }

    /// The table that is open now, for Save and Copy.
    pub(super) fn export_focus(&self) -> FocusHandle {
        self.focus.save.clone()
    }

    pub(super) fn run_identity(&self) -> RunIdentity {
        self.identity
    }

    pub(super) fn open_table(&self) -> Option<usize> {
        match self.item? {
            Item::Output(at) => {
                matches!(self.report.outputs.get(at)?.1, Value::Table(_)).then_some(at)
            }
            _ => None,
        }
    }

    fn input_check(&self) -> Option<&filter::Check> {
        self.check
            .as_ref()
            .filter(|check| self.item == Some(Item::Rows(check.input)))
    }

    fn visible_count(&self, plain: bool, cx: &App) -> Option<usize> {
        if let Some(diff) = self.differences().filter(|_| !plain) {
            return Some(diff.visible_count(cx));
        }
        if self.open_table().is_none() && self.input_check().is_none() {
            return None;
        }
        Some(self.rows.as_ref()?.visible_count(cx))
    }

    fn projected(&self, plain: bool, cx: &App) -> bool {
        self.table_view.is_some()
            || self.input_check().is_some()
            || (!plain && self.differences().is_some())
            || self.rows.as_ref().is_some_and(|r| r.sorted(cx))
    }

    fn snapshot(&self, plain: bool, cx: &App) -> Option<result_export::View> {
        if let Some(diff) = self.differences().filter(|_| !plain) {
            return Some(diff.snapshot(cx));
        }
        if let Some(full) = &self.table_view {
            let (names, rows) = full.view.read(cx).snapshot();
            return Some(result_export::View::new(names, rows));
        }
        self.visible_count(plain, cx)?;
        let (names, rows) = self.rows.as_ref()?.snapshot(cx);
        Some(result_export::View::new(names, rows))
    }

    pub(super) fn export_source(&self) -> Option<result_export::Source> {
        if let Some(at) = self.open_table() {
            return Some((self.identity, at));
        }
        let Item::Previous(at) = self.item? else {
            return None;
        };
        let old = self.previous.as_ref()?;
        old.workbook.is_comparison(at).then_some((old.identity, at))
    }

    pub(super) fn differences(&self) -> Option<&results_differences::Differences> {
        self.differences.as_ref()
    }

    fn open_differences(&mut self, locale: Locale, window: &mut Window, cx: &mut App) {
        self.differences = self.open_table().and_then(|at| {
            let report = Arc::clone(&self.report);
            let compare = self.compared()?;
            results_differences::Differences::new(report, at, compare, locale, window, cx)
        });
    }

    fn private_output(&self) -> bool {
        let Some((report, at)) = self.held() else {
            return false;
        };
        let id = &report.outputs[at].0;
        let names = match self.item {
            Some(Item::Previous(_)) => self.previous.as_ref().map(|old| &old.names),
            _ => Some(&self.names),
        };
        private_values::is_secret(id.as_str())
            || names
                .and_then(|names| names.get(id))
                .is_some_and(|name| private_values::is_secret(name))
    }

    /// The output that is shown, with the run that has it.
    fn held(&self) -> Option<(Arc<RunReport>, usize)> {
        match self.item {
            Some(Item::Output(at)) => Some((Arc::clone(&self.report), at)),
            Some(Item::Previous(at)) => {
                { self.previous.as_ref() }.map(|old| (Arc::clone(&old.report), at))
            }
            _ => None,
        }
    }

    /// What was said in the language before is said again. The tables stay, so
    /// the chosen row, the scroll and the keyboard stay with them.
    fn set_locale(&mut self, locale: Locale, cx: &mut App) {
        if let Some((shown, compare)) = self.differences.as_ref().zip(self.compared()) {
            shown.set_locale(compare, locale, cx);
        }
        let held = self.held();
        let held = held.as_ref().map(|(report, at)| &report.outputs[*at].1);
        self.text = held.map_or_else(String::new, |value| whole_text(value, locale));
        let checked = self
            .input_check()
            .and_then(|check| check.cells(&self.report, locale));
        if let Some(rows) = &mut self.rows {
            if let Some(cells) = checked {
                rows.replace_check(cells, cx);
            }
            rows.set_locale(locale, cx);
            if matches!(held, Some(Value::ListText(_))) {
                rows.rename(locale.label(LIST_HEAD), cx);
            }
        }
        if let Some(mut peek) = self.peek.take() {
            let tables = self.peeked(&peek.step, locale);
            for ((name, rows), (words, _)) in peek.tables.iter_mut().zip(tables) {
                *name = words;
                rows.set_locale(locale, cx);
            }
            self.peek = Some(peek);
        }
    }

    fn open_rows(&mut self, locale: Locale, window: &mut Window, cx: &mut App) {
        self.open_differences(locale, window, cx);
        let of = |cells, window: &mut Window, cx: &mut App| {
            Some(RowsView::of(cells, None, locale, window, cx))
        };
        self.too_large_to_copy = match self.open_table().map(|at| &self.report.outputs[at].1) {
            Some(Value::Table(table)) => result_export::too_large_to_copy(table),
            _ => false,
        };
        let held = self.held();
        self.text = held.as_ref().map_or_else(String::new, |(report, at)| {
            whole_text(&report.outputs[*at].1, locale)
        });
        self.rows = match (self.item, held) {
            (Some(Item::Rows(at)), _) => self
                .input_check()
                .and_then(|check| check.cells(&self.report, locale))
                .or_else(|| few_cells(&self.report, &self.report.tables[at]))
                .and_then(|few| of(few, window, cx)),
            (_, Some((report, at))) => match &report.outputs[at].1 {
                Value::Table(_) => of(Cells::Result(Arc::clone(&report), at), window, cx),
                Value::ListText(texts) => {
                    let name = locale.label(LIST_HEAD).to_owned();
                    let rows = texts.iter().map(|text| vec![text.to_string()]);
                    let cells = Cells::Few {
                        names: vec![name],
                        rows: rows.collect(),
                    };
                    let rows = RowsView::of(cells, None, locale, window, cx);
                    if self.private_output() {
                        rows.hide_list_values(cx);
                    }
                    Some(rows)
                }
                _ => None,
            },
            (_, None) => None,
        };
        if let Some(at) = self.open_table()
            && let Some(rows) = &self.rows
            && let Some(source) = self.table_source(Item::Output(at))
        {
            rows.enable_result(
                Arc::new(source),
                self.check.as_ref().and_then(|check| check.measure),
                cx,
            );
        }
    }

    /// What shows the table of this step: the whole result where the run has
    /// it, or the rows that it kept.
    fn item_of(&self, step: &Id) -> Option<Item> {
        let mut tables = self.report.tables.iter();
        if let Some(at) = tables.position(|table| table.node == *step) {
            return item_at(&self.report, at);
        }
        self.report
            .outputs
            .iter()
            .position(|(id, value)| {
                !matches!(value, Value::Table(_))
                    && self
                        .origins
                        .get(id)
                        .is_some_and(|(writer, _)| writer == step)
            })
            .map(Item::Output)
    }

    pub(super) fn only_title(&self) -> bool {
        !self.unsaved
            && self.status() == ExecutionStatus::Succeeded
            && matches!(
                self.item,
                Some(Item::Output(at)) if matches!(self.report.outputs[at].1,Value::Boolean(_)|Value::Integer(_)|Value::Date(_))
            )
    }
    pub(super) fn activity_height(&self) -> Option<f32> {
        (self.page == Page::Steps && self.peek.is_none()).then(|| {
            self.summary.step_count() as f32 * 32.
                + 16.
                + if self.sent_inputs.is_empty() { 0. } else { 84. }
        })
    }

    /// The most rows and the most entries in the list that there are to see.
    pub(super) fn extent(&self) -> (f32, usize) {
        if self.item == Some(Item::Problem) && !self.shows_item_list() {
            // A sentence and a button leave the room to the steps.
            return (108., 0);
        }
        if let Some(Item::Output(at)) = self.item
            && !self.shows_item_list()
            && self.comparisons.contains_key(&at)
            && matches!(&self.report.outputs[at].1, Value::Table(table) if table.rows().is_empty())
        {
            // The two tables are the same. There is one line to read.
            return (results_differences::height_of(0, 0), 0);
        }
        let lines = |rows: usize| (rows + 1) as f32 * metrics::ROW_COMPACT + 14.;
        let rows = self
            .items
            .iter()
            .filter(|(item, _)| self.shows_item_list() || Some(*item) == self.item)
            .map(|(item, _)| match *item {
                Item::Output(at) => match &self.report.outputs[at].1 {
                    Value::Table(table) => match self.comparisons.get(&at) {
                        Some(facts) => {
                            results_differences::height_of(table.rows().len(), facts.pairs.len())
                                - 24.
                        }
                        None => lines(table.rows().len()),
                    },
                    Value::ListText(texts) => lines(texts.len()),
                    Value::Boolean(_) | Value::Integer(_) | Value::Date(_) => 60.,
                    Value::Text(text) if text.len() > 70 || text.contains('\n') => lines(6),
                    Value::Record(fields) => fields.len() as f32 * 30. + 26.,
                    Value::Json(_) => lines(6),
                    _ => lines(1),
                },
                Item::Rows(at) => {
                    let table = &self.report.tables[at];
                    let kept = self.report.first_rows.get(&table.node, &table.output);
                    lines(kept.map_or(0, |kept| kept.rows.len()))
                }
                // Words, which have no height of their own here.
                Item::Problem | Item::Caught | Item::Previous(_) => lines(8),
                Item::Log => lines(self.report.log.entries.len()),
                Item::Answers => lines(self.sent_inputs.len()),
            });
        let list = match self.items.len() {
            _ if !self.shows_item_list() => 0,
            1 => 0,
            items => items,
        };
        (rows.fold(0., f32::max), list)
    }

    /// Show the table of this step, when the run has one. The keyboard stays.
    fn follow(&mut self, step: &Id, locale: Locale, window: &mut Window, cx: &mut App) -> bool {
        let item = self.item_of(step);
        item.is_some_and(|item| self.show(item, locale, window, cx))
    }

    fn show(&mut self, item: Item, locale: Locale, window: &mut Window, cx: &mut App) -> bool {
        if self.item == Some(item) {
            return true;
        }
        self.check = None;
        self.item = Some(item);
        self.table_view = None;
        self.open_rows(locale, window, cx);
        self.scroll[1].set_offset(point(px(0.), px(0.)));
        self.show_item();
        true
    }

    /// The first rows of each table that this step gave, with their words.
    fn peeked(&self, step: &Id, locale: Locale) -> Vec<(String, Cells)> {
        let tables = self.report.tables.iter();
        let tables = tables.filter(|table| table.node == *step);
        let tables = tables.filter_map(|table| {
            let cells = few_cells(&self.report, table)?;
            let words = view::first_rows_words(cells.count(), table.rows, locale);
            Some((format!("{}. {words}", self.name(&table.output)), cells))
        });
        tables.collect()
    }

    /// The table of the result, and those under a step.
    #[cfg(test)]
    pub(super) fn tables(&self) -> impl Iterator<Item = &RowsView> {
        let peek = self.peek.iter().flat_map(|peek| &peek.tables);
        self.rows.iter().chain(peek.map(|(_, rows)| rows))
    }

    fn open_peek(&mut self, step: &Id, locale: Locale, window: &mut Window, cx: &mut App) {
        let tables = self.peeked(step, locale).into_iter();
        let tables =
            tables.map(|(name, cells)| (name, RowsView::of(cells, None, locale, window, cx)));
        self.peek = Some(Peek {
            step: step.clone(),
            tables: tables.collect(),
        });
    }
}

const LIST_HEAD: Msg = Msg::Source("Text", "Văn bản");

/// What is no table is shown as one text.
fn whole_text(value: &Value, locale: Locale) -> String {
    match value {
        Value::Table(_) | Value::ListText(_) => String::new(),
        value => private_values::result_text(&view::shown_text(value, locale), locale),
    }
}

/// Only for painted and spoken previews. Copy still reads the original value.
pub(super) fn preview_text(text: &str, locale: Locale) -> String {
    private_values::safe_json_text(text, 8192, locale)
}

/// The whole result where the run has it, or the rows that it kept.
fn item_at(report: &RunReport, at: usize) -> Option<Item> {
    let table = &report.tables[at];
    let id = &table.output;
    // Another step can have written the same variable after this one.
    let mut writers = report.tables.iter();
    let last =
        !table.overwritten_in_loop && writers.rposition(|table| table.output == *id) == Some(at);
    let whole = |(output, value): &(Id, Value)| output == id && matches!(value, Value::Table(_));
    match report.outputs.iter().position(whole).filter(|_| last) {
        Some(at) => Some(Item::Output(at)),
        None => {
            let kept = report.first_rows.get(&table.node, id);
            kept.map(|_| Item::Rows(at))
        }
    }
}

fn few_cells(report: &RunReport, table: &StepTable) -> Option<Cells> {
    let cut = |text: &lensweft_runtime::runtime_v1::ShortText| {
        let end = if text.cut { "…" } else { "" };
        format!("{}{end}", text.text)
    };
    let few = report.first_rows.get(&table.node, &table.output)?;
    let rows = few.rows.iter().map(|row| row.iter().map(cut).collect());
    Some(Cells::Few {
        names: few.columns.iter().map(cut).collect(),
        rows: rows.collect(),
    })
}

/// The first rows that the last step gave to this variable.
pub(super) fn first_cells(report: &RunReport, id: &Id) -> Option<Cells> {
    few_cells(report, current_table(report, id)?)
}

/// The names of all columns that this table had in the run. None where the run
/// kept only a part of them.
pub(super) fn all_column_names<'a>(report: &'a RunReport, id: &Id) -> Option<Vec<&'a str>> {
    let step = current_table(report, id)?;
    if let Some((_, Value::Table(table))) = report.outputs.iter().find(|(output, _)| output == id) {
        return Some(table.columns().map(|column| column.name).collect());
    }
    let few = report.first_rows.get(&step.node, id)?;
    let whole = few.columns.len() == step.columns && !few.columns.iter().any(|name| name.cut);
    whole.then(|| few.columns.iter().map(|name| name.text.as_str()).collect())
}

/// Names can repeat. Only then the place that a name has in the workflow says
/// which one it is.
pub(super) fn names(draft: &Draft) -> HashMap<Id, String> {
    names_of(draft.document().variables())
}

fn names_of(variables: &[lensweft_editor::Variable]) -> HashMap<Id, String> {
    let counts = file_form::name_counts(variables);
    let named = variables.iter().map(|variable| {
        let name = if variable.name.is_empty() {
            variable.id.as_str().to_owned()
        } else {
            file_form::variable_label(variable, &counts)
        };
        (variable.id.clone(), run_results::excerpt(&name, false))
    });
    named.collect()
}

/// Only for the step that failed, also inside a subflow. Its tables are named
/// as on the canvas.
fn repeated_key(
    draft: &Draft,
    report: &RunReport,
    step: Option<&Id>,
    locale: Locale,
) -> Option<String> {
    use lensweft_editor::workflow::typed_join;
    if report.terminal != Terminal::Failed(lensweft_runtime::runtime_v1::Failure::DuplicateKey) {
        return None;
    }
    let step = step?;
    let document = draft.document();
    let subflows = document.subflows().iter().map(|subflow| &subflow.document);
    let (document, node) = { std::iter::once(document).chain(subflows) }.find_map(|document| {
        let mut steps = subflow_steps::all(document.body()).into_iter();
        Some((document, steps.find(|node| node.id() == step)?))
    })?;
    let Node::Action { action, .. } = node else {
        return None;
    };
    let join = (action.id() == "data.join").then_some(action.version());
    let Action::Catalog(node) = action else {
        return None;
    };
    let Some(compare) = typed_join::saved_compare(node) else {
        return match join {
            Some(1) => Some(run_results::repeated_join_key(true, locale)),
            Some(2) => Some(run_results::repeated_join_key(false, locale)),
            _ => None,
        };
    };
    let rows = report.first_rows.duplicate_key_rows(step)?;
    let side = if rows.right { "right" } else { "left" };
    let lensweft_editor::Input::Variable(table) = node.bindings().inputs.get(side)? else {
        return None;
    };
    let columns = compare.pairs.iter().map(|pair| {
        let column = if rows.right { &pair.right } else { &pair.left };
        column.saved_name()
    });
    let columns: Option<Vec<_>> = columns.collect();
    Some(run_results::repeated_key_words(
        &names_of(document.variables()).remove(table)?,
        &columns.unwrap_or_default(),
        &run_results::duplicate_keys(rows, locale),
        locale,
    ))
}

fn preview_limits(
    locale: Locale,
    rows: usize,
    total_rows: usize,
    columns: usize,
    total_columns: usize,
) -> String {
    let rows = first_rows_words(rows, total_rows, locale);
    let columns = locale.quantity(columns);
    let total_columns = locale.quantity(total_columns);
    match locale {
        Locale::En => format!(
            "Step preview · {rows} · First {columns} of {total_columns} columns · Up to 100 characters per cell or column name; … marks shortened text"
        ),
        Locale::Vi => format!(
            "Xem trước bước · {rows} · {columns} cột đầu trong {total_columns} cột · Tối đa 100 ký tự mỗi ô hoặc tên cột; … đánh dấu nội dung rút gọn"
        ),
    }
}

impl Results {
    #[cfg(test)]
    pub(super) fn logged(&self) -> Vec<String> {
        let entries = self.report.log.entries.iter();
        entries.map(|entry| entry.text.clone()).collect()
    }

    /// The step whose output is on the screen, when it is of this run and whole
    /// enough to say what the step gave.
    pub(super) fn shown_step(&self) -> Option<&Id> {
        if self.page != Page::Results || self.older {
            return None;
        }
        match self.item? {
            Item::Output(at) => {
                let (id, value) = self.report.outputs.get(at)?;
                if matches!(value, Value::Table(_)) {
                    current_table(&self.report, id).map(|table| &table.node)
                } else {
                    self.origins.get(id).map(|(writer, _)| writer)
                }
            }
            Item::Rows(at) => self.report.tables.get(at).map(|table| &table.node),
            _ => None,
        }
    }
}

impl Studio {
    pub(super) fn open_results_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        let theme = self.theme();
        let locale = self.locale;
        let Some(results) = &mut self.results else {
            return;
        };
        let Some(item) = results.item else { return };
        let Some(source) = results.table_source(item) else {
            return;
        };
        let (title, detail) = results.reader_words(item, locale);
        let return_focus = window
            .focused(cx)
            .unwrap_or_else(|| results.focus.full_table.clone());
        let view =
            cx.new(|cx| table_view::TableView::new(Arc::new(source), 0, locale, theme, window, cx));
        let first = match results.differences().filter(|_| !self.plain_comparison) {
            Some(shown) if shown.is_empty(cx) => results.focus.close_table.clone(),
            Some(shown) => shown.focus_handle(cx),
            None => view.read(cx).focus_handle(),
        };
        window.focus(&first, cx);
        results.table_view = Some(FullTable {
            view,
            title,
            detail,
            return_focus,
            close: results.focus.close_table.clone(),
        });
        cx.notify();
    }

    pub(super) fn close_results_table(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(table) = self
            .results
            .as_mut()
            .and_then(|results| results.table_view.take())
        {
            // The other way to read the result can be on now.
            let focus = match self.results.as_ref() {
                Some(results) if results.is_grid(&table.return_focus, cx) => {
                    results.grid_focus(self.plain_comparison, cx)
                }
                _ => table.return_focus,
            };
            w.focus(&focus, cx);
            cx.notify();
        }
    }

    /// The canvas gets lower. The chosen step stays in sight on it.
    fn reveal_results_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workbench.drawer = None;
        self.sheet.leaving = None;
        // They need the room that the rows beside a form took.
        self.leave_rows_of_step(window, cx);
        if !std::mem::replace(&mut self.sheet.results, true) {
            self.cancel_resize();
        }
        let Some(source) = self
            .current_results()
            .and_then(Results::shown_step)
            .cloned()
        else {
            self.keep_chosen_step_in_sight(window, cx);
            return;
        };
        // Wait for the sheet to take its height. Leave selection and zoom alone.
        camera::after_designer_layout(window, cx, move |s, w, _| {
            if !s.sheet.results
                || s.current_results().and_then(Results::shown_step) != Some(&source)
            {
                return;
            }
            let id = format!("node-{}", source.as_str());
            let Some(card) = s
                .canvas_controls
                .borrow()
                .get(&id)
                .map(|node| node.bounds.get())
            else {
                return;
            };
            let view = s.clear_view();
            if card.is_empty() || view.is_empty() {
                return;
            }
            let shift = |start: Pixels, end: Pixels, from: Pixels, to: Pixels| {
                (from - start).max(px(0.)) - (end - to).max(px(0.))
            };
            let by = point(
                shift(card.left(), card.right(), view.left(), view.right()),
                shift(card.top(), card.bottom(), view.top(), view.bottom()),
            );
            let pos = s.scroll.offset() + by;
            let max = s.scroll.max_offset();
            let next = point(pos.x.clamp(-max.x, px(0.)), pos.y.clamp(-max.y, px(0.)));
            if s.scroll.offset() != next {
                s.retire_focus_camera_return();
                s.scroll.set_offset(next);
                w.refresh();
            }
        });
    }

    /// The report of the run came. The workbench is free again.
    pub(super) fn show_ended_run(
        &mut self,
        ended: Ended,
        had_keys: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let Some(draft) = self.document.editable() else {
            return;
        };
        let before = self.results.take();
        let mut results = Results::new(ended, before, draft, self.locale, now, cx);
        results.check = results
            .open_table()
            .and_then(|at| filter::Check::new(draft, &results.report, at));
        results.open_rows(self.locale, window, cx);
        results.show_item();
        let failed = results.failed_step().cloned();
        self.results = Some(results);
        self.look_for_rule(cx);
        self.reveal_results_dock(window, cx);
        self.sheet.follow[lower_panel::Tab::Results as usize] = true;
        // The run ended by itself: the keyboard stays where the user has it.
        // Results that had it are made anew, and have it again then.
        let focus = match had_keys {
            Some(had) if had.is_rendered(window) => had,
            Some(_) => self.focus.clone(),
            None => { self.results.as_ref() }.map_or_else(
                || self.focus.clone(),
                |results| results.first_focus(&self.sheet, self.plain_comparison, cx),
            ),
        };
        window.focus(&focus, cx);
        self.leave_rows_of_step(window, cx);
        if let Some(step) = failed.filter(|step| self.step_is_there(step)) {
            self.show_failed_step(&step, window, cx);
        }
        cx.notify();
    }

    /// The step that a run stopped at is chosen and in sight, so its settings
    /// stand beside the words about it.
    fn show_failed_step(&mut self, step: &Id, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(draft) = self.document.editable_mut() {
            draft.additional_steps.clear();
            draft.selected = Some(step.clone());
        }
        self.keep_chosen_step_in_sight(window, cx);
    }

    /// Another workflow took the place of the one that ran.
    pub(super) fn retire_results(&mut self) {
        let session = &self.document_session;
        self.results
            .take_if(|results| !Rc::ptr_eq(&results.pin.session, session));
        if self.document.editable().is_none() {
            self.sheet.results = false;
        }
    }

    /// Undo and the like keep the keyboard in the list that is on screen.
    pub(super) fn focus_open_result(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.focus_open_data(window, cx) {
            return true;
        }
        let has_keys = self.sheet.results && self.results_have_keys(window, cx);
        let results = self.results.as_ref().filter(|_| has_keys);
        let focus =
            results.map(|results| results.first_focus(&self.sheet, self.plain_comparison, cx));
        if let Some(focus) = &focus {
            window.focus(focus, cx);
        }
        focus.is_some()
    }

    /// What was made in the language before is made again.
    pub(super) fn results_change_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.locale;
        if let Some(results) = &mut self.results {
            results.set_locale(locale, cx);
            if results.table_view.is_some()
                && let Some(item) = results.item
            {
                let (title, detail) = results.reader_words(item, locale);
                if let Some(table) = &mut results.table_view {
                    table.title = title;
                    table.detail = detail;
                    table
                        .view
                        .update(cx, |view, cx| view.change_locale(locale, window, cx));
                }
            }
        }
        // Its words are of one language.
        self.look_for_rule(cx);
    }

    /// The results, as long as they say what the workflow does now.
    fn current_results(&self) -> Option<&Results> {
        let results = self.results.as_ref()?;
        results.pin.same_steps(self).then_some(results)
    }

    /// The last run of this workflow, also when a step changed since then.
    pub(super) fn last_run(&self) -> Option<(Arc<RunReport>, RunIdentity)> {
        let results = self.results.as_ref()?;
        Some((Arc::clone(&results.report), results.identity))
    }

    pub(super) fn last_failed_step(&self) -> Option<&Id> {
        self.current_results()?.failed_step()
    }

    /// The step of a subflow in which the last run ended.
    pub(super) fn failed_inside(&self) -> Option<&Id> {
        self.current_results()?.inside.as_ref()
    }

    /// The last run is from before a change of the workflow.
    pub(super) fn last_run_is_old(&self) -> bool {
        self.results.is_some() && self.current_results().is_none()
    }

    pub(super) fn result_round(&self, id: &Id) -> Option<Round> {
        self.results.as_ref()?.origins.get(id)?.1
    }

    /// The run that filled this table, and where the whole table is. A table
    /// that another step went on with is kept by its first rows only.
    pub(super) fn kept_table(&self, id: &Id) -> Option<(Arc<RunReport>, Option<usize>)> {
        let (report, _) = self.last_run()?;
        let table =
            |(output, value): &(Id, Value)| output == id && matches!(value, Value::Table(_));
        let whole = report.outputs.iter().position(table);
        let counted = current_table(&report, id).is_some();
        (whole.is_some() || counted).then_some((report, whole))
    }

    pub(super) fn run_has_rows_of(&self, step: &Id) -> bool {
        let results = self.current_results();
        results.is_some_and(|results| results.item_of(step).is_some())
    }

    /// The open results go along with the step that is chosen in the workflow.
    pub(super) fn follow_step(&mut self, step: &Id, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.locale;
        let [data, results] = self.sheet.follow;
        if results
            && self.results_sheet().is_some()
            && !self.last_run_is_old()
            && let Some(results) = &mut self.results
        {
            results.follow(step, locale, window, cx);
            self.rule_follows(cx);
        }
        if data {
            self.data_follows(step, window, cx);
        }
    }

    /// The rows of this table in the last run, where there is room for them.
    pub(super) fn open_rows_of_data(
        &mut self,
        id: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = self.results.as_ref().and_then(|last| {
            let report = &last.report;
            if let Some(at) = report.outputs.iter().position(|(output, _)| output == id) {
                return Some(Item::Output(at));
            }
            let table = current_table(report, id)?;
            let at = { report.tables.iter() }.position(|one| std::ptr::eq(one, table))?;
            item_at(report, at)
        });
        self.sheet.follow[lower_panel::Tab::Results as usize] = false;
        self.open_rows_item(item, window, cx);
    }

    /// The rows of a step, under the workflow where both have room.
    pub(super) fn open_rows_of(&mut self, step: &Id, window: &mut Window, cx: &mut Context<Self>) {
        let item = self.results.as_ref().and_then(|last| last.item_of(step));
        self.open_rows_item(item, window, cx);
    }

    /// The same for one of the tables that a step gave.
    pub(super) fn open_rows_of_table(
        &mut self,
        step: &Id,
        output: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = self.results.as_ref().and_then(|last| {
            let mut tables = last.report.tables.iter();
            let at = tables.position(|table| table.node == *step && table.output == *output)?;
            item_at(&last.report, at)
        });
        self.open_rows_item(item, window, cx);
    }

    fn open_rows_item(&mut self, item: Option<Item>, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.locale;
        let (Some(results), Some(item)) = (&mut self.results, item) else {
            return;
        };
        results.show(item, locale, window, cx);
        results.page = Page::Results;
        self.rule_follows(cx);
        self.open_results(window, cx);
    }

    /// What the user answered for this input before the last run.
    pub(super) fn last_answer(&self, id: &Id) -> Option<&str> {
        self.results
            .as_ref()?
            .sent_inputs
            .iter()
            .find_map(|sent| sent.answer(id))
    }

    pub(super) fn results_summary(&self) -> Option<&Summary> {
        // The previous sheet can stay open, but its ticks do not belong to this run.
        if self.canvas_run_active() {
            return None;
        }
        Some(&self.current_results()?.summary)
    }

    /// The results of a run, with the workflow above them.
    pub(super) fn results_sheet(&self) -> Option<&Results> {
        self.results.as_ref().filter(|_| self.sheet.results)
    }

    /// A press meant for Stop, or the second half of a double click on it, can
    /// come just after the run ended by itself.
    pub(super) fn stop_was_just_here(&self, cx: &App) -> bool {
        self.run_ended().is_some_and(|ended| {
            cx.background_executor().now().duration_since(ended) < RUN_AFTER_STOP
        })
    }

    pub(super) fn run_ended(&self) -> Option<std::time::Instant> {
        let ended = self.results.as_ref().map(|results| results.ended);
        ended.max(self.run_left)
    }

    pub(super) fn open_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.editable().is_none() || self.blocked(cx) {
            return;
        }
        // Without a run there is nothing below the line.
        if self.saved_value_holds(window, cx) || !self.results_can_open() {
            return;
        }
        self.reveal_results_dock(window, cx);
        self.focus_results(window, cx);
        self.open_run_list(window, cx);
        cx.notify();
    }

    /// The keyboard goes to what one reads first there.
    pub(super) fn focus_results(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = self.results.as_ref().filter(|_| self.sheet.results) else {
            return window.focus(&self.sheet.bar, cx);
        };
        results.show_item();
        let focus = match results.page {
            Page::Results => results.first_focus(&self.sheet, self.plain_comparison, cx),
            page => results.focus.pages[page as usize].clone(),
        };
        window.focus(&focus, cx);
    }

    pub(super) fn result_page_focus(&self) -> Option<&FocusHandle> {
        let results = self.results.as_ref()?;
        Some(&results.focus.pages[results.page as usize])
    }

    pub(super) fn choose_results_page(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = self.locale;
        let Some(results) = &mut self.results else {
            return;
        };
        results.page = page;
        if page == Page::Steps && self.last_width < 900 && results.peek.is_none() {
            let failed = results.failed_step().cloned();
            let first = || results.report.tables.last().map(|table| table.node.clone());
            if let Some(step) = failed.or_else(first) {
                results.open_peek(&step, locale, window, cx);
            }
        }
        window.focus(&results.focus.pages[page as usize], cx);
        if page == Page::Earlier {
            self.visit_run_list(cx);
        }
        cx.notify();
    }

    fn choose_check(
        &mut self,
        group: usize,
        identity: RunIdentity,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.in_memory.is_some() || self.last_run_is_old() {
            return;
        }
        let Some(results) = self
            .results
            .as_mut()
            .filter(|r| r.identity == identity && r.page == Page::Results)
        else {
            return;
        };
        let Some(mut check) = results.check.take() else {
            return;
        };
        if group < 3 {
            check.group = group;
            if let Some(cells) = check.cells(&results.report, self.locale) {
                results.item = Some(Item::Rows(check.input));
                results.table_view = None;
                results.rows = Some(RowsView::of(cells, None, self.locale, w, c));
                results.text.clear();
                results.show_item();
            }
        } else {
            let output = check.output;
            results.check = Some(check);
            if results.item != Some(Item::Output(output)) {
                results.item = Some(Item::Output(output));
                results.table_view = None;
                results.open_rows(self.locale, w, c);
                results.show_item();
            }
            w.focus(
                &results.first_focus(&self.sheet, self.plain_comparison, c),
                c,
            );
            c.notify();
            return;
        }
        results.check = Some(check);
        w.focus(
            &results.first_focus(&self.sheet, self.plain_comparison, c),
            c,
        );
        c.notify();
    }

    fn choose_result_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.locale;
        let Some(results) = &mut self.results else {
            return;
        };
        let Some(focus) = results.item_focus(item).cloned() else {
            return;
        };
        self.sheet.follow[lower_panel::Tab::Results as usize] = false;
        results.show(item, locale, window, cx);
        results.show_item();
        let focus = if results.shows_item_list() {
            focus
        } else {
            results.first_focus(&self.sheet, self.plain_comparison, cx)
        };
        window.focus(&focus, cx);
        self.rule_follows(cx);
        cx.notify();
    }

    /// Choosing a step of the run selects it in the workflow, where it still is.
    pub(super) fn choose_run_step(
        &mut self,
        step: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = self.locale;
        if let Some(draft) = self.document.editable_mut()
            && draft.root().locate(step).is_some()
        {
            draft.additional_steps.clear();
            draft.selected = Some(step.clone());
        }
        if let Some(results) = &mut self.results {
            results.open_peek(step, locale, window, cx);
            if let Some((at, focus)) = results.summary.place(step) {
                results.scroll[2].scroll_to_item(at);
                window.focus(focus, cx);
            }
        }
        cx.notify();
    }

    fn step_is_there(&self, step: &Id) -> bool {
        let draft = self.document.editable();
        draft.is_some_and(|draft| draft.root().locate(step).is_some())
    }

    /// Opens the step that a run stopped at, or shows it first where another
    /// one is chosen.
    fn mend_run_step(&mut self, step: &Id, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = { self.document.editable() }.is_some_and(|draft| {
            draft.selected.as_ref() == Some(step) && draft.additional_steps.is_empty()
        });
        if self.stopped_inside(step).is_some() && !self.blocked(cx) {
            if let Some(draft) = self.document.editable_mut() {
                draft.additional_steps.clear();
                draft.selected = Some(step.clone());
            }
            self.open_subflow(subflow_canvas::Origin::Card, window, cx);
            // An unfinished value holds it back. Then the canvas shows the step.
            if self.subflow_canvas.is_none() {
                self.show_run_step(step, window, cx);
            }
            return;
        }
        match chosen && !self.blocked(cx) {
            true => self.edit_step(window, cx),
            false => self.show_run_step(step, window, cx),
        }
    }

    /// Go to the step in the flowchart or in the list of steps.
    pub(super) fn show_run_step(&mut self, step: &Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) || !self.step_is_there(step) {
            return;
        }
        if let Some(draft) = self.document.editable_mut() {
            draft.additional_steps.clear();
            draft.selected = Some(step.clone());
        }
        window.focus(&self.focus, cx);
        cx.notify();
        // The step has to be drawn before it can be scrolled to.
        let step = step.clone();
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, move |studio, window, cx| {
                studio.focus_selection(window, cx);
                // A value in Data that is not finished keeps the keyboard.
                studio.show_step_in_view(&step, window);
            });
        });
    }

    fn save_whole_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_memory.is_none()
            && let Some(results) = &self.results
            && let Some(at) = results.open_table()
        {
            self.save_result(
                Arc::clone(&results.report),
                (results.identity, at),
                result_export::SaveAs::Csv(self.choices.separator.delimiter()),
                window,
                cx,
            );
        }
    }

    pub(super) fn save_open_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = self.results.as_ref().filter(|_| self.in_memory.is_none()) else {
            return;
        };
        if let Some(table) = results
            .open_table()
            .or_else(|| results.input_check().map(|check| check.output))
        {
            let source = (results.identity, table);
            let delimiter = self.choices.separator.delimiter();
            let format = if results.projected(self.plain_comparison, cx) {
                let Some(view) = results.snapshot(self.plain_comparison, cx) else {
                    return;
                };
                result_export::SaveAs::Visible(delimiter, view)
            } else {
                result_export::SaveAs::Csv(delimiter)
            };
            self.save_result(Arc::clone(&results.report), source, format, window, cx);
        }
    }

    pub(super) fn save_open_workbook(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = self.results.as_ref().filter(|_| self.in_memory.is_none()) else {
            return;
        };
        let Some(source) = results.export_source() else {
            return;
        };
        let (report, workbook, earlier) = match results.item {
            Some(Item::Previous(_)) => {
                let Some(old) = &results.previous else { return };
                (&old.report, &old.workbook, true)
            }
            _ => (
                &results.report,
                &results.workbook,
                results.older || self.last_run_is_old(),
            ),
        };
        let format =
            result_export::SaveAs::Workbook(workbook.select(source.1, earlier, self.locale));
        self.save_result(Arc::clone(report), source, format, window, cx);
    }

    fn copy_result_range(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(results) = self.results.as_ref().filter(|r| {
            self.in_memory.is_none()
                && r.page == Page::Results
                && r.open_table().is_some()
                && (r.differences.is_none() || self.plain_comparison)
        }) else {
            return false;
        };
        let Some(copy) = results.rows.as_ref().and_then(|rows| rows.copy_range(cx)) else {
            return false;
        };
        let (message, failed) = match copy {
            Ok((text, formulas)) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                (
                    if formulas == 0 {
                        Msg::TableViewCopied
                    } else {
                        Msg::TableViewCopiedFormulas
                    },
                    false,
                )
            }
            Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => {
                (Msg::TableViewCopyLimit, true)
            }
            Err(_) => (Msg::TableViewCopyInvalid, true),
        };
        self.set_status(self.locale.label(message), failed);
        cx.notify();
        true
    }

    fn copy_open_result(&mut self, cx: &mut Context<Self>) {
        let Some(results) = self.results.as_ref().filter(|_| self.in_memory.is_none()) else {
            return;
        };
        let report = Arc::clone(&results.report);
        let Some(Item::Output(at)) = results.item else {
            return;
        };
        match &report.outputs[at].1 {
            Value::Table(table) => self.copy_result_table(table, (results.identity, at), cx),
            value => {
                let (words, refused) = match result_export::copy_value(view::plain_text(value)) {
                    Ok(text) => {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        (Msg::Source("Copied.", "Đã sao chép."), false)
                    }
                    Err(words) => (words, true),
                };
                self.set_status(self.locale.label(words), refused);
                cx.notify();
            }
        }
    }

    /// Show another report as if the same run had given it.
    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(super) fn replace_report(
        &mut self,
        report: RunReport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = self.results.as_mut().expect("a finished run");
        let ended = Ended {
            pin: old.pin.clone(),
            identity: old.identity,
            started: old.workbook.started(),
            utc_offset_seconds: old.workbook.utc_offset_seconds(),
            export_names: HashMap::new(),
            report,
            python: None,
            unsaved: false,
            stopped: false,
            sent_inputs: std::mem::take(&mut old.sent_inputs),
            files: std::mem::take(&mut old.files),
            took: old.took,
            inside: None,
            until: None,
        };
        self.show_ended_run(ended, None, window, cx);
    }

    #[cfg(test)]
    pub(super) fn open_result_named(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let outputs = &self.last_report().unwrap().outputs;
        let at = outputs.iter().position(|output| output.0.as_str() == id);
        self.choose_result_item(Item::Output(at.unwrap()), w, cx);
    }

    /// The rows of the table or of the list that is open, with commas.
    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(super) fn open_rows_text(&self, cx: &App) -> Vec<String> {
        let rows = self
            .results
            .as_ref()
            .and_then(|results| results.rows.as_ref());
        rows.map(|rows| rows.all(cx)).unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn last_report(&self) -> Option<&RunReport> {
        Some(&self.results.as_ref()?.report)
    }
}

impl Studio {
    pub(super) fn canvas_loop_step(&self, id: &Id) -> bool {
        self.current_results()
            .is_some_and(|r| r.loop_steps.contains(id))
    }

    pub(super) fn canvas_stop_id(&self) -> Option<&Id> {
        if self.canvas_run_active() {
            return None;
        }
        let report = &self.current_results()?.report;
        let last = report.events.last()?;
        (report.terminal == Terminal::WorkflowStopped && last.phase == Phase::Completed)
            .then_some(&last.node)
    }

    pub(super) fn canvas_elapsed(&self) -> Option<String> {
        if self.canvas_run_active() {
            return self
                .run_goes_on()
                .then(|| self.toolbar_run_time())
                .flatten();
        }
        Some(took_words(self.current_results()?.took, self.locale))
    }

    pub(super) fn canvas_evidence(&self, node: &Node) -> Option<flowchart_run::Evidence> {
        use in_memory_run::run_summary::TerminalMark;
        use lensweft_editor::Branch;
        if self.canvas_run_active() {
            return None;
        }
        let results = self.current_results()?;
        let report = &results.report;
        let id = node.id();
        let say = |en, vi| self.locale.label(Msg::Source(en, vi)).to_owned();
        // A loop can write a different value on each visit. A final report
        // alone does not establish the round of every displayed value.
        if results.loop_steps.contains(id) {
            return None;
        }
        let mark = results.summary.terminal_mark(id);
        let stop = self.canvas_stop_id() == Some(id);
        let skipped = matches!(mark, Some(TerminalMark::NotTaken))
            || (matches!(
                report.terminal,
                Terminal::WorkflowStopped | Terminal::Failed(_)
            ) && results.until.is_none()
                && mark.is_none()
                && !report.events.iter().any(|event| &event.node == id));
        let row = if skipped {
            Some((String::new(), say("Not run", "Chưa chạy")))
        } else if stop {
            Some((String::new(), say("Stopped", "Đã dừng")))
        } else if matches!(mark, Some(TerminalMark::Raised)) {
            report.business_reason.as_ref().map(|r| {
                (
                    String::new(),
                    run_results::excerpt(r.message.as_deref().unwrap_or(&r.code), false),
                )
            })
        } else if let Some(branch) = results.summary.taken(id) {
            Some((
                say("Answer", "Trả lời"),
                if branch == Branch::Then {
                    say("Yes", "Có")
                } else {
                    say("No", "Không")
                },
            ))
        } else if !matches!(mark, Some(TerminalMark::Completed)) {
            None
        } else if let Some(table) = report
            .tables
            .iter()
            .find(|t| &t.node == id && !t.overwritten_in_loop)
        {
            Some((say("Rows", "Số dòng"), table.rows.to_string()))
        } else {
            results.scalar_sources.get(id).and_then(|at| {
                let (output, value) = report.outputs.get(*at)?;
                if !matches!(
                    value,
                    Value::Text(_) | Value::Integer(_) | Value::Boolean(_) | Value::Date(_)
                ) {
                    return None;
                }
                let name = self.document.editable()?.variable_name(output)?;
                let text = if private_values::is_secret(name)
                    || private_values::is_secret(output.as_str())
                {
                    say("Hidden", "Đã ẩn")
                } else if let Value::Text(text) = value
                    && !text.is_empty()
                {
                    format!(
                        "“{}”",
                        run_results::excerpt(&preview_text(text, self.locale), false)
                    )
                } else {
                    shown_text(value, self.locale)
                };
                Some((name.to_owned(), text))
            })
        };
        Some(flowchart_run::Evidence {
            row,
            stop,
            skipped,
            time: results
                .card_times
                .get(id)
                .filter(|_| !skipped)
                .map(|d| took_words(*d, self.locale)),
        })
    }

    pub(super) fn publish_card_times(
        &mut self,
        identity: RunIdentity,
        times: HashMap<Id, Duration>,
    ) {
        if let Some(results) = self.results.as_mut().filter(|r| r.identity == identity) {
            results.card_times = times;
        }
    }
}

#[cfg(test)]
mod table_preview_tests {
    use super::*;
    #[test]
    fn step_preview_names_the_retained_extent_and_text_limit_in_both_languages() {
        let en = preview_limits(Locale::En, 5, 100_000, 20, 40);
        let vi = preview_limits(Locale::Vi, 5, 100_000, 20, 40);
        assert!(
            en.contains("Step preview")
                && en.contains("First 5 of 100,000 rows")
                && en.contains("20 of 40 columns")
        );
        assert!(
            vi.contains("Xem trước bước")
                && vi.contains("5 hàng đầu trong 100.000 hàng")
                && vi.contains("20 cột đầu trong 40 cột")
        );
        assert!(en.contains("100 characters") && vi.contains("100 ký tự"));
        assert!(en.contains('…') && vi.contains('…'));
    }
}
