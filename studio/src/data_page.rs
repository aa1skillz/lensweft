//! What the workflow works with, on one page: its tables, what it asks when it
//! runs and its other values. Each one says what the last run put in it, which
//! step fills it and which steps use it. Nothing is read or run from here.
use super::*;
use crate::input::TextInput;
use crate::ui::rows::{Cells, RowsView};
use gpui::{Subscription, Task};
use lensweft_editor::workflow::typed_table::{
    CellCompare, DATE_PATTERNS, DatePattern, ExactNumber, NumberFormat, Separator,
};
use lensweft_editor::{Input, Scalar, Scope, Variable};
use lensweft_runtime::csv::DataTable;
use lensweft_runtime::run_control::RunIdentity;
use lensweft_runtime::runtime_v1::{RunReport, SUMMARY_BARS, Value, column_summary};
use lensweft_wait::StopSignal;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[path = "data_page_view.rs"]
mod view;

pub(super) const TITLE: Msg = Msg::Source("Data", "Dữ liệu");

/// How many cells say how a column can be read.
const SAMPLE: usize = 50;

/// The steps that fill a variable and the ones that use it, in their order and
/// from both ways of every If.
#[derive(Default)]
pub(super) struct Uses<'a> {
    pub(super) writers: Vec<&'a Node>,
    pub(super) readers: Vec<&'a Node>,
}

/// One pass over the document, so a long workflow is never gone through again.
pub(super) fn uses(document: &lensweft_editor::WorkflowDocument) -> HashMap<&Id, Uses<'_>> {
    let mut uses: HashMap<&Id, Uses<'_>> = HashMap::new();
    let mut pending: Vec<&Node> = document.body().iter().rev().collect();
    while let Some(node) = pending.pop() {
        match node {
            Node::ForEach { items, .. } => {
                uses.entry(items).or_default().readers.push(node);
                for local in node.loop_locals() {
                    uses.entry(local).or_default().writers.push(node);
                }
            }
            Node::IfV2 { condition, .. } => {
                for id in condition.variables().into_iter().collect::<HashSet<_>>() {
                    uses.entry(id).or_default().readers.push(node);
                }
            }
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => {
                let bindings = action.bindings();
                // A step counts once, however many of its fields share the variable.
                let rules = action.rule_variables();
                let mut read: HashSet<&Id> = bindings
                    .inputs
                    .values()
                    .filter_map(|input| match input {
                        Input::Variable(id) => Some(id),
                        _ => None,
                    })
                    .collect();
                // The rules of a typed Filter name declared variables too.
                let declared = document.variables().iter().map(|v| &v.id);
                read.extend(declared.filter(|id| rules.iter().any(|(rule, _)| rule == *id)));
                for id in read {
                    uses.entry(id).or_default().readers.push(node);
                }
                for id in bindings.outputs.values().collect::<HashSet<_>>() {
                    uses.entry(id).or_default().writers.push(node);
                }
            }
            _ => {}
        }
        let inside: Vec<_> = node.arms().map(|(_, nodes)| nodes).collect();
        pending.extend(
            inside
                .into_iter()
                .rev()
                .flat_map(|nodes| nodes.iter().rev()),
        );
    }
    uses
}

/// How the cells of a column can be read. It is only said here: a step has its
/// own setting for it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reading {
    Text,
    Number,
    Date,
}

/// What is in one column of a finished table, counted over all its rows.
#[derive(Clone, Debug, PartialEq)]
struct Facts {
    reading: Reading,
    rows: usize,
    empty: usize,
    /// The cells that are no such number or date, and the first of them with
    /// the row they are in.
    unfit: usize,
    unfit_cells: Vec<(usize, String)>,
    spaces: usize,
    different: usize,
    common: Vec<(String, usize)>,
    /// The smallest, the middle one and the largest.
    range: Option<[String; 3]>,
    bars: Option<[usize; SUMMARY_BARS]>,
}

