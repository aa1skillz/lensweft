//! Home: the workflows opened last, and the ways to begin. The open workflow
//! stays as it is behind it, so that going Home closes nothing and asks nothing.
use super::*;
use crate::catalog::fold_search;
use crate::run_log::body_of;
use onboarding::Example;
use preferences::RecentEdit;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[path = "home_flows.rs"]
mod flows;
#[path = "home_known.rs"]
mod known;
#[path = "home_sample.rs"]
mod sample;
#[path = "home_sketch.rs"]
pub(super) mod sketch;
#[path = "home_view.rs"]
mod view;
#[path = "home_zoom.rs"]
pub(super) mod zoom;

pub(super) use zoom::Zoom;

gpui::actions!(home, [Left, Right, RunHere]);

/// How long the cards wait for the list of runs, which says which of them
/// stand first. Nothing changes its place after that.
const PATIENCE: Duration = Duration::from_millis(200);

/// The examples that run to their end in this version, everyday ones first.
const STARTS: [Example; 6] = [
    Example::CleanCode,
    Example::DueDate,
    Example::EachItem,
    Example::Review,
    Example::Bill,
    Example::ReadJson,
];

/// The name of a template and one line about what comes out of it.
fn start_text(start: Example, locale: Locale) -> (&'static str, &'static str) {
    let title = match start {
        Example::Review => locale.label(Msg::Source(
            "Check for an attachment (demo)",
            "Mô phỏng kiểm tra tệp đính kèm",
        )),
        _ => start.title(locale),
    };
    (title, start.description(locale))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Workflows,
    Templates,
}

/// What is in the bar and leads to another page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Workflows,
    Templates,
    Settings,
    Help,
}

impl Place {
    const COUNT: usize = Self::Help as usize + 1;
}

/// One row of Recent.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Row {
    /// The workflow that waits behind Home.
    Open,
    File(PathBuf),
}

/// What a look at the file told, without opening the workflow.
#[derive(Clone, Default)]
pub(super) struct Fact {
    seen: Seen,
    /// The steps with those inside them, in the order of their numbers.
    steps: Vec<Id>,
    sketch: Arc<sketch::Sketch>,
    state: State,
    edited: Option<u64>,
    stamp: Option<Stamp>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: SystemTime,
    locale: Locale,
}

/// Which workflow a card shows, and which version of it.
#[derive(Clone, Default, PartialEq, Eq)]
struct Seen {
    /// The ID in the file. Another workflow can lie in its place now.
    flow: Option<Id>,
    /// What it does, as the list of runs keeps it of what ran.
    body: Option<u64>,
}

/// What a press on a card asks for, with what the card showed.
#[derive(Clone)]
enum Act {
    Look,
    Run(Seen),
    Step(Seen, Id),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// Not looked at yet, or fine.
    #[default]
    Fine,
    /// It opens, but only to look at.
    ReadOnly,
    /// It is there and does not open.
    Broken,
    Missing,
}

/// A card that can be chosen with the arrows, and its buttons.
struct Stop {
    row: FocusHandle,
    act: FocusHandle,
    other: FocusHandle,
}

impl Stop {
    fn new(cx: &App) -> Self {
        Self {
            row: cx.focus_handle(),
            act: cx.focus_handle(),
            other: cx.focus_handle(),
        }
    }

    fn holds(&self, window: &Window) -> bool {
        [&self.row, &self.act, &self.other]
            .into_iter()
            .any(|focus| focus.is_focused(window))
    }
}

type Spots = Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>;

