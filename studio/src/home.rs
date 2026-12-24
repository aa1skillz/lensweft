//! Home: the workflows opened last, and a few to start from. The open workflow
//! stays as it is behind it, so that going Home closes nothing and asks nothing.
use super::*;
use crate::catalog::fold_search;
use onboarding::Example;
use preferences::RecentEdit;
use std::collections::HashMap;
use std::time::UNIX_EPOCH;

#[path = "home_view.rs"]
mod view;

/// The examples that run to their end in this version, everyday ones first.
/// The first page shows four of them.
const STARTS: [Example; 6] = [
    Example::CleanCode,
    Example::DueDate,
    Example::EachItem,
    Example::Review,
    Example::Bill,
    Example::ReadJson,
];
const FIRST_STARTS: usize = 4;

/// The name of a template and one line about what comes out of it.
fn start_text(start: Example, locale: Locale) -> (&'static str, &'static str) {
    match start {
        // The guides call the same workflow an exercise.
        Example::Review => (
            locale.label(Msg::Source(
                "Check for an attachment",
                "Kiểm tra tệp đính kèm",
            )),
            locale.label(Msg::Source(
                "Takes one of two ways and says which one.",
                "Đi theo một trong hai nhánh và cho biết nhánh nào.",
            )),
        ),
        _ => (start.title(locale), start.description(locale)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Workflows,
    Templates,
}

/// The entries at the left, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Workflows,
    Templates,
    Settings,
    Help,
}

impl Place {
    const ALL: [Self; 4] = [Self::Workflows, Self::Templates, Self::Settings, Self::Help];
}

/// One row of Recent.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    /// The workflow that waits behind Home.
    Open,
    File(PathBuf),
}

/// What a look at the file told, without opening the workflow.
#[derive(Clone, Copy, Default)]
struct Fact {
    state: State,
    edited: Option<u64>,
    first: Option<(Icon, crate::style::Family)>,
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

/// A row that can be chosen with the arrows, and its one button.
struct Stop {
    row: FocusHandle,
    act: FocusHandle,
    /// Only beside the button of a file that is gone.
    forget: FocusHandle,
}

impl Stop {
    fn new(cx: &mut Context<Studio>) -> Self {
        Self {
            row: cx.focus_handle(),
            act: cx.focus_handle(),
            forget: cx.focus_handle(),
        }
    }

    fn holds(&self, window: &Window) -> bool {
        [&self.row, &self.act, &self.forget]
            .into_iter()
            .any(|focus| focus.is_focused(window))
    }
}

pub(super) struct Home {
    page: Page,
    search: ActionSearch,
    focus: FocusHandle,
    /// Where the keyboard was in the workflow.
    back: FocusHandle,
    places: [FocusHandle; Place::ALL.len()],
    rows: Vec<Stop>,
    starts: [FocusHandle; STARTS.len()],
    /// The entry of each list that Tab reaches.
    at_row: usize,
    at_start: usize,
    hovered: Option<usize>,
    facts: HashMap<PathBuf, Fact>,
    /// Why the last file did not open.
    problem: Option<SharedString>,
    /// The messages up to here belong to the workflow and show there.
    told: u64,
    /// What the first steps of each template look like.
    drawings: [Vec<(Icon, crate::style::Family)>; STARTS.len()],
    scroll: gpui::ScrollHandle,
    /// The look at the files that still counts.
    look: Rc<()>,
}

impl Home {
    fn new(back: FocusHandle, rows: usize, cx: &mut Context<Studio>) -> Self {
        Self {
            page: Page::Workflows,
            search: ActionSearch::new(cx),
            focus: cx.focus_handle(),
            back,
            places: std::array::from_fn(|_| cx.focus_handle()),
            rows: (0..rows).map(|_| Stop::new(cx)).collect(),
            starts: std::array::from_fn(|_| cx.focus_handle()),
            at_row: 0,
            at_start: 0,
            hovered: None,
            facts: HashMap::new(),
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
            scroll: gpui::ScrollHandle::new(),
            look: Rc::new(()),
        }
    }
}

/// The name without the ending that every workflow file has.
fn shown_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy();
    name.strip_suffix(".lwflow").unwrap_or(&name).to_owned()
}

