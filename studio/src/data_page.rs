//! What the workflow works with, on one page: its tables, what it asks when it
//! runs and its other values. Each one says what the last run put in it, which
//! step fills it and which steps use it. Nothing is read or run from here.
use super::*;
use crate::input::TextInput;
use crate::ui::rows::Cells;
use gpui::{Subscription, Task};
use lensweft_editor::workflow::typed_table::{
    CellCompare, DATE_PATTERNS, DatePattern, ExactNumber, NumberFormat, Separator,
};
use lensweft_editor::{Input, Scalar, Scope, Variable, WorkflowDocument};
use lensweft_runtime::csv::DataTable;
use lensweft_runtime::run_control::RunIdentity;
use lensweft_runtime::runtime_v1::{RunReport, SUMMARY_BARS, Terminal, Value, column_summary};
use lensweft_wait::StopSignal;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[path = "data_page_drop.rs"]
mod drop_value;
#[path = "data_page_sheet.rs"]
mod sheet;
pub(super) use sheet::Overview;
#[path = "data_lit.rs"]
mod lit;
#[path = "data_name.rs"]
mod name;
#[path = "data_page_ports.rs"]
mod ports;
#[path = "data_saved.rs"]
pub(super) mod saved;
#[path = "data_page_structure.rs"]
mod structure;
use structure::Structure;
#[path = "data_page_view.rs"]
mod view;
pub(super) use view::type_words;

pub(super) const TITLE: Msg = Msg::Source("Data", "Dữ liệu");

/// How many cells say how a column can be read.
const SAMPLE: usize = 50;

/// A wider table lists and counts only its first columns. Rows has all of them.
const COLUMNS: usize = 100;

