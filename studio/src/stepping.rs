//! Step by step: the run waits before every step, so that the user can look at
//! what is there now and then let it go on. The worker copies the start of every
//! value when it stops; nothing here can change a value or run a step again.
use super::*;
use crate::ui::parts::{Density, Parts};
use crate::ui::rows::{Cells, RowsView};
use lensweft_runtime::csv::DataTable;
use lensweft_runtime::runtime_v1::{Halt, Held, ShortText, Stepper};
use std::collections::HashSet;

#[path = "stepping_canvas.rs"]
mod canvas;

/// A step that takes this long is told as running. Before that the last stop
/// stays, so that nothing blinks between two quick steps.
const SLOW: Duration = Duration::from_millis(300);
/// Room for the names and a few rows of the open table.
const ROWS_HEIGHT: f32 = 196.;
/// More characters of a value than one line of the list ever shows.
const LINE_LETTERS: usize = 80;
/// The expanded list preview has the same limit as other text excerpts.
const LIST_LETTERS: usize = 160;
/// A name and a value with no more characters than this are both whole in the line.
const WHOLE_LETTERS: usize = 24;

const NEXT: Msg = Msg::Source("Next step", "Bước tiếp");
const GO_ON: Msg = Msg::Source("Run on", "Chạy tiếp");
const HIDDEN: Msg = Msg::Source("Hidden", "Đã ẩn");

/// What is called like a secret is never shown, not even how long it is.
pub(in crate::studio) fn is_secret(name: &str) -> bool {
    let mut plain = name.to_lowercase();
    plain.retain(char::is_alphanumeric);
    [
        "token",
        "apikey",
        "password",
        "passwd",
        "passcode",
        "pwd",
        "privatekey",
        "accesskey",
        "secret",
        "credential",
        "mậtkhẩu",
        "matkhau",
        "mậtmã",
        "khóabímật",
    ]
    .iter()
    .any(|word| plain.contains(word))
}

/// The start of a value. Workflow data, intentionally without Debug.
#[derive(Clone, PartialEq)]
enum Seen {
    Table {
        rows: usize,
        columns: usize,
        names: Vec<String>,
        first: Vec<Vec<String>>,
    },
    Text {
        icon: Icon,
        text: String,
        /// Lists are clipped between whole display tokens at both widths.
        list_line: Option<String>,
        /// Where a file is on this computer. A screen reader's tree is kept
        /// free of it, as on the card.
        path: bool,
    },
    Hidden,
}

fn cut(text: &ShortText) -> String {
    format!("{}{}", text.text, if text.cut { "…" } else { "" })
}

/// Quote each item so empty text and item boundaries stay visible. Escape
/// literal cue glyphs and backslashes so they cannot impersonate whitespace.
fn list_preview(parts: &[String], limit: usize) -> String {
    let mut shown = String::new();
    let mut left = limit;
    let mut push = |token: &str| -> Result<(), ()> {
        left = left.checked_sub(token.chars().count()).ok_or(())?;
        shown.push_str(token);
        Ok(())
    };
    let complete = (|| {
        push("[")?;
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                push(", ")?;
            }
            push("\"")?;
            // Mark spaces at the edges of the previewed prefix, inspecting
            // only as far into the item as could fit in the preview.
            let trailing = part
                .char_indices()
                .take(limit + 1)
                .filter(|(_, ch)| *ch != ' ')
                .last()
                .map_or(0, |(offset, ch)| offset + ch.len_utf8());
            let mut leading = true;
            for (offset, ch) in part.char_indices() {
                match ch {
                    ' ' if leading || offset >= trailing => push("·")?,
                    '\n' => push("↵")?,
                    '\r' => push("␍")?,
                    '\t' => push("⇥")?,
                    '\\' => push("\\\\")?,
                    '"' => push("\\\"")?,
                    '·' | '↵' | '␍' | '⇥' | '…' => push(&ch.escape_unicode().to_string())?,
                    ch if crate::value_preview::unsafe_format(ch) => {
                        push(&ch.escape_unicode().to_string())?;
                    }
                    ch => push(ch.encode_utf8(&mut [0; 4]))?,
                }
                leading &= ch == ' ';
            }
            push("\"")?;
        }
        push("]")
    })();
    if complete.is_err() {
        shown.push('…');
    }
    shown
}