fn look_at(path: &Path) -> Fact {
    let edited = match path.metadata() {
        Ok(file) => file
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_micros() as u64),
        Err(error) => {
            return Fact {
                state: if error.kind() == std::io::ErrorKind::NotFound {
                    State::Missing
                } else {
                    State::Broken
                },
                ..Fact::default()
            };
        }
    };
    let document = Document::open(path.to_path_buf()).ok();
    let draft = document.as_ref().and_then(Document::editable);
    let first = draft
        .and_then(|draft| draft.document().body().first())
        .map(|node| (node_icon(node), node_family(node)));
    Fact {
        state: match (&document, draft) {
            (None, _) => State::Broken,
            (Some(_), None) => State::ReadOnly,
            (Some(_), Some(_)) => State::Fine,
        },
        edited,
        first,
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
        self.open_from_home(path, false, window, cx);
    }

    pub(super) fn open_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Results that are read have nothing left to stop.
        if self.home.is_none() && self.can_leave_results() {
            self.leave_results(window, cx);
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
        let mut home = Home::new(back, workflow_manager::RECENT_LIMIT + 1, cx);
        home.told = self.notice_epoch;
        window.focus(&home.focus, cx);
        self.home = Some(home);
        self.look_at_recents(window, cx);
        cx.notify();
    }

    /// Back to the open workflow, with everything as it was.
    pub(super) fn leave_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nothing_open {
            return;
        }
        if let Some(home) = self.home.take() {
            window.focus(&home.back, cx);
            cx.notify();
        }
    }

    /// The files are looked at in the background, each on its own: one on a
    /// slow drive keeps no other row waiting.
    fn look_at_recents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = Rc::new(());
        let Some(home) = &mut self.home else { return };
        home.look = look.clone();
        for path in &self.recent_workflows {
            let (path, look) = (path.clone(), look.clone());
            let file = path.clone();
            let seen = cx.background_spawn(async move { look_at(&file) });
            cx.spawn_in(window, async move |studio, cx| {
                let fact = seen.await;
                studio
                    .update(cx, |studio, cx| {
                        if let Some(home) = &mut studio.home
                            && Rc::ptr_eq(&home.look, &look)
                        {
                            home.facts.insert(path, fact);
                            cx.notify();
                        }
                    })
                    .ok();
            })
            .detach();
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

    /// The open workflow first, then the others, newest first.
    fn home_rows(&self, query: &str) -> Vec<Row> {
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
        let every = self
            .home
            .as_ref()
            .is_some_and(|home| home.page == Page::Templates);
        let shown = if every || !query.is_empty() {
            STARTS.len()
        } else {
            FIRST_STARTS
        };
        let words = |start: Example| {
            let (name, line) = start_text(start, self.locale);
            fold_search(&format!("{name} {line}"))
        };
        STARTS[..shown]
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
            home.at_start = 0;
            home.scroll.set_offset(Point::default());
            cx.notify();
        }
    }

    fn choose_row(&mut self, row: Row, run: bool, window: &mut Window, cx: &mut Context<Self>) {
        match row {
            Row::Open => {
                if self.blocked(cx) {
                    return;
                }
                self.leave_home(window, cx);
                if run {
                    self.run_in_memory(None, window, cx);
                }
            }
            Row::File(path) => self.open_from_home(path, run, window, cx),
        }
    }

    /// Unsaved work is asked about as it is for Open. Home stays until another
    /// workflow really is open.
    fn open_from_home(
        &mut self,
        path: PathBuf,
        run: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        self.forget_home_problem();
        self.before_replacing(window, cx, move |studio, window, cx| {
            // Home may be left by now, with the old workflow still in front.
            if studio.load_from_home(path, None, window, cx) && run {
                studio.run_in_memory(None, window, cx);
            }
        });
    }

    fn load_from_home(
        &mut self,
        path: PathBuf,
        moved_from: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.load_recent_or_file(path, moved_from, window, cx) {
            return true;
        }
        // Home tells it in its own place, once.
        let problem = self.status_text();
        self.set_status("", false);
        if let Some(home) = &mut self.home {
            home.problem = Some(problem);
            home.scroll.set_offset(Point::default());
        }
        self.look_at_recents(window, cx);
        cx.notify();
        false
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
                studio.load_from_home(path, moved_from.as_deref(), window, cx);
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
        self.change_recents(RecentEdit::Forget(std::slice::from_ref(&path)));
        let rows = self.home_rows(&self.home_query(cx)).len();
        if let Some(home) = &mut self.home {
            home.facts.remove(&path);
            home.hovered = None;
            home.at_row = home.at_row.min(rows.saturating_sub(1));
            let next = if rows == 0 {
                &home.focus
            } else {
                &home.rows[home.at_row].row
            };
            window.focus(next, cx);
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
            home.search.replace_if_current(&words, "", cx);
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
        if home.search.is_composing(cx) || query.is_empty() {
            return;
        }
        let (rows, starts) = (self.home_rows(&query), self.home_starts(&query));
        match (rows.as_slice(), starts.as_slice()) {
            ([row], []) => self.choose_row(row.clone(), false, window, cx),
            ([], [start]) => self.start_example(*start, window, cx),
            _ => self.move_in_home(false, window, cx),
        }
    }

    /// The keyboard has a place on Home too when the focused part goes away.
    pub(super) fn home_focus(&self) -> Option<&FocusHandle> {
        self.home.as_ref().map(|home| &home.focus)
    }

    /// The arrows walk one list. Down leaves the search for the first result.
    fn move_in_home(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) {
            return;
        }
        let query = self.home_query(cx);
        let rows = match self.home.as_ref() {
            Some(home) if home.page == Page::Workflows || !query.is_empty() => {
                self.home_rows(&query).len()
            }
            _ => 0,
        };
        let starts = self.home_starts(&query).len();
        let Some(home) = &mut self.home else { return };
        let step = |at: usize, len: usize| {
            if back {
                at.saturating_sub(1)
            } else {
                (at + 1).min(len.saturating_sub(1))
            }
        };
        let search = home.search.focus_handle(cx);
        if search.is_focused(window) {
            if back || home.search.is_composing(cx) {
                return;
            }
            if rows > 0 {
                home.at_row = 0;
                window.focus(&home.rows[0].row, cx);
            } else if starts > 0 {
                home.at_start = 0;
                window.focus(&home.starts[0], cx);
            }
        } else if let Some(at) = home
            .places
            .iter()
            .position(|place| place.is_focused(window))
        {
            window.focus(&home.places[step(at, home.places.len())], cx);
        } else if let Some(at) = home.rows.iter().position(|row| row.holds(window)) {
            if back && at == 0 && !query.is_empty() {
                window.focus(&search, cx);
            } else {
                home.at_row = step(at, rows);
                window.focus(&home.rows[home.at_row].row, cx);
            }
        } else if let Some(at) = home
            .starts
            .iter()
            .position(|start| start.is_focused(window))
        {
            home.at_start = step(at, starts);
            window.focus(&home.starts[home.at_start], cx);
        }
        cx.notify();
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "home_test.rs"]
mod tests;