pub(super) struct Home {
    page: Page,
    search: ActionSearch,
    focus: FocusHandle,
    /// Where the keyboard was in the workflow.
    back: FocusHandle,
    places: [FocusHandle; Place::COUNT],
    /// The keyboard belongs to a workflow and not to its place, which can still
    /// change while Home is read.
    stops: RefCell<HashMap<Row, Rc<Stop>>>,
    starts: [FocusHandle; STARTS.len()],
    firsts: [FocusHandle; flows::FIRSTS.len()],
    /// The entry of each list that Tab reaches.
    at_row: Option<Row>,
    at_start: usize,
    at_first: usize,
    hovered: Option<usize>,
    facts: HashMap<PathBuf, Fact>,
    /// The same of the workflow that waits behind Home.
    open: Option<Fact>,
    /// What stopped in its last run, and stands first. None until that is
    /// known.
    troubles: Option<Vec<Row>>,
    /// How many of them there is room for.
    shown: Cell<usize>,
    /// Where the cards and the ways to begin were drawn.
    cards: Spots,
    ways: Spots,
    pictures: Rc<RefCell<HashMap<usize, zoom::Steps>>>,
    /// Where the card of the open workflow is.
    open_card: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The steps of the sample, for the first day.
    sample: Option<sketch::Sketch>,
    /// The language of the steps that were looked at.
    locale: Locale,
    /// Why the last file did not open.
    problem: Option<SharedString>,
    /// The messages up to here belong to the workflow and show there.
    told: u64,
    /// What the first steps of each template look like.
    drawings: [Vec<(Icon, crate::style::Family)>; STARTS.len()],
    on_shelf: Cell<bool>,
    shelf_scroll: gpui::ScrollHandle,
    lines: RefCell<Vec<f32>>,
    scroll: gpui::ScrollHandle,
    /// The look at the files that still counts.
    look: Rc<()>,
    /// Dropping a round frees its waiters. Reads in the OS retain their slots.
    reads: Vec<gpui::Task<()>>,
    looking: usize,
}

impl Home {
    fn new(
        back: FocusHandle,
        rows: usize,
        compare: &FocusHandle,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Self {
        Self {
            page: Page::Workflows,
            search: ActionSearch::new(window, cx),
            focus: cx.focus_handle(),
            back,
            places: std::array::from_fn(|_| cx.focus_handle()),
            stops: RefCell::default(),
            starts: std::array::from_fn(|_| cx.focus_handle()),
            // The way to compare has the keyboard again after its question.
            firsts: std::array::from_fn(|at| match flows::FIRSTS[at].1 {
                flows::COMPARE => compare.clone(),
                _ => cx.focus_handle(),
            }),
            at_row: None,
            at_start: 0,
            at_first: 0,
            hovered: None,
            facts: HashMap::new(),
            open: None,
            troubles: None,
            shown: Cell::new(rows),
            cards: Spots::default(),
            ways: Spots::default(),
            pictures: Rc::default(),
            open_card: Rc::default(),
            sample: None,
            locale,
            problem: None,
            told: 0,
            drawings: STARTS.map(|start| {
                start.draft().map_or_else(
                    |_| Vec::new(),
                    |draft| {
                        let steps = draft.editor().document().body().iter().take(3);
                        steps
                            .map(|node| (node_icon(node), node_family(node)))
                            .collect()
                    },
                )
            }),
            on_shelf: Cell::new(false),
            shelf_scroll: gpui::ScrollHandle::new(),
            lines: RefCell::default(),
            scroll: gpui::ScrollHandle::new(),
            look: Rc::new(()),
            reads: Vec::new(),
            looking: 0,
        }
    }

    fn stop(&self, row: &Row, cx: &App) -> Rc<Stop> {
        let mut stops = self.stops.borrow_mut();
        let stop = stops
            .entry(row.clone())
            .or_insert_with(|| Rc::new(Stop::new(cx)));
        stop.clone()
    }

    /// The workflow that has the keyboard.
    fn holder(&self, window: &Window) -> Option<Row> {
        let stops = self.stops.borrow();
        let held = stops.iter().find(|(_, stop)| stop.holds(window));
        held.map(|(row, _)| row.clone())
    }

    /// The place among these of the one that Tab reaches.
    fn tab_at<'a>(&self, rows: impl IntoIterator<Item = &'a Row>) -> usize {
        { rows.into_iter() }
            .position(|row| Some(row) == self.at_row.as_ref())
            .unwrap_or(0)
    }

    fn give_keys_to(&mut self, row: &Row, window: &mut Window, cx: &mut App) {
        self.at_row = Some(row.clone());
        window.focus(&self.stop(row, cx).row, cx);
    }
}

/// The name without the ending that every workflow file has.
fn shown_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy();
    name.strip_suffix(".lwflow").unwrap_or(&name).to_owned()
}