impl Seen {
    fn of(halt: &Halt<'_>, (id, secret): (&Id, bool), locale: Locale) -> Option<Self> {
        let value = halt.value(id)?;
        if secret {
            return Some(Self::Hidden);
        }
        if let Value::Table(table) = value {
            let few = halt.first_rows(id)?;
            let names: Vec<_> = few.columns.iter().map(cut).collect();
            let line = |row: &Vec<ShortText>| {
                let cells = row.iter().zip(&names);
                cells
                    .map(|(cell, name)| match is_secret(name) {
                        true => locale.label(HIDDEN).to_owned(),
                        false => cut(cell),
                    })
                    .collect()
            };
            return Some(Self::Table {
                rows: table.rows().len(),
                columns: table.columns().len(),
                first: few.rows.iter().map(line).collect(),
                names,
            });
        }
        let path = matches!(value, Value::FilePath(_) | Value::FolderPath(_));
        let text = match value {
            // Only the last name: the way to it is nobody else's business.
            Value::FilePath(path) | Value::FolderPath(path) => {
                let name = path.trim_end_matches(['/', '\\']);
                let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
                run_results::excerpt(name, false)
            }
            Value::Text(text) if text.is_empty() => results::shown_text(value, locale),
            Value::Text(text) => {
                results::with_dots(&run_results::excerpt(text, false), run_results::readable)
            }
            Value::ListText(parts) => list_preview(parts, LIST_LETTERS),
            value => run_results::excerpt(&results::shown_text(value, locale), false),
        };
        let list_line = match value {
            Value::ListText(parts) => Some(list_preview(parts, LINE_LETTERS)),
            _ => None,
        };
        Some(Self::Text {
            icon: results::value_icon(value),
            text,
            list_line,
            path,
        })
    }

    fn icon(&self) -> Icon {
        match self {
            Self::Table { .. } => Icon::Table,
            Self::Text { icon, .. } => *icon,
            Self::Hidden => Icon::Lock,
        }
    }

    /// One line for the list.
    fn line(&self, locale: Locale) -> String {
        match self {
            Self::Hidden => locale.label(HIDDEN).to_owned(),
            Self::Table { rows, .. } => results::row_words(*rows, locale),
            Self::Text {
                list_line: Some(line),
                ..
            } => line.clone(),
            Self::Text { text, .. } => {
                let mut line = text.lines();
                let first: String = line
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(LINE_LETTERS)
                    .collect();
                match first.len() < text.trim_end().len() {
                    true => format!("{first}…"),
                    false => first,
                }
            }
        }
    }

    /// The same for a screen reader.
    fn said(&self, locale: Locale) -> String {
        match self {
            Self::Text { path: true, .. } => String::new(),
            seen => seen.line(locale),
        }
    }
}

/// What the worker shows at one stop.
struct Stop {
    number: usize,
    node: Id,
    done: Option<Id>,
    values: Vec<(Id, Seen)>,
    /// The tables that go into the step, whole. Their rows are those of the run.
    whole: Vec<(Id, Arc<DataTable>)>,
}

#[derive(Default)]
struct Shared {
    stop: Option<Arc<Stop>>,
    /// How many stops there were, and how many of them the user let go.
    number: usize,
    passed: usize,
    /// The run goes on up to the next mark, and not only one step.
    on: bool,
    /// The steps before which it always stops.
    marks: HashSet<Id>,
}

#[derive(Clone, Default)]
pub(super) struct Gate(Arc<Mutex<Shared>>);

impl Gate {
    fn with<T>(&self, act: impl FnOnce(&mut Shared) -> T) -> T {
        // A panic of the worker is told by its channels, not here.
        let mut shared = self.0.lock().unwrap_or_else(|held| held.into_inner());
        act(&mut shared)
    }

    /// How many stops there were until now.
    pub(super) fn number(&self) -> usize {
        self.with(|shared| shared.number)
    }
}

/// The worker's side.
pub(super) struct Walker {
    gate: Gate,
    /// With whether it is a secret.
    variables: Vec<(Id, bool)>,
    /// The tables that each step takes in.
    takes: HashMap<Id, Vec<Id>>,
    locale: Locale,
}

struct Waiting {
    gate: Gate,
    number: usize,
}

impl Stepper for Walker {
    fn before(&self, halt: Halt<'_>) -> Option<Box<dyn Held>> {
        let stops = |shared: &mut Shared| !shared.on || shared.marks.contains(halt.node);
        if !self.gate.with(stops) {
            return None;
        }
        let values = self.variables.iter().filter_map(|(id, secret)| {
            let seen = Seen::of(&halt, (id, *secret), self.locale)?;
            Some((id.clone(), seen))
        });
        let values: Vec<_> = values.collect();
        // One with a hidden column is not opened as a whole.
        let open = |id: &Id| match halt.value(id) {
            Some(Value::Table(table)) => !table.columns().any(|column| is_secret(column.name)),
            _ => false,
        };
        let takes = self.takes.get(halt.node).into_iter().flatten();
        let whole = takes
            .filter(|id| open(id))
            .filter_map(|id| Some((id.clone(), Arc::new(halt.table(id)?))))
            .collect();
        let number = self.gate.with(|shared| {
            shared.number += 1;
            shared.stop = Some(Arc::new(Stop {
                number: shared.number,
                node: halt.node.clone(),
                done: halt.done.cloned(),
                values,
                whole,
            }));
            shared.number
        });
        Some(Box::new(Waiting {
            gate: self.gate.clone(),
            number,
        }))
    }
}

impl Held for Waiting {
    fn goes_on(&self) -> bool {
        let number = self.number;
        self.gate.with(|shared| shared.passed >= number)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.gate.with(|shared| shared.stop = None);
    }
}

/// What became of the step before which the run waited last.
enum Behind {
    /// This is the first stop.
    Nothing,
    Done(String),
    /// It is an If, a loop or a Try, and the run is inside it now.
    Into,
    Failed(String),
}