/// So many columns of a table stand below its name before one asks for all.
const FEW_COLUMNS: usize = 8;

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
            Node::Call {
                inputs, outputs, ..
            } => {
                let read = inputs.values().flat_map(Input::call_sources);
                for id in read.collect::<HashSet<_>>() {
                    uses.entry(id).or_default().readers.push(node);
                }
                for id in outputs.values().collect::<HashSet<_>>() {
                    uses.entry(id).or_default().writers.push(node);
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
/// give another number leave it a text: nobody is told a wrong amount. What
/// speaks against a number is looked for in every cell. None when stopped.
pub(super) fn readings(
    table: &DataTable,
    column: usize,
    stopped: &dyn Fn() -> bool,
) -> Option<Vec<CellCompare>> {
    use Separator::{Comma, Dot};

    let cells = table
        .rows()
        .iter()
        .filter_map(|row| row.cells().get(column));
    let cells = cells
        .map(|cell| cell.trim())
        .filter(|cell| !cell.is_empty());
    let every = cells.clone();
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
    // 007 is a code: as a number it would be the same as 7.
    let code = |cell: &&str| {
        let digits = cell.trim_start_matches(['+', '-']).as_bytes();
        matches!(digits, [b'0', next, ..] if next.is_ascii_digit())
            && digits.iter().all(u8::is_ascii_digit)
    };
    let grouped_by_dots = NumberFormat::new(Comma, Some(Dot))?;
    let (mut points, mut thousands) = (0_usize, 0_usize);
    for (at, cell) in every.enumerate() {
        if at % 1024 == 0 && stopped() {
            return None;
        }
        if code(&cell) {
            return Some(Vec::new());
        }
        if cell.contains('.') {
            // "n.a." says nothing about the numbers beside it.
            let fits = ExactNumber::parse(grouped_by_dots, cell).is_some();
            let plain = ExactNumber::parse(NumberFormat::PLAIN, cell).is_some();
            points += usize::from(fits || plain);
            thousands += usize::from(fits);
        }
    }
    let dots = number(Comma, Some(Dot));
    if let Some(plain) = number(Dot, None) {
        // 1.500 is one and a half, or one thousand five hundred.
        return Some(match points > 0 && thousands * 10 >= points * 9 {
            true => Vec::new(),
            false => vec![plain],
        });
    }
    let grouped = number(Dot, Some(Comma));
    let comma = number(Comma, None);
    if grouped.is_some() != comma.is_some() {
        return Some(grouped.or(comma).into_iter().collect());
    }
    if let (None, Some(both)) = (grouped, dots) {
        return Some(vec![both]);
    }
    let looks_like_a_day = |cell: &str| {
        let parts = cell.split(['-', '/']);
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        parts.clone().count() == 3 && parts.into_iter().all(digits)
    };
    if !most(&looks_like_a_day) {
        return Some(Vec::new());
    }
    let days = DATE_PATTERNS.into_iter().filter_map(DatePattern::new);
    Some(days.map(CellCompare::Date).collect())
}

fn facts(
    table: &DataTable,
    column: usize,
    locale: Locale,
    stopped: &dyn Fn() -> bool,
) -> Option<Facts> {
    let of = |compare| column_summary(table, column, compare, stopped).ok();
    let text = of(CellCompare::Text { ignore_case: false });
    // A few cells that do not fit are what the user wants to know about.
    let mut read: Vec<_> = readings(table, column, stopped)?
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
        (None, Some(text)) => (Reading::Text, text),
        // A column that a step counted holds numbers only.
        (None, None) => {
            let plain = NumberFormat::new(Separator::Dot, None)?;
            (Reading::Number, of(CellCompare::Number(plain))?)
        }
    };
    let cell = |row: usize| {
        let cell = table.rows()[row].cells().get(column);
        let cell = cell.map_or("", |cell| cell.as_ref());
        results::with_dots(&safe_excerpt(cell, locale), str::to_owned)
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
    /// How many of them were looked at. One without facts could not be counted.
    done: usize,
    stop: StopSignal,
    _work: Option<Task<()>>,
}

impl Drop for Look {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

const VIRTUAL_AT: usize = 40;

struct Page {
    visible: std::cell::RefCell<Option<Rc<view::Visible>>>,
    long_list: gpui::ListState,
    eligible: std::cell::RefCell<Option<drop_value::Eligible>>,
    use_menu: bool,
    use_focus: FocusHandle,
    dragged: Option<gpui::WeakEntity<drop_value::Preview>>,
    structure: Structure,
    folds: HashMap<Id, (Option<Id>, bool)>,
    pin: DraftPin,
    run: Option<RunIdentity>,
    locale: Locale,
    /// Every variable, with what brings the keyboard to it.
    items: Vec<(Id, FocusHandle)>,
    chosen: Option<Id>,
    find: Entity<TextInput>,
    _find: Subscription,
    /// The last run kept rows of the chosen table.
    kept: bool,
    look: Look,
    columns: Vec<FocusHandle>,
    column: Option<usize>,
    /// All columns of the chosen table, and not only the first of them.
    every_column: bool,
    /// What there is to know about the chosen one stands below its name.
    detail: bool,
    /// The group of what no step works with is open.
    unused: bool,
    unused_head: FocusHandle,
    new: FocusHandle,
    manage: FocusHandle,
    overview: FocusHandle,
    add_ports: [FocusHandle; 2],
    delete_port: FocusHandle,
    port_form: Option<ports::AddPort>,
    /// Opens the rows of the chosen table in Results.
    see_rows: FocusHandle,
    more_columns: FocusHandle,
    /// Where the chosen column stands, for the keyboard to bring it into sight.
    column_at: Rc<Cell<Option<Bounds<Pixels>>>>,
    rename: FocusHandle,
    scroll: ScrollHandle,
    /// The name that is being written here.
    naming: Option<name::Naming>,
    /// What the file keeps for the chosen one, when it is something to give.
    saved: Option<saved::SavedField>,
    /// The steps of the chosen one stand out, because a person chose it.
    lit: bool,
    hovered: Option<Id>,
}

#[derive(Default)]
pub(super) struct DataPage(Option<Box<Page>>, Option<Bookmark>);

/// Keep navigation and new declarations while the dock is hidden.
struct Bookmark {
    chosen: Option<Id>,
    find: Entity<TextInput>,
    detail: bool,
    unused: bool,
    port_form: Option<ports::AddPort>,
    naming: Option<name::Naming>,
}

/// The parts of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Asked,
    /// Given like the ones above, by the file.
    Config,
    Variables,
    Outputs,
    /// No step fills it or works with it.
    Unused,
}

impl Part {
    const ORDER: [Self; 5] = [
        Self::Asked,
        Self::Config,
        Self::Variables,
        Self::Outputs,
        Self::Unused,
    ];

    fn port(self) -> Option<ports::Port> {
        match self {
            Self::Asked => Some(ports::Port::Input),
            Self::Outputs => Some(ports::Port::Output),
            _ => None,
        }
    }
}

fn part(document: &WorkflowDocument, uses: &HashMap<&Id, Uses<'_>>, variable: &Variable) -> Part {
    match (variable.scope, variable.ty) {
        (Scope::Input, _) if document.saved_value(&variable.id).is_some() => Part::Config,
        (Scope::Input, _) => Part::Asked,
        (Scope::Output, _) => Part::Outputs,
        _ if !uses.contains_key(&variable.id) => Part::Unused,
        _ => Part::Variables,
    }
}

/// The place of a row among the headings.
fn data_list_row(rows: &[Row<'_>], index: usize) -> usize {
    let selected = rows[index].0;
    let headings = Part::ORDER
        .into_iter()
        .take_while(|group| *group <= selected)
        .filter(|group| {
            group.port().is_some()
                || *group == Part::Variables
                || rows[..=index].iter().any(|(part, _)| part == group)
        })
        .count();
    index + headings
}

type Row<'a> = (Part, &'a Variable);

/// Locals follow their first writer, including nested steps. Ties keep declaration order.
fn listed(draft: &Draft) -> Vec<Row<'_>> {
    let document = draft.document();
    let uses = uses(document);
    let mut pending: Vec<_> = document.body().iter().rev().collect();
    let mut ranks = HashMap::new();
    while let Some(node) = pending.pop() {
        ranks.insert(node.id(), ranks.len());
        let arms: Vec<_> = node.arms().collect();
        pending.extend(
            arms.into_iter()
                .rev()
                .flat_map(|(_, nodes)| nodes.iter().rev()),
        );
    }
    let mut all: Vec<_> = document
        .variables()
        .iter()
        .map(|variable| (part(document, &uses, variable), variable))
        .collect();
    all.sort_by_key(|(part, variable)| {
        let rank = (*part == Part::Variables)
            .then(|| {
                uses.get(&variable.id)?
                    .writers
                    .first()
                    .and_then(|n| ranks.get(n.id()).copied())
            })
            .flatten();
        // A terminal table leads the tables that feed it, in writer order.
        let terminal = variable.ty == Scalar::DataTable
            && uses
                .get(&variable.id)
                .is_some_and(|refs| !refs.writers.is_empty() && refs.readers.is_empty());
        (*part, *part == Part::Variables && !terminal, rank)
    });
    all
}

/// Search retained column names as well as declarations, without reopening source files.
fn found<'a>(draft: &'a Draft, page: &Page, cx: &App) -> Vec<Row<'a>> {
    let asked = page.find.read(cx).value().trim().to_lowercase();
    let vars = draft.document().variables();
    page.structure
        .order
        .iter()
        .filter_map(|&(part, i)| {
            let one = vars.get(i)?;
            let visible = if asked.is_empty() {
                page.structure
                    .parents
                    .get(&one.id)
                    .is_none_or(|parent| page.loop_open(parent, draft))
            } else {
                one.name.to_lowercase().contains(&asked)
                    || page.column_hit(&one.id, &asked)
                    || page.structure.loops.get(&one.id).is_some_and(|row| {
                        row.fields.iter().any(|field| {
                            vars.iter()
                                .any(|v| &v.id == field && v.name.to_lowercase().contains(&asked))
                        })
                    })
            };
            visible.then_some((part, one))
        })
        .collect()
}