fn look_at(path: &Path, locale: Locale, before: Option<Stamp>) -> Option<Fact> {
    let file = match path.symlink_metadata() {
        Ok(file) => file,
        Err(error) => {
            return Some(Fact {
                state: if error.kind() == std::io::ErrorKind::NotFound {
                    State::Missing
                } else {
                    State::Broken
                },
                ..Fact::default()
            });
        }
    };
    let modified = file.modified().ok();
    let stamp = modified.filter(|_| file.is_file()).map(|modified| Stamp {
        size: file.len(),
        modified,
        locale,
    });
    if stamp.is_some() && stamp == before {
        return None;
    }
    let edited = modified
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|time| time.as_micros() as u64);
    Some(match Document::open(path.to_path_buf()) {
        Ok(document) => Fact {
            edited,
            stamp,
            ..told_by(&document, locale)
        },
        Err(WorkflowError::Io(error)) => {
            // A transient failure can clear while the size and time stay the same.
            Fact {
                state: if error.kind() == std::io::ErrorKind::NotFound {
                    State::Missing
                } else {
                    State::Broken
                },
                ..Fact::default()
            }
        }
        Err(_) => Fact {
            stamp,
            state: State::Broken,
            ..Fact::default()
        },
    })
}

fn seen_of(draft: &Draft) -> Seen {
    Seen {
        flow: Some(draft.document().id().clone()),
        body: { draft.portable_test_wire().ok() }.and_then(|wire| body_of(&wire)),
    }
}

fn told_by(document: &Document, locale: Locale) -> Fact {
    let Some(draft) = document.editable() else {
        return Fact {
            state: State::ReadOnly,
            ..Fact::default()
        };
    };
    Fact {
        seen: seen_of(draft),
        steps: sketch::steps_of(draft.document().body()),
        sketch: sketch::Sketch::of_draft(draft, locale).into(),
        ..Fact::default()
    }
}