/// One value at a stop.
struct Row {
    id: Id,
    name: String,
    seen: Seen,
    /// The last step gave it. With what was there before, if anything was.
    new: Option<Option<Seen>>,
    /// What it was here in the round before, when that was something else.
    was: Option<Seen>,
}

/// The user's side.
pub(super) struct Stepping {
    gate: Gate,
    names: HashMap<Id, String>,
    /// The last stop. It stays on the screen until the next one.
    stop: Option<Arc<Stop>>,
    title: String,
    number: usize,
    /// What each step inside a loop had before it in the last round.
    rounds: HashMap<Id, Vec<(Id, Seen)>>,
    behind: Behind,
    rows: Vec<Row>,
    chosen: Option<usize>,
    /// The user has chosen it.
    touched: bool,
    table: Option<RowsView>,
    /// When the user let the run go on from `stop`.
    left: Option<Instant>,
    slow: bool,
    /// The user let the run go on up to the next mark or the end.
    on: bool,
    /// How the flowchart lies at this stop.
    scene: canvas::Scene,
    /// The table that is open with all its rows.
    whole: Option<(Id, RowsView)>,
    next: FocusHandle,
    go_on: FocusHandle,
    list: FocusHandle,
    scroll: ScrollHandle,
}

impl Stepping {
    /// `on`: it stops first at a mark, and not before the first step.
    pub(super) fn new(
        names: HashMap<Id, String>,
        (on, marks): (bool, HashSet<Id>),
        c: &App,
    ) -> Self {
        let gate = Gate::default();
        gate.with(|shared| (shared.on, shared.marks) = (on, marks));
        Self {
            gate,
            names,
            stop: None,
            title: String::new(),
            number: 0,
            rounds: HashMap::new(),
            behind: Behind::Nothing,
            rows: Vec::new(),
            chosen: None,
            touched: false,
            table: None,
            left: None,
            slow: false,
            on: false,
            scene: canvas::Scene::new(c),
            whole: None,
            next: c.focus_handle().tab_stop(true),
            go_on: c.focus_handle().tab_stop(true),
            list: c.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        }
    }

    pub(super) fn gate(&self) -> Gate {
        self.gate.clone()
    }

    pub(super) fn walker(&self, draft: &Draft, locale: Locale) -> Walker {
        let variables = draft.document().variables().iter();
        let mut takes = HashMap::new();
        let mut pending: Vec<_> = draft.document().body().iter().collect();
        while let Some(node) = pending.pop() {
            takes.insert(node.id().clone(), reads(node));
            pending.extend(node.arms().flat_map(|(_, nodes)| nodes));
        }
        Walker {
            gate: self.gate.clone(),
            variables: variables
                .map(|variable| (variable.id.clone(), is_secret(&variable.name)))
                .collect(),
            takes,
            locale,
        }
    }

    /// The step before which the run waits now.
    pub(super) fn waits_before(&self) -> Option<&Id> {
        let stop = self.stop.as_ref().filter(|_| self.left.is_none())?;
        Some(&stop.node)
    }

    /// Whether there is a stop to show, or the next one is still to come.
    pub(super) fn shows(&self) -> bool {
        self.stop.is_some() && !self.on
    }

    /// What Tab goes to, before and after Stop.
    pub(super) fn stops(&self) -> ([FocusHandle; 2], Vec<FocusHandle>) {
        let values = self.scene.stops().chain([self.list.clone()]);
        ([self.next.clone(), self.go_on.clone()], values.collect())
    }

    /// A stop that the user has not seen, up to the one with the number `told`.
    fn arrived(&self, told: usize) -> Option<Arc<Stop>> {
        let stop = self.gate.with(|shared| shared.stop.clone())?;
        let seen = self.stop.as_ref().map_or(0, |seen| seen.number);
        (stop.number > seen && stop.number <= told).then_some(stop)
    }

    /// True when the step takes so long that the head says so from now on.
    fn turns_slow(&mut self, now: Instant) -> bool {
        let slow = self
            .left
            .is_some_and(|left| now.duration_since(left) >= SLOW);
        slow != std::mem::replace(&mut self.slow, slow)
    }