impl Page {
    /// A search looks into the closed group too.
    fn shows_unused(&self, cx: &App) -> bool {
        self.unused || !self.find.read(cx).value().trim().is_empty()
    }

    /// The rows that stand in the list now.
    fn rows_in_sight<'a>(&self, draft: &'a Draft, cx: &App) -> Vec<Row<'a>> {
        let mut rows = found(draft, self, cx);
        if !self.shows_unused(cx) {
            rows.retain(|(part, _)| *part != Part::Unused);
        }
        rows
    }
}

fn search(theme: Theme, locale: Locale, text: &str, cx: &mut Context<Studio>) -> Search {
    let label = locale.label(Msg::Source("Find data", "Tìm dữ liệu"));
    let field = cx.new(|cx| {
        let mut field = TextInput::single_line(
            Theme {
                panel: theme.hover,
                ..theme
            },
            "",
            label,
            cx,
        )
        .with_value(text)
        .for_a_search(36.);
        field.stage_ink(crate::input::StageInk::Plain);
        field
    });
    let watch = cx.observe(&field, |_, _, cx| cx.notify());
    (field, watch)
}

type Search = (Entity<TextInput>, Subscription);

impl Look {
    fn none(names: Vec<String>) -> Self {
        Self {
            facts: names.iter().take(COLUMNS).map(|_| None).collect(),
            names,
            done: 0,
            stop: StopSignal::default(),
            _work: None,
        }
    }

