//! Step by step: the run waits before every step, so that the user can look at
//! what is there now and then let it go on. The worker copies the start of every
//! value when it stops; nothing here can change a value or run a step again.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use crate::ui::rows::{Cells, RowsView};
use lensweft_runtime::runtime_v1::{Halt, Held, ShortText, Stepper};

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
const GO_ON: Msg = Msg::Source("Run the rest", "Chạy phần còn lại");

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
    fn of(halt: &Halt<'_>, id: &Id, locale: Locale) -> Option<Self> {
        let value = halt.value(id)?;
        if let Value::Table(table) = value {
            let few = halt.first_rows(id)?;
            return Some(Self::Table {
                rows: table.rows().len(),
                columns: table.columns().len(),
                names: few.columns.iter().map(cut).collect(),
                first: few
                    .rows
                    .iter()
                    .map(|row| row.iter().map(cut).collect())
                    .collect(),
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
        }
    }

    /// One line for the list.
    fn line(&self, locale: Locale) -> String {
        match self {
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
}

#[derive(Default)]
struct Shared {
    stop: Option<Arc<Stop>>,
    /// How many stops there were, and how many of them the user let go.
    number: usize,
    passed: usize,
    /// The user wants no more stops.
    free: bool,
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
    variables: Vec<Id>,
    locale: Locale,
}

struct Waiting {
    gate: Gate,
    number: usize,
}

impl Stepper for Walker {
    fn before(&self, halt: Halt<'_>) -> Option<Box<dyn Held>> {
        if self.gate.with(|shared| shared.free) {
            return None;
        }
        let values = self.variables.iter().filter_map(|id| {
            let seen = Seen::of(&halt, id, self.locale)?;
            Some((id.clone(), seen))
        });
        let values = values.collect();
        let number = self.gate.with(|shared| {
            shared.number += 1;
            shared.stop = Some(Arc::new(Stop {
                number: shared.number,
                node: halt.node.clone(),
                done: halt.done.cloned(),
                values,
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
        self.gate
            .with(|shared| shared.free || shared.passed >= number)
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
    Into(String),
    Failed(String),
}

/// One value at a stop.
struct Row {
    id: Id,
    name: String,
    seen: Seen,
    /// The last step gave it. With what was there before, if anything was.
    new: Option<Option<Seen>>,
}

/// The user's side.
pub(super) struct Stepping {
    gate: Gate,
    names: HashMap<Id, String>,
    /// The last stop. It stays on the screen until the next one.
    stop: Option<Arc<Stop>>,
    title: String,
    number: usize,
    behind: Behind,
    rows: Vec<Row>,
    chosen: Option<usize>,
    table: Option<RowsView>,
    /// When the user let the run go on from `stop`.
    left: Option<Instant>,
    slow: bool,
    free: bool,
    next: FocusHandle,
    go_on: FocusHandle,
    list: FocusHandle,
    scroll: ScrollHandle,
}

impl Stepping {
    pub(super) fn new(names: HashMap<Id, String>, c: &App) -> Self {
        Self {
            gate: Gate::default(),
            names,
            stop: None,
            title: String::new(),
            number: 0,
            behind: Behind::Nothing,
            rows: Vec::new(),
            chosen: None,
            table: None,
            left: None,
            slow: false,
            free: false,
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
        Walker {
            gate: self.gate.clone(),
            variables: variables.map(|variable| variable.id.clone()).collect(),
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
        self.stop.is_some() && !self.free
    }

    pub(super) fn stops(&self) -> [FocusHandle; 3] {
        [self.next.clone(), self.go_on.clone(), self.list.clone()]
    }

    /// A stop that the user has not seen, up to the one with the number `told`.
    fn arrived(&self, told: usize) -> Option<Arc<Stop>> {
        let stop = self.gate.with(|shared| shared.stop.clone())?;
        let seen = self.stop.as_ref().map_or(0, |seen| seen.number);
        (stop.number > seen && stop.number <= told && !self.free).then_some(stop)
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
        self.behind = match &self.stop {
            None => Behind::Nothing,
            Some(last) if failed => Behind::Failed(title(&last.node)),
            Some(last) if around(draft, &last.node, &stop.node) => Behind::Into(title(&last.node)),
            Some(last) => Behind::Done(title(&last.node)),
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
        // Retain the snapshot for the next comparison, but never present
        // pre-existing inputs as results before the first operation.
        let mut rows: Vec<_> = stop
            .values
            .iter()
            .filter(|_| !matches!(self.behind, Behind::Nothing))
            .map(|(id, seen)| {
                let old = before(id);
                let new = gave.contains(&id) || old != Some(seen);
                Row {
                    id: id.clone(),
                    name: self.names.get(id).cloned().unwrap_or_default(),
                    seen: seen.clone(),
                    new: new.then(|| old.filter(|old| *old != seen).cloned()),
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
        self.chosen = { rows.iter().position(table) }
            .or_else(|| rows.iter().position(new))
            .or_else(|| rows.iter().position(|row| Some(&row.id) == kept.as_ref()));
        self.title = title(&stop.node);
        self.number = step_number(draft.document().body(), &stop.node).unwrap_or_default();
        self.rows = rows;
        self.stop = Some(stop);
        self.left = None;
        self.slow = false;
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

    fn let_go(&mut self, free: bool, now: Instant) -> bool {
        let Some(stop) = self.stop.as_ref().filter(|_| self.left.is_none()) else {
            return false;
        };
        let number = stop.number;
        self.gate.with(|shared| {
            shared.passed = number;
            shared.free |= free;
        });
        self.left = Some(now);
        self.free |= free;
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
        let first = stepping.stop.is_none();
        let last = stepping.stop.as_ref().map(|stop| &stop.node);
        let failed =
            last.is_some_and(|id| active.progress.stage(id) == Some(progress::Stage::Failed));
        stepping.take(stop, draft, failed, locale);
        stepping.open_table(locale, w, c);
        if first {
            w.focus(&stepping.next, c);
        }
        camera::after_designer_layout(w, c, |s, w, _| s.reveal_held_step(w));
        true
    }

    /// Next step, or without `free` the rest of the run without a stop.
    pub(super) fn step_on(&mut self, free: bool, w: &mut Window, c: &mut Context<Self>) {
        let now = c.background_executor().now();
        if !w.is_window_active() || !self.stepping_shows() {
            return;
        }
        if self
            .stepping_mut()
            .is_some_and(|stepping| stepping.let_go(free, now))
        {
            if free {
                // Its buttons go away.
                w.focus(&self.runtime_run_trigger.clone(), c);
            }
            c.notify();
        }
    }

    /// Read the current gate again after layout. Stop or advance may have
    /// retired the previous card while the viewport was changing.
    pub(in crate::studio) fn reveal_held_step(&self, w: &mut Window) {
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
            stepping.open_table(locale, w, c);
            c.notify();
        }
    }

    fn step_value_key(&mut self, key: &str, w: &mut Window, c: &mut Context<Self>) -> bool {
        let Some(stepping) = self.stepping_mut() else {
            return false;
        };
        let Some(last) = stepping.rows.len().checked_sub(1) else {
            return false;
        };
        let at = match (key, stepping.chosen) {
            ("down", Some(at)) => (at + 1).min(last),
            ("up", Some(at)) => at.saturating_sub(1),
            ("home" | "down" | "up", _) => 0,
            ("end", _) => last,
            _ => return false,
        };
        self.choose_step_value(at, w, c);
        true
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
        let stop = stepping.stop.as_ref()?;
        let rounds = self.document.editable().map(|draft| {
            // The loop itself has no round yet when the run waits before it.
            let mut loops = loop_progress::loops_around(draft, &stop.node);
            loops.retain(|id| *id != stop.node);
            active.progress.loops.of(&loops)
        });
        let round = rounds.and_then(|rounds| loop_progress::text(&rounds, locale));
        let place = match round {
            Some(round) => format!("{number} · {round}"),
            None => number,
        };
        let disc = match waits {
            true => run_rows::disc(Icon::Pause, theme.accent),
            false => run_rows::disc(Icon::Clock, theme.accent),
        };
        let button = |id: &'static str, kind, words: Msg, icon, focus: &FocusHandle| {
            parts
                .button(id, kind, say(words), icon)
                .debug_selector(move || id.into())
                .flex_none()
                .track_focus(focus)
        };
        let next = button(
            "run-next-step",
            Button::Primary,
            NEXT,
            Some(Icon::StepOver),
            &stepping.next,
        )
        .aria_keyshortcuts("F10")
        .tooltip(commands::tip(theme, &format!("{} · F10", say(NEXT))));
        let next = pressed(next, c, |s, w, c| s.step_on(false, w, c));
        let go_on = button(
            "run-go-on",
            Button::Secondary,
            GO_ON,
            Some(Icon::Start),
            &stepping.go_on,
        )
        .tooltip(commands::tip(
            theme,
            say(Msg::Source(
                "Run the rest without waiting",
                "Chạy hết phần còn lại, không chờ nữa",
            )),
        ));
        let go_on = pressed(go_on, c, |s, w, c| s.step_on(true, w, c));
        let buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(next)
            .child(go_on);
        // Beside the flowchart there is a row for the buttons. Elsewhere the
        // height is short and the width is not.
        let (above, below) = match tall {
            true => (None, Some(buttons.px_3().pb_3())),
            false => (Some(buttons), None),
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .min_w_0()
            .min_h(px(adaptive::PANEL_HEAD))
            .px_3()
            .py_1()
            .child(disc)
            .child(
                div()
                    .id("run-stepping-status")
                    .debug_selector(|| "run-stepping-status".into())
                    .role(Role::Status)
                    .aria_label(format!("{words}. {place}"))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(metrics::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if waits && !tall {
                                stepping.title.clone()
                            } else {
                                words
                            }),
                    )
                    .when(!line, |status| status.child(parts.caption(place))),
            )
            .children(above);
        let view = div()
            .id("run-stepping")
            .debug_selector(|| "run-stepping".into())
            .role(Role::Group)
            .aria_label(say(Msg::Source("Step by step", "Chạy từng bước")))
            .occlude()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(rgb(theme.workspace))
            .rounded(px(metrics::CARD_RADIUS))
            .child(head)
            .children(below);
        Some(view.when(!line, |view| {
            view.child(self.step_values(stepping, theme, c))
        }))
    }

    fn step_values(&self, stepping: &Stepping, theme: Theme, c: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let fresh = stepping.rows.iter().filter(|row| row.new.is_some()).count();
        let behind = match (&stepping.behind, locale) {
            (Behind::Nothing, _) => None,
            (Behind::Done(title), Locale::En) => Some(format!("Just done: {title}")),
            (Behind::Done(title), Locale::Vi) => Some(format!("Vừa xong: {title}")),
            (Behind::Into(title), Locale::En) => Some(format!("Now inside {title}")),
            (Behind::Into(title), Locale::Vi) => Some(format!("Đang ở trong {title}")),
            (Behind::Failed(title), Locale::En) => {
                Some(format!("{title} failed. The Try goes on."))
            }
            (Behind::Failed(title), Locale::Vi) => {
                Some(format!("{title} bị lỗi. Khối Thử đi tiếp."))
            }
        };
        let empty = match stepping.behind {
            _ if fresh > 0 => None,
            Behind::Nothing if stepping.waits_before().is_some() => Some(match locale {
                Locale::En => format!(
                    "Press Next step to run {0}. Its result will show here.",
                    stepping.title
                ),
                Locale::Vi => format!(
                    "Nhấn Bước tiếp để chạy {0}. Kết quả sẽ hiện ở đây.",
                    stepping.title
                ),
            }),
            Behind::Done(_) => {
                Some(say("It gave no value.", "Bước này không trả về giá trị.").to_owned())
            }
            Behind::Nothing | Behind::Into(_) | Behind::Failed(_) => None,
        };
        let inputs = stepping
            .waits_before()
            .filter(|_| matches!(stepping.behind, Behind::Nothing))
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
                .px_2()
                .text_size(px(metrics::CAPTION))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.muted))
                .child(div().min_w_0().truncate().child(words))
        };
        let rest = (fresh < stepping.rows.len())
            .then(|| heading(say("Values from before", "Giá trị có từ trước").to_owned()));
        let mut rows = stepping
            .rows
            .iter()
            .enumerate()
            .map(|(at, row)| self.step_value(stepping, at, row, theme, c));
        let new: Vec<_> = rows.by_ref().take(fresh).collect();
        div()
            .id("run-step-values")
            .debug_selector(|| "run-step-values".into())
            .role(Role::List)
            .aria_label(say("Values now", "Các giá trị lúc này"))
            .track_focus(&stepping.list)
            .focus_visible(move |style| theme.focus_ring(style))
            .flex()
            .flex_col()
            .flex_1()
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
            .children(behind.map(heading))
            .children(empty.map(|empty| {
                parts
                    .note(empty.clone())
                    .id("run-step-guidance")
                    .role(Role::Label)
                    .aria_label(empty)
                    .flex_none()
                    .px_2()
                    .pb_2()
            }))
            .children(new)
            .children(rest)
            .children(rows)
    }

    fn step_value(
        &self,
        stepping: &Stepping,
        at: usize,
        row: &Row,
        theme: Theme,
        c: &Context<Self>,
    ) -> Div {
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
            .px_2()
            .rounded(px(metrics::CONTROL_RADIUS))
            .hover(move |row| row.bg(rgb(theme.hover)))
            .when(chosen, |row| {
                row.bg(rgb(theme.selection)).aria_active_descendant()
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
            .child(parts.caption(row.seen.line(locale)).flex_1())
            .children(badge.map(|badge| run_rows::badge(theme, badge, theme.accent)))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(c.listener(move |s, _, w, c| s.choose_step_value(at, w, c)));
        let whole = match &row.seen {
            Seen::Table { .. } => false,
            Seen::Text { text, .. } => {
                let letters = row.name.chars().count() + text.chars().count();
                letters <= WHOLE_LETTERS && !text.contains('\n')
            }
        };
        // A short value is not told twice. What was there before still is.
        let changed = matches!(row.new, Some(Some(_)));
        let open = (chosen && (!whole || changed)).then(|| {
            let open = div()
                .flex()
                .flex_col()
                .flex_none()
                .min_w_0()
                .gap_1()
                .px_2()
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
                Seen::Text { .. } => None,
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