    fn take(&mut self, stop: Arc<Stop>, draft: &Draft, failed: bool, locale: Locale) {
        let title = |id: &Id| {
            let node = draft.node(id);
            node.map(|node| draft.localized_title(node, locale).to_owned())
                .unwrap_or_default()
        };
        // The run went through some steps before it came here.
        let through = self.on || self.stop.is_none();
        self.behind = match (&self.stop, &stop.done) {
            (_, done) if through => done
                .as_ref()
                .map_or(Behind::Nothing, |id| Behind::Done(title(id))),
            (Some(last), _) if failed => Behind::Failed(title(&last.node)),
            (Some(last), _) if around(draft, &last.node, &stop.node) => Behind::Into,
            (Some(last), _) => Behind::Done(title(&last.node)),
            (None, _) => Behind::Nothing,
        };
        let before = self.stop.take();
        let before = |id: &Id| {
            let values = &before.as_ref()?.values;
            Some(&values.iter().find(|(old, _)| old == id)?.1)
        };
        let done = matches!(self.behind, Behind::Done(_));
        let gave = { stop.done.as_ref() }.filter(|_| done);
        let gave = gave.and_then(|id| draft.node(id)).map(results::made_by);
        let gave = gave.unwrap_or_default();
        let mut loops = loop_progress::loops_around(draft, &stop.node);
        loops.retain(|id| *id != stop.node);
        let round = match loops.is_empty() {
            true => None,
            false => self.rounds.insert(stop.node.clone(), stop.values.clone()),
        };
        let was = |id: &Id, seen: &Seen| {
            let mut round = round.iter().flatten();
            let (_, was) = round.find(|(old, _)| old == id)?;
            (was != seen).then(|| was.clone())
        };
        // Retain the snapshot for the next comparison, but never present
        // pre-existing inputs as results before the first operation.
        let mut rows: Vec<_> = stop
            .values
            .iter()
            .filter(|_| !matches!(self.behind, Behind::Nothing))
            .map(|(id, seen)| {
                let old = before(id);
                // On the way from a mark to the next, other steps gave values too.
                let new = gave.contains(&id) || !through && old != Some(seen);
                Row {
                    id: id.clone(),
                    name: self.names.get(id).cloned().unwrap_or_default(),
                    seen: seen.clone(),
                    new: new.then(|| old.filter(|old| *old != seen).cloned()),
                    was: was(id, seen),
                }
            })
            .collect();
        rows.sort_by_key(|row| row.new.is_none());
        // The newest value is what the user waits for. A table says the most.
        let new = |row: &Row| row.new.is_some();
        let table = |row: &Row| new(row) && matches!(row.seen, Seen::Table { .. });
        let kept = self
            .chosen
            .and_then(|at| Some(self.rows.get(at)?.id.clone()));
        // What goes into the step has its place on the canvas.
        let takes = draft.node(&stop.node).map(reads).unwrap_or_default();
        self.chosen = {
            rows.iter()
                .position(|row| table(row) && !takes.contains(&row.id))
        }
        .or_else(|| rows.iter().position(table))
        .or_else(|| rows.iter().position(new))
        .or_else(|| rows.iter().position(|row| Some(&row.id) == kept.as_ref()));
        self.title = title(&stop.node);
        self.number = step_number(draft.document().body(), &stop.node).unwrap_or_default();
        self.rows = rows;
        self.stop = Some(stop);
        self.left = None;
        self.slow = false;
        self.on = false;
        self.touched = false;
        self.whole = None;
        self.scroll.set_offset(Point::default());
    }

    fn open_table(&mut self, locale: Locale, w: &mut Window, c: &mut App) {
        let row = self.chosen.and_then(|at| self.rows.get(at));
        let cells = row.and_then(|row| match &row.seen {
            Seen::Table { names, first, .. } if !names.is_empty() => Some(Cells::Few {
                names: names.clone(),
                rows: first.clone(),
            }),
            _ => None,
        });
        self.table = cells.map(|cells| RowsView::of(cells, None, locale, w, c));
    }

    fn let_go(&mut self, on: bool, now: Instant) -> bool {
        let Some(stop) = self.stop.as_ref().filter(|_| self.left.is_none()) else {
            return false;
        };
        let number = stop.number;
        self.gate.with(|shared| {
            shared.passed = number;
            shared.on = on;
        });
        self.left = Some(now);
        self.on = on;
        self.whole = None;
        true
    }
}

/// Whether the first of these steps holds the other one.
fn around(draft: &Draft, outer: &Id, inner: &Id) -> bool {
    let inside = |node: &Node| {
        let mut arms = node.arms();
        arms.any(|(_, nodes)| step_number(nodes, inner).is_some())
    };
    draft.node(outer).is_some_and(inside)
}

/// Counted as in the list of steps.
fn step_number(body: &[Node], id: &Id) -> Option<usize> {
    fn walk(nodes: &[Node], id: &Id, count: &mut usize) -> bool {
        nodes.iter().any(|node| {
            *count += 1;
            node.id() == id || node.arms().any(|(_, nodes)| walk(nodes, id, count))
        })
    }
    let mut count = 0;
    walk(body, id, &mut count).then_some(count)
}

impl Studio {
    /// The run that is on stops at these from now on.
    pub(in crate::studio) fn stops_changed(&mut self, marks: HashSet<Id>) {
        if let Some(stepping) = self.stepping_mut() {
            stepping.gate.with(|shared| shared.marks = marks);
        }
    }

    /// F9 at a stop is for the step that waits.
    pub(super) fn mark_held_step(&mut self, c: &mut Context<Self>) {
        let active = self.in_memory.as_ref().and_then(|it| it.active.as_ref());
        let Some(step) = active.and_then(Active::waits_before).cloned() else {
            return;
        };
        self.turn_mark(step, c);
    }

    pub(super) fn turn_mark(&mut self, step: Id, c: &mut Context<Self>) {
        let draft = self.document.editable();
        let marked = draft.is_some_and(|draft| draft.stops_before(&step));
        self.mark_steps(&[step], !marked, c);
    }