    fn of(
        report: Arc<RunReport>,
        at: usize,
        names: Vec<String>,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut look = Self::none(names);
        let stop = look.stop.clone();
        let count = look.facts.len();
        look._work = Some(cx.spawn(async move |studio, cx| {
            for column in 0..count {
                let (report, control) = (Arc::clone(&report), stop.control());
                let found = cx.background_spawn(async move {
                    let Some((_, Value::Table(table))) = report.outputs.get(at) else {
                        return None;
                    };
                    if table
                        .columns()
                        .nth(column)
                        .is_some_and(|c| sensitive(c.name))
                    {
                        return None;
                    }
                    facts(table, column, locale, &|| control.check().is_err())
                });
                let found = found.await;
                let told = studio.update(cx, |s, cx| {
                    // Another table was chosen: this work was dropped with it.
                    let look = s.data.0.as_mut().map(|page| &mut page.look);
                    if let Some(look) = look.filter(|look| column < look.facts.len()) {
                        look.facts[column] = found;
                        look.done = column + 1;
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

    pub(super) fn close_data(&mut self) -> bool {
        let Some(page) = self.data.0.take() else {
            return false;
        };
        self.data.1 = Some(Bookmark {
            chosen: page.chosen,
            find: page.find,
            detail: page.detail,
            unused: page.unused,
            port_form: page.port_form,
            naming: page
                .naming
                .filter(name::Naming::is_new)
                .map(name::Naming::for_bookmark),
        });
        true
    }

    pub(super) fn data_needs_reveal(&self, window: &Window) -> bool {
        self.data_open() && !self.show_panel(Panel::Actions, window)
    }

    /// Data in the left panel, with the keyboard in it.
    pub(super) fn bring_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.editable().is_none() || self.blocked(cx) {
            return;
        }
        if self.data_open() {
            self.bring_left(window);
            self.data_takes_keys(window, cx);
            cx.notify();
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let mut bookmark = self.data.1.take();
        let first_visit = bookmark.is_none();
        let filter = bookmark
            .as_ref()
            .map_or("", |b| b.find.read(cx).value())
            .to_owned();
        let (find, watch) = search(self.theme(), self.locale, &filter, cx);
        let stop = || cx.focus_handle().tab_stop(true);
        self.data.0 = Some(Box::new(Page {
            eligible: Default::default(),
            use_menu: false,
            use_focus: stop(),
            dragged: None,
            visible: Default::default(),
            long_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(70.)),
            pin,
            run: None,
            locale: self.locale,
            items: Vec::new(),
            structure: Structure::default(),
            folds: HashMap::new(),
            chosen: bookmark.as_ref().and_then(|b| b.chosen.clone()),
            _find: watch,
            find,
            kept: false,
            look: Look::none(Vec::new()),
            columns: Vec::new(),
            column: None,
            every_column: false,
            detail: bookmark.as_ref().is_some_and(|b| b.detail),
            unused: bookmark.as_ref().is_some_and(|b| b.unused),
            unused_head: stop(),
            new: stop(),
            manage: stop(),
            overview: stop(),
            add_ports: [stop(), stop()],
            delete_port: stop(),
            port_form: bookmark.as_mut().and_then(|b| b.port_form.take()),
            see_rows: stop(),
            more_columns: stop(),
            column_at: Rc::default(),
            rename: stop(),
            scroll: ScrollHandle::new(),
            naming: bookmark.and_then(|b| b.naming),
            saved: None,
            lit: false,
            hovered: None,
        }));
        self.bring_left(window);
        self.fill_data(window, cx);
        if first_visit
            && let Some(step) = self
                .document
                .editable()
                .and_then(|draft| draft.selected.clone())
        {
            self.follow_step(&step, window, cx);
        }
        self.data_takes_keys(window, cx);
        cx.notify();
    }

    /// The page with this table or value chosen, where a field of a step leads.
    pub(super) fn open_data_of(&mut self, id: &Id, window: &mut Window, cx: &mut Context<Self>) {
        if !self.data_open() {
            self.bring_data(window, cx);
        } else {
            self.bring_left(window);
        }
        self.choose_data(id, window, cx);
        self.show_detail(true, window, cx);
    }

    // Rebuild focus handles before selecting the committed ID. A search
    // from before creation must not hide the new row.
    pub(super) fn reveal_created_data(
        &mut self,
        id: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.data_open() {
            return;
        }
        let cleared = search(self.theme(), self.locale, "", cx);
        if let Some(page) = &mut self.data.0 {
            (page.find, page._find) = cleared;
            page.detail = false;
        }
        self.fill_data(window, cx);
        self.choose_data(id, window, cx);
        self.focus_saved_field(window, cx);
    }

    /// Follow the workflow and its last run while the page is open.
    pub(super) fn refresh_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.data.0 else {
            return;
        };
        if let Some(form) = &mut page.port_form {
            form.remember_focus(window, cx);
        }
        if self.document.editable().is_none() {
            self.close_data();
            return;
        }
        if page.locale != self.locale {
            let text = page.find.read(cx).value().to_owned();
            let typing = page.find.focus_handle(cx).is_focused(window);
            let (find, watch) = search(self.theme(), self.locale, &text, cx);
            if typing {
                window.focus(&find.focus_handle(cx), cx);
            }
            if let Some(page) = &mut self.data.0 {
                (page.find, page._find, page.locale) = (find, watch, self.locale);
            }
            self.fill_data(window, cx);
        }
        let Some(page) = &self.data.0 else {
            return;
        };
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
        let report = self.last_run().map(|(r, _)| r);
        let (Some(draft), Some(pin), Some(page)) =
            (self.document.editable(), pin, self.data.0.as_mut())
        else {
            return;
        };
        let mut old: HashMap<Id, FocusHandle> = page.items.drain(..).collect();
        page.visible.get_mut().take();
        page.use_menu = false;
        page.structure = Structure::new(draft, report.as_deref(), self.locale);
        let items = page.structure.order.iter().map(|&(_, i)| {
            let variable = &draft.document().variables()[i];
            let focus = old.remove(&variable.id);
            let focus = focus.unwrap_or_else(|| cx.focus_handle().tab_stop(true));
            (variable.id.clone(), focus)
        });
        page.eligible.get_mut().take();
        page.items = items.collect();
        (page.pin, page.run) = (pin, run);
        let there = |id: &Id| page.items.iter().any(|(item, _)| item == id);
        if page.chosen.as_ref().is_some_and(|id| !there(id)) {
            page.chosen = None;
            page.detail = false;
        }
        // The last table of a run is what most people come for.
        if page.chosen.is_none() {
            let visible = found(draft, page, cx);
            page.chosen = self
                .results
                .as_ref()
                .and_then(|results| results.last_table())
                .filter(|id| visible.iter().any(|(_, variable)| &variable.id == id))
                .or_else(|| visible.first().map(|(_, variable)| variable.id.clone()));
            // Nothing else is there to look at.
            page.unused |= visible
                .first()
                .is_some_and(|(part, _)| *part == Part::Unused);
        } else if page.detail {
            // What the user reads stays open when no step works with it now.
            let chosen = page.chosen.as_ref();
            page.unused |= { listed(draft).into_iter() }
                .any(|(part, one)| part == Part::Unused && Some(&one.id) == chosen);
        }
        self.open_data_item(window, cx);
    }

    /// What the chosen one holds, from the last run.
    fn open_data_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.data.0.as_ref().and_then(|page| page.chosen.clone());
        let Some(chosen) = chosen else {
            if let Some(page) = &mut self.data.0 {
                page.saved = None;
            }
            return;
        };
        let (cells, whole) = match self
            .kept_table(&chosen)
            .filter(|_| !self.hidden_data(&chosen))
        {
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
        let kept = cells.is_some();
        let columns = names
            .iter()
            .take(COLUMNS)
            .map(|_| cx.focus_handle().tab_stop(true))
            .collect();
        let look = match whole {
            Some((report, at)) => Look::of(report, at, names, self.locale, cx),
            None => Look::none(names),
        };
        if let Some(page) = &mut self.data.0 {
            (page.kept, page.look, page.columns, page.column) = (kept, look, columns, None);
        }
        self.open_saved_field(window, cx);
    }

    pub(super) fn data_takes_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.data.0 else { return };
        if let Some(form) = &page.port_form {
            form.focus(window, cx);
            return;
        }
        if let Some(naming) = page.naming.as_ref().filter(|naming| naming.is_new()) {
            window.focus(&naming.focus_handle(cx), cx);
            return;
        }
        if let Some(field) = page.saved.as_ref().filter(|field| field.is_refused()) {
            window.focus(&field.first(cx), cx);
            return;
        }
        let draft = self.document.editable();
        let there = draft.map(|draft| page.rows_in_sight(draft, cx));
        let there = there.unwrap_or_default();
        let chosen = { there.iter() }.find(|(_, one)| Some(&one.id) == page.chosen.as_ref());
        match chosen.or(there.first()).map(|(_, one)| one.id.clone()) {
            Some(id) => self.focus_data_item(&id, window, cx),
            None if !page.find.read(cx).value().trim().is_empty() => {
                window.focus(&page.find.focus_handle(cx), cx);
            }
            None => window.focus(&page.new, cx),
        }
    }

    fn focus_data_item(&self, id: &Id, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(page), Some(draft)) = (&self.data.0, self.document.editable()) else {
            return;
        };
        if let Some((_, focus)) = page.items.iter().find(|(item, _)| item == id) {
            window.focus(focus, cx);
        }
        let there = page.rows_in_sight(draft, cx);
        if let Some(at) = there.iter().position(|(_, one)| one.id == *id) {
            let row = data_list_row(&there, at);
            if page.long_list.item_count() > row {
                if page.long_list.bounds_for_item(row).is_none() {
                    page.long_list.scroll_to(gpui::ListOffset {
                        item_ix: row,
                        offset_in_item: px(0.),
                    });
                } else {
                    page.long_list.scroll_to_reveal_item(row);
                }
            }
            page.scroll.scroll_to_item(row);
        }
    }

    /// The step gives this one, or works with it.
    pub(super) fn data_follows(&mut self, step: &Id, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(page), Some(draft)) = (&self.data.0, self.document.editable()) else {
            return;
        };
        if !page.find.read(cx).value().is_empty() || page.naming.is_some() {
            return;
        }
        let uses = uses(draft.document());
        let of = |node: &&Node| node.id() == step;
        let listed = || page.items.iter().map(|(id, _)| id);
        let gives = listed().find(|id| uses.get(id).is_some_and(|u| u.writers.iter().any(of)));
        let reads = || listed().find(|id| uses.get(id).is_some_and(|u| u.readers.iter().any(of)));
        let Some(id) = gives.or_else(reads).cloned() else {
            return;
        };
        if let Some(page) = &mut self.data.0 {
            page.lit = false;
        }
        self.show_data(&id, window, cx);
    }

    /// Undo and the like keep the keyboard on this page.
    pub(super) fn focus_open_data(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let here = self.data_has_keys(window, cx);
        if here {
            self.data_takes_keys(window, cx);
        }
        here
    }

    pub(super) fn choose_data(&mut self, id: &Id, window: &mut Window, cx: &mut Context<Self>) {
        // What was asked for is never behind a closed heading.
        if let (Some(page), Some(draft)) = (&mut self.data.0, self.document.editable()) {
            if let Some(parent) = page.structure.parents.get(id) {
                page.visible.get_mut().take();
                page.folds
                    .insert(parent.clone(), (draft.selected.clone(), true));
            }
            page.unused |= { listed(draft).into_iter() }
                .any(|(part, one)| part == Part::Unused && one.id == *id);
        }
        self.focus_data_item(id, window, cx);
        self.sheet.follow[lower_panel::Tab::Data as usize] = false;
        if let Some(page) = &mut self.data.0 {
            page.use_menu = false;
            page.lit = true;
        }
        self.show_data(id, window, cx);
    }

    fn show_data(&mut self, id: &Id, window: &mut Window, cx: &mut Context<Self>) {
        let other = |page: &&mut Box<Page>| page.chosen.as_ref() != Some(id);
        if self.data.0.as_mut().filter(other).is_some() && self.saved_value_holds(window, cx) {
            return;
        }
        let Some(page) = &mut self.data.0 else { return };
        if page.chosen.as_ref() != Some(id) {
            page.chosen = Some(id.clone());
            page.every_column = false;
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
        page.column_at.set(None);
        if column.is_some() {
            // It is measured with what opens below it.
            cx.on_next_frame(window, |_, window, cx| {
                cx.on_next_frame(window, |s, w, cx| s.reveal_column(3, w, cx));
                cx.notify();
            });
        }
        cx.notify();
    }

    /// The keyboard scrolls to it too, so its place is looked at once more
    /// after each step.
    fn reveal_column(&self, again: u8, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.data.0 else { return };
        let Some(at) = page.column_at.take() else {
            return;
        };
        let virtualized = page.long_list.item_count() > 0;
        let seen = if virtualized {
            page.long_list.viewport_bounds()
        } else {
            page.scroll.bounds()
        };
        let offset = page.scroll.offset();
        let over = at.bottom() - seen.bottom();
        // Its name comes before what is said about it.
        let up = over.min(at.top() - seen.top());
        if up > px(0.) || at.top() < seen.top() {
            if virtualized {
                page.long_list.scroll_by(up);
            } else {
                page.scroll.set_offset(point(offset.x, offset.y - up));
            }
        }
        if again > 0 {
            cx.on_next_frame(window, move |s, w, cx| s.reveal_column(again - 1, w, cx));
            cx.notify();
        }
    }

    /// What there is to know about the chosen one, below its name.
    fn show_detail(&mut self, detail: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A link or a refused edit can request a specific detail while
        // the search hides that row. Keep a matching search intact.
        if detail
            && let (Some(page), Some(draft)) = (&self.data.0, self.document.editable())
            && let Some(chosen) = &page.chosen
            && !page.find.read(cx).value().is_empty()
            && !found(draft, page, cx)
                .iter()
                .any(|(_, row)| row.id == *chosen)
        {
            let cleared = search(self.theme(), self.locale, "", cx);
            if let Some(page) = &mut self.data.0 {
                (page.find, page._find) = cleared;
            }
        }
        if let Some(page) = &mut self.data.0 {
            page.detail = detail;
            self.data_takes_keys(window, cx);
            cx.notify();
        }
    }

    /// Escape goes back one level inside Data. False when it has none left.
    pub(super) fn dismiss_data(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(page) = &self.data.0 else {
            return false;
        };
        if page.find.read(cx).is_composing() {
            return true;
        }
        if page.port_form.is_some() {
            self.cancel_add_port(window, cx);
        } else if page.naming.is_some() {
            self.leave_data_name(window, cx);
        } else if page.column.is_some() {
            self.choose_column(None, window, cx);
        } else if page.detail {
            self.show_detail(false, window, cx);
        } else {
            return false;
        }
        true
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "data_page_test.rs"]
mod tests;

fn sensitive(name: &str) -> bool {
    private_values::is_secret(name)
}

fn hidden(locale: Locale) -> String {
    view::say(locale, "Hidden", "Đã ẩn").to_owned()
}

fn safe_excerpt(text: &str, locale: Locale) -> String {
    run_results::excerpt(&private_values::safe_json_text(text, 512, locale), false)
}

fn preview_text(text: &str, locale: Locale) -> String {
    results::shown_text(&Value::Text(safe_excerpt(text, locale)), locale)
}

fn preview_value(name: &str, value: &Value, locale: Locale) -> String {
    if sensitive(name) {
        return hidden(locale);
    }
    match value {
        Value::Json(json) => private_values::safe_json(json.as_value(), 512, locale),
        Value::Text(text) => preview_text(text, locale),
        Value::FilePath(text) | Value::FolderPath(text) => safe_excerpt(text, locale),
        Value::ListText(items) => format!(
            "{} {}",
            locale.quantity(items.len()),
            view::say(locale, "items", "mục")
        ),
        Value::Record(_) => view::say(locale, "Record", "Bản ghi").into(),
        _ => results::shown_text(value, locale),
    }
}

#[derive(PartialEq, Eq)]
enum DataRun {
    Current,
    Changed,
    Incomplete,
    Unknown,
}
impl Studio {
    fn data_run(&self) -> DataRun {
        if self.run_left.is_some() && self.run_left == self.run_ended() {
            DataRun::Unknown
        } else if self.last_run_is_old() {
            DataRun::Changed
        } else if self
            .last_run()
            .is_some_and(|(r, _)| r.terminal != Terminal::Succeeded)
        {
            DataRun::Incomplete
        } else {
            DataRun::Current
        }
    }
    fn data_kind(&self, variable: &Variable) -> Scalar {
        if self
            .data
            .0
            .as_ref()
            .is_some_and(|p| p.structure.loops.contains_key(&variable.id))
        {
            Scalar::Record
        } else {
            variable.ty
        }
    }

    fn hidden_data(&self, id: &Id) -> bool {
        if self.data.0.as_ref().is_some_and(|page| {
            page.structure
                .parents
                .get(id)
                .and_then(|parent| page.structure.loops.get(parent))
                .is_some_and(|row| row.masked.contains(id))
        }) {
            return true;
        }
        self.document
            .editable()
            .and_then(|d| d.document().variables().iter().find(|v| v.id == *id))
            .is_none_or(|v| sensitive(&v.name))
    }
}