/// The ways to read a column that its first cells allow. Two ways that would
/// give another number leave it a text: nobody is told a wrong amount.
fn readings(table: &DataTable, column: usize) -> Vec<CellCompare> {
    use Separator::{Comma, Dot};

    let cells = table
        .rows()
        .iter()
        .filter_map(|row| row.cells().get(column));
    let cells = cells
        .map(|cell| cell.trim())
        .filter(|cell| !cell.is_empty());
    let cells: Vec<_> = cells.take(SAMPLE).collect();
    let most = |fits: &dyn Fn(&str) -> bool| {
        let fit = cells.iter().filter(|cell| fits(cell)).count();
        !cells.is_empty() && fit * 10 >= cells.len() * 9
    };
    let number = |decimal, group| {
        let format = NumberFormat::new(decimal, group)?;
        most(&|cell| ExactNumber::parse(format, cell).is_some())
            .then_some(CellCompare::Number(format))
    };
    if let Some(plain) = number(Dot, None) {
        return vec![plain];
    }
    let grouped = number(Dot, Some(Comma));
    let comma = number(Comma, None);
    if grouped.is_some() != comma.is_some() {
        return grouped.or(comma).into_iter().collect();
    }
    if let (None, Some(both)) = (grouped, number(Comma, Some(Dot))) {
        return vec![both];
    }
    let looks_like_a_day = |cell: &str| {
        let parts = cell.split(['-', '/']);
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        parts.clone().count() == 3 && parts.into_iter().all(digits)
    };
    if !most(&looks_like_a_day) {
        return Vec::new();
    }
    let days = DATE_PATTERNS.into_iter().filter_map(DatePattern::new);
    days.map(CellCompare::Date).collect()
}

fn facts(table: &DataTable, column: usize, stopped: &dyn Fn() -> bool) -> Option<Facts> {
    let of = |compare| column_summary(table, column, compare, stopped).ok();
    let text = of(CellCompare::Text { ignore_case: false });
    // A few cells that do not fit are what the user wants to know about.
    let mut read: Vec<_> = readings(table, column)
        .into_iter()
        .filter_map(|compare| Some((compare, of(compare)?)))
        .filter(|(_, found)| found.different > 0 && found.unfit * 20 <= found.rows - found.empty)
        .collect();
    read.sort_by_key(|(_, found)| found.unfit);
    let same = matches!(&read[..], [(_, a), (_, b), ..] if a.unfit == b.unfit);
    let read = read.into_iter().next().filter(|_| !same);
    let (reading, found) = match (read, text) {
        (Some((CellCompare::Date(_), found)), _) => (Reading::Date, found),
        (Some((_, found)), _) => (Reading::Number, found),
        (None, text) => (Reading::Text, text?),
    };
    let cell = |row: usize| {
        let cell = table.rows()[row].cells().get(column);
        run_results::excerpt(cell.map_or("", |cell| cell.trim()), false)
    };
    Some(Facts {
        reading,
        rows: found.rows,
        empty: found.empty,
        unfit: found.unfit,
        unfit_cells: found
            .unfit_rows
            .iter()
            .map(|row| (*row, cell(*row)))
            .collect(),
        spaces: found.extra_spaces,
        different: found.different,
        common: found
            .common
            .iter()
            .map(|(row, times)| (cell(*row), *times))
            .collect(),
        range: found.range.map(|rows| rows.map(cell)),
        bars: found.bars,
    })
}

/// The columns of the chosen table. They are counted one after another away from
/// the window, and no longer than somebody looks.
struct Look {
    names: Vec<String>,
    facts: Vec<Option<Facts>>,
    stop: StopSignal,
    _work: Option<Task<()>>,
}

impl Drop for Look {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

struct Page {
    pin: DraftPin,
    run: Option<RunIdentity>,
    /// Every variable, with what brings the keyboard to it.
    items: Vec<(Id, FocusHandle)>,
    chosen: Option<Id>,
    find: Entity<TextInput>,
    _find: Subscription,
    /// The cells of the chosen table instead of its columns.
    cells: bool,
    rows: Option<RowsView>,
    look: Look,
    columns: Vec<FocusHandle>,
    column: Option<usize>,
    /// Only the chosen one fits into a narrow window.
    detail: bool,
    new: FocusHandle,
    back: FocusHandle,
    close: FocusHandle,
    tabs: [FocusHandle; 2],
    scroll: [ScrollHandle; 3],
}

#[derive(Default)]
pub(super) struct DataPage(Option<Box<Page>>);

/// The three parts of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Tables,
    Asked,
    Values,
}