    fn stepping_mut(&mut self) -> Option<&mut Stepping> {
        let active = self.in_memory.as_mut()?.active.as_mut()?;
        active.stepping.as_mut()
    }

    /// Look whether the run has come to a stop. True when the screen changes.
    pub(super) fn step_arrived(
        &self,
        active: &mut Active,
        told: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let locale = self.locale;
        let Some(stepping) = active.stepping.as_mut() else {
            return false;
        };
        let slow = stepping.turns_slow(c.background_executor().now());
        let Some((stop, draft)) = stepping.arrived(told).zip(self.document.editable()) else {
            return slow;
        };
        if active.requested_stop {
            return slow;
        }
        // Its buttons come now.
        let first = !stepping.shows();
        let last = stepping.stop.as_ref().map(|stop| &stop.node);
        let failed =
            last.is_some_and(|id| active.progress.stage(id) == Some(progress::Stage::Failed));
        self.hold_scene(&mut stepping.scene, draft, &stop.node, c);
        active.progress.shown = true;
        stepping.take(stop, draft, failed, locale);
        stepping.open_table(locale, w, c);
        if first {
            w.focus(&stepping.next, c);
        }
        camera::after_designer_layout(w, c, |s, w, _| s.reveal_held_step(w));
        true
    }

    /// Next step, or with `on` up to the next mark or the end.
    pub(super) fn step_on(&mut self, on: bool, w: &mut Window, c: &mut Context<Self>) {
        let now = c.background_executor().now();
        if !w.is_window_active() || !self.stepping_shows() {
            return;
        }
        if self
            .stepping_mut()
            .is_some_and(|stepping| stepping.let_go(on, now))
        {
            if on {
                // Its buttons go away.
                w.focus(&self.runtime_run_trigger.clone(), c);
            }
            c.notify();
        }
    }

    /// Read the current gate again after layout. Stop or advance may have
    /// retired the previous card while the viewport was changing.
    pub(in crate::studio) fn reveal_held_step(&self, w: &mut Window) {
        if self.navigation.held.get().is_some() {
            return;
        }
        if let Some(node) = self
            .in_memory
            .as_ref()
            .and_then(|panel| panel.active.as_ref())
            .and_then(Active::waits_before)
        {
            let visible = self
                .document
                .editable()
                .filter(|draft| !self.folds_open(draft))
                .and_then(|draft| draft.put_away_by(node));
            let target = visible.as_ref().unwrap_or(node);
            if !self.reveal_indexed_steps_row(target, w) {
                self.show_running_node(target, w);
            }
        }
    }

    pub(in crate::studio) fn stepping_shows(&self) -> bool {
        let active = self.in_memory.as_ref().and_then(|p| p.active.as_ref());
        active.is_some_and(Active::shows_stop)
    }

    fn choose_step_value(&mut self, at: usize, w: &mut Window, c: &mut Context<Self>) {
        let locale = self.locale;
        if let Some(stepping) = self.stepping_mut()
            && at < stepping.rows.len()
        {
            stepping.chosen = Some(at);
            stepping.touched = true;
            stepping.open_table(locale, w, c);
            c.notify();
        }
    }

    /// The arrows go through the values as they are listed.
    fn step_value_key(&mut self, key: &str, w: &mut Window, c: &mut Context<Self>) -> bool {
        let Some(active) = self.in_memory.as_ref().and_then(|it| it.active.as_ref()) else {
            return false;
        };
        let Some(stepping) = &active.stepping else {
            return false;
        };
        let in_round = self.step_round(active, stepping).is_some();
        let listed = self.listed(stepping, in_round).into_iter();
        let listed: Vec<_> = listed.flat_map(|(_, rows)| rows).collect();
        let Some(last) = listed.len().checked_sub(1) else {
            return false;
        };
        let now = { stepping.chosen }.and_then(|at| listed.iter().position(|one| *one == at));
        let at = match (key, now) {
            ("down", Some(at)) => (at + 1).min(last),
            ("up", Some(at)) => at.saturating_sub(1),
            ("home" | "down" | "up", _) => 0,
            ("end", _) => last,
            _ => return false,
        };
        self.choose_step_value(listed[at], w, c);
        true
    }

