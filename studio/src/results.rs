//! What a finished run gave. It stays while the user goes on editing, until the
//! next run starts or another workflow opens. After a run from the flowchart a
//! sheet lies over the lower part of it; the view Results has the whole width.
use super::*;
use crate::ui::rows::{Cells, RowsView};
use in_memory_run::{ExecutionStatus, run_summary::Summary};
use lensweft_runtime::{
    run_control::RunIdentity,
    runtime_v1::{Phase, RunReport, StepTable, Terminal, Value},
};
use run_results::SentInput;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) use view::{first_rows_words, row_words, shown_text, took_words, with_dots};
#[path = "results_view.rs"]
mod view;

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

impl Page {
    const ALL: [Self; 3] = [Self::Results, Self::Steps, Self::Earlier];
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
    Log,
    /// What the user entered before the run.
    Answers,
}

/// What the run hands over when it ends.
pub(super) struct Ended {
    pub(super) pin: DraftPin,
    pub(super) identity: RunIdentity,
    pub(super) report: RunReport,
    /// The user asked to stop. Results that came all the same are not shown.
    pub(super) stopped: bool,
    pub(super) sent_inputs: Vec<SentInput>,
    pub(super) took: Duration,
    /// Nothing was asked before the run, so it can start again at once.
    pub(super) direct: bool,
}

/// The first rows of the step that is chosen in the page Steps.
struct Peek {
    step: Id,
    tables: Vec<(String, RowsView)>,
}

pub(super) struct Results {
    pin: DraftPin,
    identity: RunIdentity,
    report: Arc<RunReport>,
    stopped: bool,
    sent_inputs: Vec<SentInput>,
    took: Duration,
    ended: Instant,
    direct: bool,
    summary: Summary,
    /// What a loop made last, so that the run kept its last round only.
    last_round: HashSet<Id>,
    /// The names of the results and of the tables of the steps.
    names: HashMap<Id, String>,
    pub(super) page: Page,
    items: Vec<(Item, FocusHandle)>,
    item: Option<Item>,
    rows: Option<RowsView>,
    /// The chosen value as it is read, when it is no table.
    text: String,
    peek: Option<Peek>,
    /// The sheet over the flowchart is open.
    sheet: bool,
    focus: ResultsFocus,
    /// The list, what is chosen in it, and the steps.
    scroll: [ScrollHandle; 3],
}

struct ResultsFocus {
    pages: [FocusHandle; 3],
    reading: FocusHandle,
    again: FocusHandle,
    open: FocusHandle,
    close: FocusHandle,
    show: FocusHandle,
    /// "Show the step" of each failure that a Try took over.
    caught: Vec<FocusHandle>,
    save: FocusHandle,
    copy: FocusHandle,
}

/// The variables whose value at the end of the run is from a step in a loop. The
/// workflow can change after the run, so this is known only while it ends.
fn last_round(draft: &Draft, report: &RunReport) -> HashSet<Id> {
    let mut steps = HashMap::new();
    let mut pending: Vec<_> = { draft.document().body().iter() }
        .map(|node| (node, false))
        .collect();
    while let Some((node, repeated)) = pending.pop() {
        let made: Vec<&Id> = match node {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => action.bindings().outputs.values().collect(),
            Node::Call { outputs, .. } => outputs.values().collect(),
            _ => node.loop_locals().collect(),
        };
        let repeated = repeated || matches!(node, Node::ForEach { .. });
        steps.insert(node.id(), (repeated, made));
        let arms = node.arms().flat_map(|(_, nodes)| nodes);
        pending.extend(arms.map(|node| (node, repeated)));
    }
    let mut last = HashMap::new();
    for event in &report.events {
        let wrote = matches!(event.phase, Phase::Completed | Phase::Iteration { .. });
        if let Some((repeated, made)) = steps.get(&event.node).filter(|_| wrote) {
            last.extend(made.iter().map(|id| (*id, *repeated)));
        }
    }
    // An attempt that failed took back its tables, and these are the ones left.
    for table in &report.tables {
        if let Some((repeated, _)) = steps.get(&table.node) {
            last.insert(&table.output, *repeated);
        }
    }
    let last = last.into_iter().filter(|(_, repeated)| *repeated);
    last.map(|(id, _)| id.clone()).collect()
}