fn part(variable: &Variable) -> Part {
    match (variable.scope, variable.ty) {
        (Scope::Input, _) => Part::Asked,
        (_, Scalar::DataTable) => Part::Tables,
        _ => Part::Values,
    }
}

/// The variables in the order of the list.
fn listed(draft: &Draft) -> Vec<&Variable> {
    let mut all: Vec<_> = draft.document().variables().iter().collect();
    all.sort_by_key(|variable| part(variable));
    all
}

impl Look {
    fn none(names: Vec<String>) -> Self {
        Self {
            facts: names.iter().map(|_| None).collect(),
            names,
            stop: StopSignal::default(),
            _work: None,
        }
    }

    fn of(report: Arc<RunReport>, at: usize, names: Vec<String>, cx: &mut Context<Studio>) -> Self {
        let mut look = Self::none(names);
        let stop = look.stop.clone();
        let count = look.names.len();
        look._work = Some(cx.spawn(async move |studio, cx| {
            for column in 0..count {
                let (report, control) = (Arc::clone(&report), stop.control());
                let found = cx.background_spawn(async move {
                    let Some((_, Value::Table(table))) = report.outputs.get(at) else {
                        return None;
                    };
                    facts(table, column, &|| control.check().is_err())
                });
                let found = found.await;
                let told = studio.update(cx, |s, cx| {
                    // Another table was chosen: this work was dropped with it.
                    let page = s.data.0.as_mut();
                    if let Some(place) = page.and_then(|page| page.look.facts.get_mut(column)) {
                        *place = found;
                        cx.notify();
                    }
                });
                if told.is_err() {
                    return;
                }
            }
        }));
        look
    }
}

impl Studio {
    pub(super) fn data_open(&self) -> bool {
        self.data.0.is_some()
    }

    /// Results or Data lies over the workflow.
    pub(super) fn page_open(&self) -> bool {
        self.results_open || self.data_open()
    }

    pub(super) fn close_data(&mut self) -> bool {
        self.data.0.take().is_some()
    }