    /// In place of Run while the run waits: one step, or up to the next mark.
    pub(in crate::studio) fn stepping_buttons(
        &self,
        (height, words, keys): (f32, bool, bool),
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<Div> {
        let active = self.in_memory.as_ref()?.active.as_ref()?;
        let stepping = active.stepping.as_ref().filter(|_| active.shows_stop())?;
        let locale = self.locale;
        let button = |id: &'static str, (label, key): (Msg, &'static str), icon: Icon, main| {
            let label = locale.label(label);
            let ink = if main { theme.on_run } else { theme.ink };
            let quiet = if main { theme.on_run } else { theme.muted };
            button_base(theme, id)
                .debug_selector(move || id.into())
                .aria_label(label)
                .aria_keyshortcuts(key)
                .tooltip(commands::tip(theme, &format!("{label} · {key}")))
                .h(px(height))
                .flex_none()
                .justify_center()
                .gap(px(6.))
                .when_else(
                    words,
                    |button| button.px(px(metrics::SPACE_12)),
                    |button| button.w(px(TINY_SLOT_WIDTH)),
                )
                .text_color(rgb(ink))
                .when_else(
                    main,
                    |button| {
                        button
                            .bg(rgb(theme.run))
                            .hover(move |it| it.bg(rgb(theme.run_hover)))
                            .active(move |it| it.bg(rgb(theme.run_pressed())))
                            .font_weight(FontWeight::SEMIBOLD)
                    },
                    |button| {
                        button
                            .bg(rgb(theme.workspace))
                            .border_1()
                            .border_color(rgb(theme.border))
                            .hover(move |it| it.bg(rgb(theme.hover)))
                    },
                )
                .child(icon.glyph(ink))
                .when(words, |button| button.child(label))
                .when(words && keys, |button| {
                    button.child(
                        div()
                            .text_size(px(metrics::CAPTION))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(gpui::Hsla::from(rgb(quiet)).opacity(0.8))
                            .child(key),
                    )
                })
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
        };
        let next = button("run-next-step", (NEXT, "F10"), Icon::StepOver, true);
        let next = next.track_focus(&stepping.next);
        let go_on = button("run-go-on", (GO_ON, "F5"), Icon::Start, false);
        let go_on = go_on.track_focus(&stepping.go_on);
        let paused = ExecutionStatus::Paused.label(locale);
        Some(
            div()
                .id("toolbar-paused")
                .debug_selector(|| "toolbar-paused".into())
                .role(Role::Group)
                .aria_label(paused)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .child(pressed(next, c, |s, w, c| s.step_on(false, w, c)))
                .child(pressed(go_on, c, |s, w, c| s.step_on(true, w, c))),
        )
        .map(|group| div().flex_none().child(group))
    }