impl Studio {
    /// The first screen of the program. Nothing is open behind it yet.
    pub(crate) fn start_at_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.nothing_open = true;
        self.open_home(window, cx);
    }

    /// A file given to the program opens by itself. When it cannot, Home says so.
    pub(crate) fn start_with(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_at_home(window, cx);
        self.open_from_home(path, Act::Look, window, cx);
    }

    pub(super) fn open_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Results that are read have nothing left to stop.
        if self.home.is_none() && self.can_leave_run() {
            self.leave_run(window, cx);
        }
        // Data keeps what was typed there, so it is closed on its own first.
        if self.home.is_some()
            || self.variables.is_some()
            || !self.leave_inline(window, cx)
            || self.blocked(cx)
        {
            return;
        }
        self.cancel_navigation();
        self.cancel_resize();
        cx.stop_active_drag(window);
        let back = window.focused(cx).unwrap_or_else(|| self.focus.clone());
        let rows = workflow_manager::RECENT_LIMIT + 1;
        let mut home = Home::new(
            back,
            rows,
            &self.compare_files_focus,
            self.locale,
            window,
            cx,
        );
        home.facts = std::mem::take(&mut self.home_facts);
        home.told = self.notice_epoch;
        window.focus(&home.focus, cx);
        let card = (!self.nothing_open).then(|| home.open_card.clone());
        self.home = Some(home);
        self.look_for_earlier_runs(cx);
        self.look_at_recents(window, cx);
        self.settle_order(cx);
        if let Some(card) = card {
            self.zoom_back(card, cx);
        }
        cx.notify();
    }

    /// What stopped stands first. The list of runs and the files say together
    /// which these are. Neither is waited for much longer than it takes to read
    /// it, and what comes later changes no place.
    fn settle_order(&mut self, cx: &mut Context<Self>) {
        fn listed(studio: &Studio) -> bool {
            studio.run_log.as_ref().is_none_or(|log| log.was_read())
        }
        fn settle(studio: &mut Studio) {
            let troubles = studio.home_troubles();
            if let Some(home) = &mut studio.home {
                home.troubles = Some(troubles);
            }
        }
        if listed(self) {
            settle(self);
        }
        let Some(look) = self.home.as_ref().map(|home| home.cards.clone()) else {
            return;
        };
        cx.spawn(async move |studio, cx| {
            let mut left = PATIENCE;
            loop {
                let step = Duration::from_millis(10);
                cx.background_executor().timer(step).await;
                left = left.saturating_sub(step);
                let done = studio.update(cx, |studio, cx| {
                    let here = |home: &Home| Rc::ptr_eq(&home.cards, &look);
                    if !studio.home.as_ref().is_some_and(here) {
                        return true;
                    }
                    let looked = studio.home.as_ref().is_some_and(|home| home.looking == 0);
                    if !(listed(studio) && looked || left.is_zero()) {
                        return false;
                    }
                    settle(studio);
                    cx.notify();
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Back to the open workflow, with everything as it was.
    pub(super) fn leave_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nothing_open {
            return;
        }
        let card = self.card_of(&Row::Open, cx);
        if let Some(home) = self.take_home() {
            self.zoom_from(card, cx);
            window.focus(&home.back, cx);
            cx.notify();
        }
    }

    pub(super) fn take_home(&mut self) -> Option<Home> {
        let mut home = self.home.take()?;
        self.home_facts = std::mem::take(&mut home.facts);
        Some(home)
    }

    /// The files are looked at in the background, each on its own: one on a
    /// slow drive keeps no other row waiting.
    pub(super) fn look_at_recents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = Rc::new(());
        let locale = self.locale;
        let open = (!self.nothing_open).then(|| told_by(&self.document, locale));
        let Some(home) = &mut self.home else { return };
        home.look = look.clone();
        home.reads.clear();
        home.looking = self.recent_workflows.len();
        home.facts
            .retain(|path, _| self.recent_workflows.contains(path));
        home.locale = locale;
        home.open = open;
        // The first day alone shows the sample.
        home.sample = (self.nothing_open && self.recent_workflows.is_empty())
            .then(|| sample::Sample::of(locale).draft("/orders.csv"))
            .flatten()
            .map(|draft| sketch::Sketch::of_draft(&draft, locale));
        let mut reads = Vec::with_capacity(self.recent_workflows.len());
        for path in &self.recent_workflows {
            let (path, look) = (path.clone(), look.clone());
            let before = self
                .home
                .as_ref()
                .and_then(|home| home.facts.get(&path))
                .and_then(|fact| fact.stamp);
            let seen =
                self.read_recent(cx, path.clone(), move |file| look_at(&file, locale, before));
            reads.push(cx.spawn_in(window, async move |studio, cx| {
                let fact = seen.await.flatten().flatten();
                studio
                    .update_in(cx, |studio, window, cx| {
                        let Some(home) = studio
                            .home
                            .as_mut()
                            .filter(|home| Rc::ptr_eq(&home.look, &look))
                        else {
                            return;
                        };
                        home.looking -= 1;
                        if let Some(fact) = fact
                            && studio.recent_workflows.contains(&path)
                        {
                            if let Some(stop) = home.stops.borrow().get(&Row::File(path.clone()))
                                && let Some(held) = [&stop.act, &stop.other]
                                    .into_iter()
                                    .find(|focus| focus.is_focused(window))
                            {
                                // A refreshed card can lose a button. Keep its
                                // keyboard position on the same card.
                                let (row, held) = (stop.row.clone(), held.clone());
                                window.on_next_frame(move |window, _| {
                                    window.on_next_frame(move |window, cx| {
                                        if held.is_focused(window)
                                            && !held.is_rendered(window)
                                            && row.is_rendered(window)
                                        {
                                            window.focus(&row, cx);
                                        }
                                    });
                                });
                            }
                            let mut fact = fact;
                            if fact.state == State::Missing
                                && let Some(old) = home.facts.get(&path)
                            {
                                // Keep only the drawing. Never carry run eligibility across a missing file.
                                fact.sketch = old.sketch.clone();
                            }
                            home.facts.insert(path, fact);
                            cx.notify();
                        }
                    })
                    .ok();
            }));
        }
        if let Some(home) = &mut self.home {
            home.reads = reads;
        }
    }

    fn home_query(&self, cx: &App) -> String {
        self.home
            .as_ref()
            .map(|home| fold_search(home.search.value(cx).trim()))
            .unwrap_or_default()
    }

    fn row_name(&self, row: &Row) -> String {
        match row {
            Row::Open => self.bar_title(),
            Row::File(path) => shown_name(path),
        }
    }

    /// What stopped, then the open workflow and the others, newest first. All
    /// that fit, and with words in the search all that have them.
    fn home_rows(&self, query: &str) -> Vec<Row> {
        let home = self.home.as_ref();
        if home.is_some_and(|h| h.on_shelf.get()) {
            return self.home_order(query);
        }
        let first = home.and_then(|home| home.troubles.as_deref());
        let mut rows = self.home_order(query);
        let places = first.unwrap_or_default();
        rows.sort_by_key(|row| {
            let place = places.iter().position(|first| first == row);
            place.unwrap_or(places.len())
        });
        if query.is_empty() {
            rows.truncate(home.map_or(0, |home| home.shown.get()));
        }
        rows
    }

    /// The open workflow first, then the others, newest first.
    fn home_order(&self, query: &str) -> Vec<Row> {
        let current = self.document.path().filter(|_| !self.nothing_open);
        (!self.nothing_open)
            .then_some(Row::Open)
            .into_iter()
            .chain(
                self.recent_workflows
                    .iter()
                    .filter(|path| Some(path.as_path()) != current)
                    .cloned()
                    .map(Row::File),
            )
            .filter(|row| query.is_empty() || fold_search(&self.row_name(row)).contains(query))
            .collect()
    }

    fn home_starts(&self, query: &str) -> Vec<Example> {
        let words = |start: Example| {
            let (name, line) = start_text(start, self.locale);
            fold_search(&format!("{name} {line}"))
        };
        STARTS
            .iter()
            .copied()
            .filter(|start| query.is_empty() || words(*start).contains(query))
            .collect()
    }

    fn choose_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        let Some(home) = &mut self.home else { return };
        let page = match place {
            Place::Workflows => Page::Workflows,
            Place::Templates => Page::Templates,
            Place::Settings => {
                let back = home.places[2].clone();
                return self.open_settings_for(back, window, cx);
            }
            Place::Help => return self.open_resources(window, cx),
        };
        if home.page != page {
            home.page = page;
            // The button that led here is gone, and the keyboard goes to the
            // one that leads back.
            let back = match page {
                Page::Workflows => Place::Templates,
                Page::Templates => Place::Workflows,
            };
            window.focus(&home.places[back as usize], cx);
            home.at_start = 0;
            home.scroll.set_offset(Point::default());
            cx.notify();
        }
    }

    fn choose_row(&mut self, row: Row, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        match row {
            Row::Open => {
                if self.blocked(cx) {
                    return;
                }
                self.leave_home(window, cx);
                match act {
                    Act::Look => {}
                    Act::Run(_) => self.run_in_memory(None, window, cx),
                    Act::Step(_, step) => self.go_to_step(step, window, cx),
                }
            }
            Row::File(path) => self.open_from_home(path, act, window, cx),
        }
    }

    /// Unsaved work is asked about as it is for Open. Home stays until another
    /// workflow really is open. What the card said is then checked on the file
    /// that was opened: what runs is what was seen.
    fn open_from_home(
        &mut self,
        path: PathBuf,
        act: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = shown_name(&path);
        let then = move |studio: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let Some(draft) = studio.document.editable() else {
                return;
            };
            let same = |seen: &Seen| *seen == seen_of(draft);
            // An equal ID in another workflow is another step.
            let own = |seen: &Seen| seen.flow.as_ref() == Some(draft.document().id());
            let has = |step: &Id| sketch::steps_of(draft.document().body()).contains(step);
            let vi = studio.locale == Locale::Vi;
            let said = match &act {
                Act::Run(seen) if !same(seen) => Some(match vi {
                    true => format!("{name} đã đổi sau khi Trang chủ hiện ra, nên chưa chạy."),
                    false => format!("{name} changed after Home showed it, so it did not run."),
                }),
                Act::Step(seen, _) if !own(seen) => Some(match vi {
                    true => format!("{name} không còn là quy trình mà Trang chủ đã hiện."),
                    false => format!("{name} is not the workflow that Home showed any more."),
                }),
                Act::Step(seen, step) if !same(seen) => Some(match (has(step), vi) {
                    (true, true) => format!("{name} đã đổi sau khi Trang chủ hiện ra."),
                    (true, false) => format!("{name} changed after Home showed it."),
                    (false, true) => {
                        format!("{name} đã đổi sau khi Trang chủ hiện ra. Bước đó không còn nữa.")
                    }
                    (false, false) => format!(
                        "{name} changed after Home showed it. That step is not there any more."
                    ),
                }),
                _ => None,
            };
            let goes = match &act {
                Act::Look => false,
                Act::Run(_) => said.is_none(),
                Act::Step(seen, step) => own(seen) && has(step),
            };
            if let Some(said) = said {
                studio.set_status(said, false);
            }
            match act {
                Act::Run(_) if goes => studio.run_in_memory(None, window, cx),
                Act::Step(_, step) if goes => studio.go_to_step(step, window, cx),
                _ => {}
            }
        };
        self.open_and(path, then, window, cx);
    }

    fn open_and(
        &mut self,
        path: PathBuf,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        self.forget_home_problem();
        let card = self.card_of(&Row::File(path.clone()), cx);
        self.before_replacing(window, cx, move |studio, window, cx| {
            // Home may be left by now, with the old workflow still in front.
            studio.load_from_home(path, None, window, cx, move |studio, window, cx| {
                studio.zoom_from(card, cx);
                then(studio, window, cx);
            });
        });
    }

    /// Where the card of this row is, and the steps on it.
    fn card_of(&self, row: &Row, cx: &App) -> Option<(Bounds<Pixels>, Option<zoom::Steps>)> {
        let home = self.home.as_ref()?;
        let rows = self.home_rows(&self.home_query(cx));
        let at = rows.iter().position(|other| other == row)?;
        let card = *home.cards.borrow().get(at)?;
        Some((card?, home.pictures.borrow().get(&at).cloned()))
    }

    /// The workflow that has the keyboard, run from here.
    fn run_focused_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.home_rows(&self.home_query(cx));
        let Some(home) = &self.home else { return };
        let held = home.holder(window).filter(|row| rows.contains(row));
        let Some(row) = held else { return };
        let known = self.known(home, vec![row.clone()]).remove(0);
        if known.can_run() {
            self.choose_row(row, Act::Run(known.seen), window, cx);
        }
    }

    fn load_from_home(
        &mut self,
        path: PathBuf,
        moved_from: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
        opened: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.load_recent_or_file(
            path,
            moved_from,
            window,
            cx,
            move |studio, outcome, window, cx| {
                match outcome {
                    ui_disk::Outcome::Opened => opened(studio, window, cx),
                    ui_disk::Outcome::Failed => {
                        // Home tells it in its own place, once.
                        let problem = studio.status_text();
                        studio.set_status("", false);
                        if let Some(home) = &mut studio.home {
                            home.problem = Some(problem);
                            home.scroll.set_offset(Point::default());
                        }
                        studio.look_at_recents(window, cx);
                        cx.notify();
                    }
                    _ => {}
                }
            },
        );
    }

    /// What went wrong the last time says nothing about the next try.
    fn forget_home_problem(&mut self) {
        if let Some(home) = &mut self.home {
            home.problem = None;
            home.told = self.notice_epoch;
        }
    }

    fn open_file_from_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_from_home(None, window, cx);
    }

    /// The system's own window for a file: any workflow, or the new place of
    /// one that moved, which then takes the row of the old one.
    fn choose_from_home(
        &mut self,
        moved_from: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        self.forget_home_problem();
        self.choose_workflow_file(window, cx, move |studio, chosen, window, cx| match chosen {
            Ok(Some(path)) => studio.before_replacing(window, cx, move |studio, window, cx| {
                studio.load_from_home(path, moved_from, window, cx, |_, _, _| {});
            }),
            Ok(None) => {}
            Err(error) => {
                let problem = studio.locale.format(Pattern::OpenDialogFailed { error });
                if let Some(home) = &mut studio.home {
                    home.problem = Some(problem.into());
                }
            }
        });
    }

    fn forget_from_home(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.home_query(cx);
        let gone = Row::File(path.clone());
        let before = self.home_rows(&query);
        let at = before.iter().position(|row| *row == gone);
        self.change_recents(RecentEdit::Forget(std::slice::from_ref(&path)), cx);
        let rows = self.home_rows(&query);
        if let Some(home) = &mut self.home {
            home.facts.remove(&path);
            home.stops.borrow_mut().remove(&gone);
            home.hovered = None;
            match rows.get(at.unwrap_or(0)).or(rows.last()) {
                Some(next) => home.give_keys_to(next, window, cx),
                None => window.focus(&home.focus, cx),
            }
        }
        cx.notify();
    }

    fn focus_home_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none()
            && let Some(home) = &self.home
        {
            window.focus(&home.search.focus_handle(cx), cx);
        }
    }

    /// Escape: out of a dialog, out of the search, back to the workflow.
    fn dismiss_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.close_settings(false, window, cx);
            return;
        }
        let Some(home) = self.home.as_ref().filter(|_| !self.file_busy) else {
            return;
        };
        if home.search.is_composing(cx) {
            return;
        }
        let words = home.search.value(cx).to_owned();
        if !words.is_empty() {
            home.search.replace_if_current(&words, "", window, cx);
            // The row that had the keyboard may be gone with the words.
            window.focus(&home.search.focus_handle(cx), cx);
            cx.notify();
            return;
        }
        self.leave_home(window, cx);
    }

    /// What went wrong on Home: a file that did not open, or a save that the
    /// question about unsaved changes led to.
    fn home_trouble(&self, home: &Home) -> Option<SharedString> {
        let since = self.error && self.notice_epoch > home.told;
        home.problem
            .clone()
            .or_else(|| since.then(|| self.status_text()))
            .filter(|text| !text.is_empty())
    }

    /// Enter in the search opens what it found when that is one thing.
    fn open_found(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.home_query(cx);
        let Some(home) = self.home.as_ref().filter(|_| !self.blocked(cx)) else {
            return;
        };
        if home.on_shelf.get()
            && !home.search.is_composing(cx)
            && let Some(row) = home.holder(window)
        {
            self.choose_row(row, Act::Look, window, cx);
            return;
        }
        if home.search.is_composing(cx) || query.is_empty() {
            return;
        }
        let (rows, starts) = (self.home_rows(&query), self.home_starts(&query));
        match (rows.as_slice(), starts.as_slice()) {
            ([row], []) => self.choose_row(row.clone(), Act::Look, window, cx),
            ([], [start]) => self.start_example(*start, window, cx),
            _ => self.move_in_home(Way::Down, window, cx),
        }
    }

    /// The keyboard has a place on Home too when the focused part goes away.
    pub(super) fn home_focus(&self) -> Option<&FocusHandle> {
        self.home.as_ref().map(|home| &home.focus)
    }

    /// The arrows go to what is drawn there. Down leaves the search for the
    /// first result, and up leads back to it.
    fn move_in_home(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        let query = self.home_query(cx);
        let rows = match self.home.as_ref() {
            Some(home) if home.page == Page::Workflows || !query.is_empty() => {
                self.home_rows(&query)
            }
            _ => Vec::new(),
        };
        let starts = self.home_starts(&query).len();
        let Some(home) = &mut self.home else { return };
        let back = matches!(way, Way::Up | Way::Left);
        let step = |at: usize, len: usize| {
            if back {
                at.saturating_sub(1)
            } else {
                (at + 1).min(len.saturating_sub(1))
            }
        };
        let search = home.search.focus_handle(cx);
        if search.is_focused(window) || home.focus.is_focused(window) {
            if back || home.search.is_composing(cx) {
                return;
            }
            if let Some(first) = rows.first() {
                home.give_keys_to(first, window, cx);
            } else if starts > 0 && (home.page == Page::Templates || !query.is_empty()) {
                home.at_start = 0;
                window.focus(&home.starts[0], cx);
            } else {
                home.at_first = 0;
                window.focus(&home.firsts[0], cx);
            }
        } else if let Some(at) =
            { home.holder(window) }.and_then(|held| rows.iter().position(|row| *row == held))
        {
            if home.on_shelf.get() && home.lines.borrow().len() == rows.len() {
                let lines = home.lines.borrow();
                let y = lines[at];
                let col = at - lines.partition_point(|p| *p < y);
                let adjacent = |p: f32| {
                    let start = lines.partition_point(|q| *q < p);
                    let end = lines.partition_point(|q| *q <= p);
                    (start + col).min(end - 1)
                };
                let next = match way {
                    Way::Right | Way::Left => step(at, rows.len()),
                    Way::Up => lines[..at]
                        .iter()
                        .rev()
                        .find(|p| **p < y)
                        .copied()
                        .map_or(at, adjacent),
                    Way::Down => lines[at..]
                        .iter()
                        .find(|p| **p > y)
                        .copied()
                        .map_or(at, adjacent),
                };
                let top = -f32::from(home.shelf_scroll.offset().y);
                let high = f32::from(home.shelf_scroll.bounds().size.height);
                let new_top = top.min(lines[next]).max(lines[next] + 142. - high);
                home.shelf_scroll
                    .set_offset(gpui::point(px(0.), px(-new_top)));
                drop(lines);
                home.give_keys_to(&rows[next], window, cx);
                cx.notify();
                return;
            }
            let cards = home.cards.borrow();
            let shown = &cards[..rows.len().min(cards.len())];
            let here = shown.get(at).copied().flatten();
            let next = here.and_then(|here| beside(here, shown, way));
            let begin = { here.filter(|_| next.is_none() && query.is_empty()) }
                .and_then(|here| beside(here, &home.ways.borrow(), way));
            drop(cards);
            if let Some(next) = next {
                home.give_keys_to(&rows[next], window, cx);
            } else if let Some(next) = begin {
                home.at_first = next;
                window.focus(&home.firsts[next], cx);
            } else if way == Way::Up && !query.is_empty() {
                window.focus(&search, cx);
            } else if way == Way::Down && !query.is_empty() && starts > 0 {
                home.at_start = 0;
                window.focus(&home.starts[0], cx);
            }
        } else if let Some(at) = home.firsts.iter().position(|way| way.is_focused(window)) {
            let ways = home.ways.borrow();
            let here = ways.get(at).copied().flatten();
            let next = here.and_then(|here| beside(here, &ways, way));
            drop(ways);
            let cards = home.cards.borrow();
            let shown = &cards[..rows.len().min(cards.len())];
            let card =
                { here.filter(|_| next.is_none()) }.and_then(|here| beside(here, shown, way));
            drop(cards);
            if let Some(next) = next {
                home.at_first = next;
                window.focus(&home.firsts[next], cx);
            } else if let Some(card) = card {
                home.give_keys_to(&rows[card], window, cx);
            }
        } else if let Some(at) = { home.starts.iter() }.position(|start| start.is_focused(window)) {
            if way == Way::Up
                && at < 2
                && let Some(last) = rows.last()
            {
                home.give_keys_to(last, window, cx);
            } else {
                home.at_start = step(at, starts);
                window.focus(&home.starts[home.at_start], cx);
            }
        }
        self.reveal_in_home(window, cx);
        cx.notify();
    }

    /// Scrolls to what has the keyboard, when that is not in sight.
    fn reveal_in_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.home_rows(&self.home_query(cx));
        let Some(home) = &self.home else { return };
        let card = { home.holder(window) }
            .and_then(|held| rows.iter().position(|row| *row == held))
            .and_then(|at| *home.cards.borrow().get(at)?);
        let way = { home.firsts.iter().position(|way| way.is_focused(window)) }
            .and_then(|at| *home.ways.borrow().get(at)?);
        let Some(part) = card.or(way) else { return };
        let room = home.scroll.bounds();
        let edge = px(12.);
        let mut offset = home.scroll.offset();
        if part.bottom() + edge > room.bottom() {
            offset.y -= part.bottom() + edge - room.bottom();
        }
        if part.top() - edge < room.top() {
            offset.y += room.top() - (part.top() - edge);
        }
        home.scroll.set_offset(offset);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Up,
    Down,
    Left,
    Right,
}

/// The nearest of these in that direction.
fn beside(here: Bounds<Pixels>, parts: &[Option<Bounds<Pixels>>], way: Way) -> Option<usize> {
    let off = |part: &Bounds<Pixels>| {
        let gone = match way {
            Way::Up => here.top() - part.bottom(),
            Way::Down => part.top() - here.bottom(),
            Way::Left => here.left() - part.right(),
            Way::Right => part.left() - here.right(),
        };
        // To the side of it only when nothing lies straight ahead.
        let side = match way {
            Way::Up | Way::Down => (part.left() - here.right()).max(here.left() - part.right()),
            Way::Left | Way::Right => (part.top() - here.bottom()).max(here.top() - part.bottom()),
        };
        (gone >= px(0.)).then(|| f32::from(gone) + f32::from(side.max(px(0.))) * 2.)
    };
    { parts.iter().enumerate() }
        .filter_map(|(at, part)| Some((at, off(part.as_ref()?)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(at, _)| at)
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "home_test.rs"]
mod tests;

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "home_flows_test.rs"]
mod flows_tests;

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "home_proof_test.rs"]
mod proof_tests;