    /// Data on the bar opens the page and closes it again.
    pub(super) fn toggle_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data_open() {
            self.leave_results(window, cx);
            return;
        }
        if self.document.editable().is_none() || self.blocked(cx) {
            return;
        }
        self.leave_results(window, cx);
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let label = self.locale.label(Msg::Source(
            "Find a table or a value",
            "Tìm bảng hoặc giá trị",
        ));
        let find = cx.new(|cx| TextInput::single_line(self.theme(), "", label, cx).for_a_search(36.));
        let watch = cx.observe(&find, |_, _, cx| cx.notify());
        let stop = || cx.focus_handle().tab_stop(true);
        self.data.0 = Some(Box::new(Page {
            pin,
            run: None,
            items: Vec::new(),
            chosen: None,
            _find: watch,
            find,
            cells: false,
            rows: None,
            look: Look::none(Vec::new()),
            columns: Vec::new(),
            column: None,
            detail: false,
            new: stop(),
            back: stop(),
            close: stop(),
            tabs: std::array::from_fn(|_| stop()),
            scroll: std::array::from_fn(|_| ScrollHandle::new()),
        }));
        self.fill_data(window, cx);
        self.data_takes_keys(window, cx);
        cx.notify();
    }

    /// Follow the workflow and its last run while the page is open.
    pub(super) fn refresh_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.data.0 else {
            return;
        };
        if self.document.editable().is_none() {
            self.close_data();
            return;
        }
        let run = self.last_run().map(|(_, identity)| identity);
        if page.pin.matches(self) && page.run == run {
            return;
        }
        let keys = page.items.iter().any(|(_, focus)| focus.is_focused(window));
        self.fill_data(window, cx);
        if keys {
            self.data_takes_keys(window, cx);
        }
    }

    /// The list again, and what is chosen in it as long as it is there.
    fn fill_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let run = self.last_run().map(|(_, identity)| identity);
        let pin = DraftPin::current(self);
        let (Some(draft), Some(pin), Some(page)) =
            (self.document.editable(), pin, self.data.0.as_mut())
        else {
            return;
        };
        let mut old: HashMap<Id, FocusHandle> = page.items.drain(..).collect();
        let items = listed(draft).into_iter().map(|variable| {
            let focus = old.remove(&variable.id);
            let focus = focus.unwrap_or_else(|| cx.focus_handle().tab_stop(true));
            (variable.id.clone(), focus)
        });
        page.items = items.collect();
        (page.pin, page.run) = (pin, run);
        let there = |id: &Id| page.items.iter().any(|(item, _)| item == id);
        let kept = page.chosen.take().filter(|id| there(id));
        // The last table of a run is what most people come for.
        let made = self
            .results
            .as_ref()
            .and_then(|results| results.last_table());
        let made = made.filter(|id| there(id));
        let first = || page.items.first().map(|(id, _)| id.clone());
        page.chosen = kept.or(made).or_else(first);
        self.open_data_item(window, cx);
    }

    /// What the chosen one holds, from the last run.
    fn open_data_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.locale;
        let chosen = self.data.0.as_ref().and_then(|page| page.chosen.clone());
        let Some(chosen) = chosen else { return };
        let (cells, whole) = match self.kept_table(&chosen) {
            Some((report, Some(at))) => (
                Some(Cells::Result(Arc::clone(&report), at)),
                Some((report, at)),
            ),
            Some((report, None)) => (results::first_cells(&report, &chosen), None),
            None => (None, None),
        };
        let names: Vec<String> = match &cells {
            Some(cells) => cells.names().into_iter().map(str::to_owned).collect(),
            None => Vec::new(),
        };
        let rows = cells.map(|cells| RowsView::of(cells, None, locale, window, cx));
        let columns = names
            .iter()
            .map(|_| cx.focus_handle().tab_stop(true))
            .collect();
        let look = match whole {
            Some((report, at)) => Look::of(report, at, names, cx),
            None => Look::none(names),
        };
        if let Some(page) = &mut self.data.0 {
            (page.rows, page.look, page.columns, page.column) = (rows, look, columns, None);
        }
    }

    fn data_takes_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.data.0 else { return };
        let chosen = |(id, _): &&(Id, FocusHandle)| Some(id) == page.chosen.as_ref();
        let at = page.items.iter().position(|item| chosen(&item));
        match at {
            Some(at) if !page.detail => {
                page.scroll[0].scroll_to_item(at);
                window.focus(&page.items[at].1, cx);
            }
            Some(_) => window.focus(&page.back, cx),
            None => window.focus(&page.new, cx),
        }
    }

    /// Undo and the like keep the keyboard on this page.
    pub(super) fn focus_open_data(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.data_open() {
            self.data_takes_keys(window, cx);
        }
        self.data_open()
    }

    pub(super) fn choose_data(&mut self, id: &Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.data.0 else { return };
        let Some((_, focus)) = page.items.iter().find(|(item, _)| item == id) else {
            return;
        };
        window.focus(focus, cx);
        if page.chosen.as_ref() != Some(id) {
            page.chosen = Some(id.clone());
            page.scroll[1].set_offset(Point::default());
            page.scroll[2].set_offset(Point::default());
            self.open_data_item(window, cx);
        }
        cx.notify();
    }

    fn choose_column(
        &mut self,
        column: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.data.0 else { return };
        let focus = column.or(page.column).and_then(|at| page.columns.get(at));
        if let Some(focus) = focus {
            window.focus(focus, cx);
        }
        page.column = column;
        cx.notify();
    }

    fn show_cells(&mut self, cells: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.data.0 {
            page.cells = cells;
            window.focus(&page.tabs[usize::from(cells)], cx);
            cx.notify();
        }
    }

    /// In a narrow window the list and the chosen one take turns.
    fn show_detail(&mut self, detail: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.data.0 {
            page.detail = detail;
            self.data_takes_keys(window, cx);
            cx.notify();
        }
    }

    /// Escape goes back one level at a time. False when the page is not open.
    pub(super) fn dismiss_data(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(page) = &self.data.0 else {
            return false;
        };
        if page.find.read(cx).is_composing() {
            return true;
        }
        if page.detail && page.back.is_rendered(window) {
            self.show_detail(false, window, cx);
        } else if page.column.is_some() {
            self.choose_column(None, window, cx);
        } else {
            self.leave_results(window, cx);
        }
        true
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "data_page_test.rs"]
mod tests;