impl Results {
    fn new(ended: Ended, draft: &Draft, locale: Locale, now: Instant, cx: &App) -> Self {
        let Ended {
            pin,
            identity,
            mut report,
            stopped,
            sent_inputs,
            took,
            direct,
        } = ended;
        // A stopped run gives nothing, not even by its steps. The log stays.
        if stopped || report.terminal == Terminal::Stopped {
            report.outputs.clear();
            report.tables.clear();
            report.first_rows = Default::default();
        }
        let summary = Summary::capture(draft, &report, locale, cx);
        let mut items = Vec::new();
        items.extend(run_results::problem(&report, locale).map(|_| Item::Problem));
        items.extend((!report.caught.is_empty()).then_some(Item::Caught));
        items.extend((0..report.outputs.len()).map(Item::Output));
        items.extend((!report.log.entries.is_empty()).then_some(Item::Log));
        items.extend((!sent_inputs.is_empty()).then_some(Item::Answers));
        // The table that the workflow ends with is what the user ran it for. One
        // that the user made a result goes before one that nothing reads, such as
        // the rows of a Join without a partner.
        let table = |item: &&Item| matches!(item, Item::Output(at) if matches!(report.outputs[*at].1, Value::Table(_)));
        let output = |item: &&Item| matches!(item, Item::Output(_));
        let item = items.first().filter(|item| **item == Item::Problem);
        let variables = draft.document().variables();
        let made = |item: &&Item| matches!(item, Item::Output(at) if variables.iter().any(|one| one.scope == lensweft_editor::Scope::Output && one.id == report.outputs[*at].0));
        let item = item.or_else(|| items.iter().rev().filter(table).find(made));
        let item = item.or_else(|| items.iter().rev().find(table));
        let item = item.or_else(|| items.iter().rev().find(output));
        let item = item.or(items.first()).copied();
        let stop = || cx.focus_handle().tab_stop(true);
        let caught = report.caught.iter().map(|_| stop()).collect();
        Self {
            pin,
            identity,
            names: names(draft),
            summary,
            last_round: last_round(draft, &report),
            report: Arc::new(report),
            stopped,
            sent_inputs,
            took,
            ended: now,
            direct,
            page: Page::Results,
            items: items.into_iter().map(|item| (item, stop())).collect(),
            item,
            rows: None,
            text: String::new(),
            peek: None,
            sheet: false,
            focus: ResultsFocus {
                pages: std::array::from_fn(|_| stop()),
                reading: stop(),
                again: stop(),
                open: stop(),
                close: stop(),
                show: stop(),
                caught,
                save: stop(),
                copy: stop(),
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
        let counted = self.report.tables.iter().rev().map(|table| &table.output);
        whole.map(|(id, _)| id).chain(counted).next().cloned()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn status(&self) -> ExecutionStatus {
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
            Some(format!("{caption}: {}", self.summary.title(failed)))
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

    /// Where the keyboard starts: at the chosen item, or at what the sheet
    /// shows where it has no list.
    fn first_focus(&self, sheet: bool, cx: &App) -> FocusHandle {
        match self.item.and_then(|item| self.item_focus(item)) {
            Some(item) if !sheet || self.items.len() > 1 => item.clone(),
            Some(_) => match &self.rows {
                Some(rows) => rows.focus_handle(cx),
                None => self.focus.reading.clone(),
            },
            None if sheet => self.focus.open.clone(),
            None => self.focus.pages[0].clone(),
        }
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

    /// The table that is open now, for Save and Copy.
    fn open_table(&self) -> Option<usize> {
        match self.item? {
            Item::Output(at) => {
                matches!(self.report.outputs.get(at)?.1, Value::Table(_)).then_some(at)
            }
            _ => None,
        }
    }

    fn open_rows(&mut self, locale: Locale, window: &mut Window, cx: &mut App) {
        let of = |cells, window: &mut Window, cx: &mut App| {
            Some(RowsView::of(cells, None, locale, window, cx))
        };
        self.text = match self.item {
            Some(Item::Output(at)) => match &self.report.outputs[at].1 {
                Value::Table(_) | Value::ListText(_) => String::new(),
                value => view::shown_text(value, locale),
            },
            _ => String::new(),
        };
        self.rows = match self.item {
            Some(Item::Output(at)) => match &self.report.outputs[at].1 {
                Value::Table(_) => of(Cells::Result(Arc::clone(&self.report), at), window, cx),
                Value::ListText(texts) => {
                    let name = locale.label(Msg::Source("Text", "Văn bản")).to_owned();
                    let rows = texts.iter().map(|text| vec![text.to_string()]);
                    let cells = Cells::Few {
                        names: vec![name],
                        rows: rows.collect(),
                    };
                    of(cells, window, cx)
                }
                _ => None,
            },
            _ => None,
        };
    }

    fn open_peek(&mut self, step: &Id, locale: Locale, window: &mut Window, cx: &mut App) {
        let tables = self
            .report
            .tables
            .iter()
            .filter(|table| table.node == *step);
        let tables = tables.filter_map(|table| {
            let cells = few_cells(&self.report, table)?;
            let words = view::first_rows_words(cells.count(), table.rows, locale);
            let name = format!("{}. {words}", self.name(&table.output));
            Some((name, RowsView::of(cells, None, locale, window, cx)))
        });
        self.peek = Some(Peek {
            step: step.clone(),
            tables: tables.collect(),
        });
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
    let mut tables = report.tables.iter().rev();
    few_cells(report, tables.find(|table| table.output == *id)?)
}

/// Names can repeat. Only then the place that a name has in the workflow says
/// which one it is.
fn names(draft: &Draft) -> HashMap<Id, String> {
    let variables = draft.document().variables();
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

impl Studio {
    /// The report of the run came. The workbench is free again.
    pub(super) fn show_ended_run(
        &mut self,
        ended: Ended,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let Some(draft) = self.document.editable() else {
            return;
        };
        let mut results = Results::new(ended, draft, self.locale, now, cx);
        results.open_rows(self.locale, window, cx);
        results.show_item();
        // A low window has no room for both, so the results get all of it.
        if !self.results_open && !Self::sheet_fits(window) {
            self.results_open = true;
        }
        results.sheet = !self.results_open;
        // A panel over the flowchart would hide the sheet.
        self.workbench.drawer = None;
        let focus = results.first_focus(results.sheet, cx);
        window.focus(&focus, cx);
        self.results = Some(results);
        cx.notify();
    }

    /// Another workflow took the place of the one that ran.
    pub(super) fn retire_results(&mut self) {
        let session = &self.document_session;
        self.results
            .take_if(|results| !Rc::ptr_eq(&results.pin.session, session));
        if self.document.editable().is_none() {
            self.results_open = false;
        }
    }

    /// Undo and the like keep the keyboard in the list that is on screen.
    pub(super) fn focus_open_result(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.focus_open_data(window, cx) {
            return true;
        }
        let results = self.results.as_ref().filter(|_| self.results_open);
        let focus = results.map(|results| results.first_focus(false, cx));
        if let Some(focus) = &focus {
            window.focus(focus, cx);
        }
        focus.is_some()
    }

    /// What was made in the language before is made again.
    pub(super) fn results_change_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.locale;
        if let Some(results) = &mut self.results {
            results.open_rows(locale, window, cx);
            if let Some(peek) = results.peek.take() {
                results.open_peek(&peek.step, locale, window, cx);
            }
        }
    }

    pub(super) fn sheet_fits(window: &Window) -> bool {
        window_frame::screen_size(window).height >= px(640.)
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

    /// The last run is from before a change of the workflow.
    pub(super) fn last_run_is_old(&self) -> bool {
        self.results.is_some() && self.current_results().is_none()
    }

    /// Whether a loop made what the last run kept of this one.
    pub(super) fn is_of_the_last_round(&self, id: &Id) -> bool {
        let results = self.results.as_ref();
        results.is_some_and(|results| results.last_round.contains(id))
    }

    /// The run that filled this table, and where the whole table is. A table
    /// that another step went on with is kept by its first rows only.
    pub(super) fn kept_table(&self, id: &Id) -> Option<(Arc<RunReport>, Option<usize>)> {
        let (report, _) = self.last_run()?;
        let table =
            |(output, value): &(Id, Value)| output == id && matches!(value, Value::Table(_));
        let whole = report.outputs.iter().position(table);
        let counted = report.tables.iter().any(|table| table.output == *id);
        (whole.is_some() || counted).then_some((report, whole))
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
        Some(&self.current_results()?.summary)
    }

    pub(super) fn results_sheet(&self, window: &Window) -> Option<&Results> {
        let results = self.results.as_ref()?;
        let hidden = self.results_open || self.workbench.drawer.is_some();
        (results.sheet && !hidden && Self::sheet_fits(window)).then_some(results)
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

    /// The tab on the bar. Run setup makes room for it, a run does not.
    pub(super) fn results_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_run(window, cx);
        self.open_results(window, cx);
    }

    pub(super) fn open_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.results_open || self.document.editable().is_none() || self.blocked(cx) {
            return;
        }
        self.close_data();
        self.results_open = true;
        if let Some(results) = &mut self.results {
            results.sheet = false;
            results.show_item();
            let focus = match results.page {
                Page::Results => results.first_focus(false, cx),
                page => results.focus.pages[page as usize].clone(),
            };
            window.focus(&focus, cx);
        }
        self.open_run_list(window, cx);
        cx.notify();
    }

    pub(super) fn leave_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_data() | std::mem::take(&mut self.results_open) {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn close_results_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(results) = &mut self.results
            && std::mem::take(&mut results.sheet)
        {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Escape goes up one level. False when there is nothing to close here.
    pub(super) fn dismiss_results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.dismiss_clearing(window, cx) || self.dismiss_data(window, cx) {
            return true;
        }
        if self.results_open {
            self.leave_results(window, cx);
            return true;
        }
        let inside = self.results_have_keys(window, cx);
        if inside {
            self.close_results_sheet(window, cx);
        }
        inside
    }

    /// The keyboard is in the view Results or in the sheet, so the keys that
    /// change the chosen step have nothing to do.
    pub(super) fn results_have_keys(&self, window: &Window, cx: &App) -> bool {
        if self.page_open() {
            return true;
        }
        let Some(results) = self.results_sheet(window) else {
            return false;
        };
        let focus = &results.focus;
        let own = [&focus.reading, &focus.again, &focus.open, &focus.close];
        let own = own
            .into_iter()
            .chain([&focus.show, &focus.save, &focus.copy])
            .chain(&focus.caught)
            .chain(results.items.iter().map(|(_, focus)| focus));
        let rows = results.rows.as_ref().map(|rows| rows.focus_handle(cx));
        own.chain(&rows)
            .any(|focus| focus.contains_focused(window, cx))
    }

    fn choose_results_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.locale;
        let Some(results) = &mut self.results else {
            return;
        };
        results.page = page;
        if page == Page::Steps && results.peek.is_none() {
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

    fn choose_result_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.locale;
        let Some(results) = &mut self.results else {
            return;
        };
        let Some(focus) = results.item_focus(item).cloned() else {
            return;
        };
        if results.item != Some(item) {
            results.item = Some(item);
            results.open_rows(locale, window, cx);
            results.scroll[1].set_offset(point(px(0.), px(0.)));
        }
        results.show_item();
        window.focus(&focus, cx);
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

    /// Go to the step in the flowchart or in the list of steps.
    pub(super) fn show_run_step(&mut self, step: &Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) || !self.step_is_there(step) {
            return;
        }
        if let Some(draft) = self.document.editable_mut() {
            draft.additional_steps.clear();
            draft.selected = Some(step.clone());
        }
        self.results_open = false;
        self.close_data();
        window.focus(&self.focus, cx);
        cx.notify();
        // The step has to be drawn before it can be scrolled to.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |studio, window, cx| {
                studio.focus_selection(window, cx)
            });
        });
    }

    fn run_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() {
            self.run_in_memory(None, window, cx);
        }
    }

    fn save_open_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = &self.results else {
            return;
        };
        if let Some(table) = results.open_table() {
            let source = (results.identity, table);
            self.save_result(Arc::clone(&results.report), source, window, cx);
        }
    }

    fn copy_open_result(&mut self, cx: &mut Context<Self>) {
        let Some(results) = &self.results else {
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
        let old = self.results.take().expect("a finished run");
        let ended = Ended {
            pin: old.pin,
            identity: old.identity,
            report,
            stopped: false,
            sent_inputs: old.sent_inputs,
            took: old.took,
            direct: old.direct,
        };
        self.show_ended_run(ended, window, cx);
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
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

    #[cfg(all(test, debug_assertions))]
    pub(super) fn last_report(&self) -> Option<&RunReport> {
        Some(&self.results.as_ref()?.report)
    }
}