    /// In place of the list of steps, while the run waits for the user.
    pub(super) fn stepping_view(
        &self,
        active: &Active,
        (line, tall): (bool, bool),
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let stepping = active.stepping.as_ref().filter(|_| active.shows_stop())?;
        let locale = self.locale;
        let say = |words: Msg| locale.label(words);
        let parts = Parts::new(theme, Density::Compact);
        let waits = stepping.waits_before().is_some();
        let words = match (waits, locale) {
            (true, Locale::En) => format!("Waiting before {}", stepping.title),
            (true, Locale::Vi) => format!("Đang chờ trước {}", stepping.title),
            (false, Locale::En) => format!("Running {}", stepping.title),
            (false, Locale::Vi) => format!("Đang chạy {}", stepping.title),
        };
        let number = match locale {
            Locale::En => format!("Step {}", stepping.number),
            Locale::Vi => format!("Bước {}", stepping.number),
        };
        let short = match (waits, locale) {
            (true, Locale::En) => format!("Stopped before step {}", stepping.number),
            (true, Locale::Vi) => format!("Đang dừng trước bước {}", stepping.number),
            (false, Locale::En) => format!("Running step {}", stepping.number),
            (false, Locale::Vi) => format!("Đang chạy bước {}", stepping.number),
        };
        let round = self.step_round(active, stepping);
        let with_round = |words: String| match &round {
            Some(round) => format!("{words} · {round}"),
            None => words,
        };
        let (place, short) = (with_round(number), with_round(short));
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .min_w_0()
            .min_h(px(adaptive::PANEL_HEAD))
            .px_3()
            .map(|head| {
                if tall {
                    head.pt_3().pb_1()
                } else {
                    head.py_1()
                }
            })
            .child(
                div()
                    .id("run-stepping-status")
                    .debug_selector(|| "run-stepping-status".into())
                    .role(Role::Status)
                    .aria_label(format!("{words}. {place}"))
                    .flex_1()
                    .min_w_0()
                    .when(line, |status| status.flex().items_baseline().gap_2())
                    .child(
                        div()
                            .truncate()
                            .text_size(px(metrics::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(stepping.title.clone()),
                    )
                    .child(parts.caption(short).flex_none()),
            );
        let view = div()
            .id("run-stepping")
            .debug_selector(|| "run-stepping".into())
            .role(Role::Group)
            .aria_label(say(Msg::Source("Step by step", "Chạy từng bước")))
            .occlude()
            .flex()
            .flex_col()
            .map(|view| match tall {
                // As high as what it says.
                true => view.w_full().max_h_full().shadow(theme.floats()),
                false => view.size_full(),
            })
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(rgb(theme.workspace))
            .rounded(px(metrics::CARD_RADIUS))
            .child(head);
        Some(view.when(!line, |view| {
            view.child(self.step_values(stepping, round.is_some(), theme, c))
        }))
    }

    /// Which round of the loops around the step this is.
    fn step_round(&self, active: &Active, stepping: &Stepping) -> Option<String> {
        let (draft, stop) = self.document.editable().zip(stepping.stop.as_ref())?;
        // The loop itself has no round yet when the run waits before it.
        let mut loops = loop_progress::loops_around(draft, &stop.node);
        loops.retain(|id| *id != stop.node);
        loop_progress::text(&active.progress.loops.of(&loops), self.locale)
    }

    /// The values that the panel tells, in parts with a heading. What stands on
    /// the canvas is not here.
    fn listed(&self, stepping: &Stepping, in_round: bool) -> Vec<(String, Vec<usize>)> {
        let say = |en, vi| self.locale.label(Msg::Source(en, vi)).to_owned();
        let node = { self.document.editable() }
            .zip(stepping.stop.as_ref())
            .and_then(|(draft, stop)| draft.node(&stop.node));
        let takes = node.map(reads).unwrap_or_default();
        let made = match (&stepping.behind, self.locale) {
            (Behind::Done(title), Locale::En) => format!("Just done: {title}"),
            (Behind::Done(title), Locale::Vi) => format!("Vừa xong: {title}"),
            _ => say("New", "Mới"),
        };
        let mut parts = vec![
            (say("Goes into this step", "Đi vào bước này"), Vec::new()),
            (
                say("Changed in this round", "Đã đổi trong vòng này"),
                Vec::new(),
            ),
            (made, Vec::new()),
            (say("Also there now", "Cũng đang có"), Vec::new()),
        ];
        let drawn = stepping.scene.drawn();
        for (at, row) in stepping.rows.iter().enumerate() {
            if drawn.contains(&row.id) {
                continue;
            }
            let part = match &row.new {
                _ if takes.contains(&row.id) => 0,
                _ if in_round && row.was.is_some() => 1,
                Some(_) => 2,
                None => 3,
            };
            parts[part].1.push(at);
        }
        // As the step takes them: the left table before the right one.
        let place = |at: &usize| takes.iter().position(|id| *id == stepping.rows[*at].id);
        parts[0].1.sort_by_key(place);
        parts.retain(|(_, rows)| !rows.is_empty());
        parts
    }

    fn step_values(
        &self,
        stepping: &Stepping,
        in_round: bool,
        theme: Theme,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let listed = self.listed(stepping, in_round);
        let failed = match (&stepping.behind, locale) {
            (Behind::Failed(title), Locale::En) => {
                Some(format!("{title} failed. The Try goes on."))
            }
            (Behind::Failed(title), Locale::Vi) => {
                Some(format!("{title} bị lỗi. Khối Thử đi tiếp."))
            }
            _ => None,
        };
        let on_canvas = stepping.scene.holds();
        let first = matches!(stepping.behind, Behind::Nothing) && stepping.waits_before().is_some();
        let empty = first.then(|| match (locale, on_canvas) {
            (Locale::En, true) => format!("Press Next step to run {}.", stepping.title),
            (Locale::Vi, true) => format!("Nhấn Bước tiếp để chạy {}.", stepping.title),
            (Locale::En, false) => format!(
                "Press Next step to run {0}. Its result will show here.",
                stepping.title
            ),
            (Locale::Vi, false) => format!(
                "Nhấn Bước tiếp để chạy {0}. Kết quả sẽ hiện ở đây.",
                stepping.title
            ),
        });
        let inputs = stepping
            .waits_before()
            // The card says it.
            .filter(|_| first && !on_canvas)
            .and_then(|id| {
                let draft = self.document.editable()?;
                let node = draft.node(id)?;
                // Use the spoken form, which omits even the file name.
                let names = flowchart_node_output::uses(draft, node, locale)
                    .map(|(_, spoken)| spoken)
                    .unwrap_or_else(|| {
                        reads(node)
                            .iter()
                            .filter_map(|id| stepping.names.get(id).map(String::as_str))
                            .collect::<Vec<_>>()
                            .join(", ")
                    });
                (!names.is_empty()).then(|| format!("{}: {names}", say("Inputs", "Đầu vào")))
            });
        let heading = |words: String| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .min_w_0()
                .h(px(28.))
                .px_1()
                .text_size(px(metrics::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.muted))
                .child(div().min_w_0().truncate().child(words))
        };
        let listed = listed.into_iter().flat_map(|(title, rows)| {
            let rows = rows.into_iter();
            let rows = rows.map(|at| self.step_value(stepping, at, theme, c));
            std::iter::once(heading(title)).chain(rows)
        });
        let listed: Vec<_> = listed.collect();
        div()
            .id("run-step-values")
            .debug_selector(|| "run-step-values".into())
            .role(Role::List)
            .aria_label(say("Values now", "Các giá trị lúc này"))
            .track_focus(&stepping.list)
            .focus_visible(move |style| theme.focus_ring(style))
            .flex()
            .flex_col()
            .flex_initial()
            .min_h_0()
            .mx_2()
            .mb_2()
            .rounded(px(metrics::CONTROL_RADIUS))
            .overflow_y_scroll()
            .track_scroll(&stepping.scroll)
            .on_key_down(c.listener(|s, event: &KeyDownEvent, w, c| {
                let held = s.stepping_mut().is_some_and(|it| it.list.is_focused(w));
                if held
                    && event.keystroke.modifiers == Modifiers::default()
                    && s.step_value_key(&event.keystroke.key, w, c)
                {
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .children(inputs.map(|words| {
                heading(words.clone())
                    .id("run-step-inputs")
                    .role(Role::Label)
                    .aria_label(words)
            }))
            .children(failed.map(heading))
            .children(empty.map(|empty| {
                parts
                    .note(empty.clone())
                    .id("run-step-guidance")
                    .role(Role::Label)
                    .aria_label(empty)
                    .flex_none()
                    .px_1()
                    .pb_2()
            }))
            .children(listed)
    }

    fn step_value(&self, stepping: &Stepping, at: usize, theme: Theme, c: &Context<Self>) -> Div {
        let row = &stepping.rows[at];
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let chosen = stepping.chosen == Some(at);
        let badge = row.new.as_ref().map(|old| match old {
            Some(_) => say("Changed", "Đã đổi"),
            None => say("New", "Mới"),
        });
        let mut name = row.name.clone();
        for more in [&row.seen.said(locale), badge.unwrap_or_default()] {
            if !more.is_empty() {
                name.push_str(". ");
                name.push_str(more);
            }
        }
        let whole = match &row.seen {
            Seen::Table { .. } => false,
            Seen::Hidden => true,
            Seen::Text { text, .. } => {
                let letters = row.name.chars().count() + text.chars().count();
                letters <= WHOLE_LETTERS && !text.contains('\n')
            }
        };
        // A short value is not told twice.
        let opens = chosen && !whole;
        let selector = format!("run-step-value-{}", row.id.as_str());
        let line = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::ListItem)
            .aria_label(name)
            .aria_selected(chosen)
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .min_w_0()
            .h(px(metrics::ROW_COMPACT))
            .px_1()
            .rounded(px(metrics::CONTROL_RADIUS))
            .hover(move |row| row.bg(rgb(theme.hover)))
            .when(chosen, |row| {
                row.when(opens || stepping.touched, |row| {
                    row.bg(rgb(theme.selection))
                })
                .aria_active_descendant()
            })
            .child(row.seen.icon().glyph(theme.muted).flex_none())
            .child(
                div()
                    .flex_initial()
                    .min_w(px(60.))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(row.name.clone()),
            )
            .child(
                match row
                    .was
                    .as_ref()
                    .or(row.new.as_ref().and_then(Option::as_ref))
                {
                    // From what to what, where both have room.
                    Some(old) if !matches!(row.seen, Seen::Hidden) => div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(6.))
                        .child(parts.caption(old.line(locale)).min_w_0().truncate())
                        .child(parts.caption("→").flex_none())
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(metrics::CAPTION))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(row.seen.line(locale)),
                        ),
                    _ => parts.caption(row.seen.line(locale)).flex_1(),
                },
            )
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(c.listener(move |s, _, w, c| s.choose_step_value(at, w, c)));
        let open = opens.then(|| {
            let open = div()
                .flex()
                .flex_col()
                .flex_none()
                .min_w_0()
                .gap_1()
                .px_1()
                .pt_1()
                .pb_2();
            let open = match (&row.seen, &stepping.table) {
                (Seen::Table { .. }, Some(table)) => open.child(
                    div()
                        .debug_selector(|| "run-step-rows".into())
                        .h(px(ROWS_HEIGHT))
                        .child(table.view(&row.name, c)),
                ),
                (Seen::Table { .. }, None) => {
                    open.child(parts.note(say("It has no columns.", "Bảng không có cột.")))
                }
                (Seen::Hidden, _) => open,
                (Seen::Text { .. }, _) if whole => open,
                (Seen::Text { text, .. }, _) => open.child(
                    div()
                        .debug_selector(|| "run-step-text".into())
                        .min_w_0()
                        .whitespace_normal()
                        .child(text.clone()),
                ),
            };
            let more = match &row.seen {
                Seen::Table {
                    rows,
                    columns,
                    names,
                    first,
                } => {
                    let few = results::first_rows_words(first.len(), *rows, locale);
                    let some = (names.len() < *columns).then(|| match locale {
                        Locale::En => format!("{} of {columns} columns", names.len()),
                        Locale::Vi => format!("{} trong {columns} cột", names.len()),
                    });
                    Some(match some {
                        Some(some) => format!("{few}, {some}"),
                        None => few,
                    })
                }
                Seen::Text { .. } | Seen::Hidden => None,
            };
            let before = row.new.as_ref().and_then(Option::as_ref);
            let before =
                before.map(|old| format!("{}: {}", say("Before", "Trước đó"), old.line(locale)));
            open.children(more.map(|more| parts.note(more)))
                .children(before.map(|before| {
                    div()
                        .debug_selector(|| "run-step-before".into())
                        .child(parts.note(before))
                }))
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            .child(line)
            .children(open)
    }
}

impl Active {
    /// The run waits, or it will again after this step.
    pub(super) fn shows_stop(&self) -> bool {
        !self.requested_stop
            && !self.disconnected
            && self.stepping.as_ref().is_some_and(Stepping::shows)
    }

    /// The step before which the run waits now.
    pub(super) fn waits_before(&self) -> Option<&Id> {
        let stepping = self.stepping.as_ref().filter(|_| self.shows_stop())?;
        stepping.waits_before()
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "stepping_test.rs"]
mod tests;
