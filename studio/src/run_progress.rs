//! A run that is on: the steps of the workflow, the one that runs now, and for
//! how long the run has been on. It says only what the run has reported, never
//! a value and never a guess.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use crate::workbench::{Mode, Side};
use lensweft_editor::{Branch, WorkflowDocument};

/// A run that ends sooner shows only what it gave, so nothing blinks.
const SHOWN_AFTER: Duration = Duration::from_millis(300);
/// Enough for a workflow that people read. The rest is told by its number.
const MAX_LINES: usize = 256;

/// One step, as the workflow was when the run began.
struct Line {
    id: Id,
    title: String,
    number: usize,
    is_loop: bool,
    /// The loops around it, the outermost first.
    loops: Vec<Id>,
    /// The conditions around it, the branch it stands in, and how many of its
    /// loops are around the condition too.
    arms: Vec<(Id, Branch, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Waiting,
    Now,
    Done,
    /// The condition around it took the other branch.
    NotNeeded,
    /// It failed inside a Try, which goes on with the other steps.
    Failed,
    /// The run is lost, so nobody knows what became of the step.
    Unknown,
}

pub(super) const FAILED: Msg = Msg::Source("Failed in Try", "Lỗi trong Thử");

impl Stage {
    pub(super) fn label(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Waiting => Msg::Source("Waiting", "Đang chờ"),
            Self::Now => Msg::Source("Running", "Đang chạy"),
            Self::Done => Msg::Source("Completed", "Đã xong"),
            Self::NotNeeded => Msg::Source("Not needed", "Không cần chạy"),
            Self::Failed => FAILED,
            Self::Unknown => Msg::Source("Not known", "Không rõ"),
        })
    }
}

pub(super) struct Progress {
    lines: Vec<Line>,
    /// How many steps the list leaves out.
    more: usize,
    /// What each step reported last, and as which event of the run.
    reported: HashMap<Id, (usize, Phase)>,
    taken: HashMap<Id, (usize, Branch)>,
    /// The event with which each loop began its present round, and each Try its
    /// present attempt.
    rounds: HashMap<Id, usize>,
    attempts: HashMap<Id, (usize, usize)>,
    latest: Option<StepUpdate>,
    pub(super) loops: loop_progress::Position,
    seconds: u64,
    pub(super) shown: bool,
    list: FocusHandle,
    chosen: Option<usize>,
    scroll: ScrollHandle,
    /// The list goes along with the run until the user moves in it.
    follows: bool,
}

/// `part`: only these steps can run. The others keep their numbers.
fn lines(draft: &Draft, part: Option<&WorkflowDocument>, locale: Locale) -> (Vec<Line>, usize) {
    struct Walk<'a> {
        draft: &'a Draft,
        locale: Locale,
        part: Option<&'a WorkflowDocument>,
        lines: Vec<Line>,
        count: usize,
        kept: usize,
    }
    impl Walk<'_> {
        fn nodes(&mut self, nodes: &[Node], loops: &[Id], arms: &[(Id, Branch, usize)]) {
            for node in nodes {
                self.count += 1;
                let is_loop = matches!(node, Node::ForEach { .. });
                let runs = self.part.is_none_or(|part| part.has_step(node.id()));
                self.kept += usize::from(runs);
                if runs && self.lines.len() < MAX_LINES {
                    self.lines.push(Line {
                        id: node.id().clone(),
                        title: self.draft.localized_title(node, self.locale).to_owned(),
                        number: self.count,
                        is_loop,
                        loops: loops.to_vec(),
                        arms: arms.to_vec(),
                    });
                }
                for (branch, nodes) in node.arms() {
                    let (mut loops, mut arms) = (loops.to_vec(), arms.to_vec());
                    if !is_loop {
                        arms.push((node.id().clone(), branch, loops.len()));
                    }
                    // An attempt begins its steps again, as a round does.
                    if is_loop || branch == Branch::Try {
                        loops.push(node.id().clone());
                    }
                    self.nodes(nodes, &loops, &arms);
                }
            }
        }
    }
    let mut walk = Walk {
        draft,
        locale,
        part,
        lines: Vec::new(),
        count: 0,
        kept: 0,
    };
    walk.nodes(draft.document().body(), &[], &[]);
    let more = walk.kept - walk.lines.len();
    (walk.lines, more)
}

impl Progress {
    pub(super) fn new(
        draft: &Draft,
        part: Option<&WorkflowDocument>,
        locale: Locale,
        c: &App,
    ) -> Self {
        let (lines, more) = lines(draft, part, locale);
        Self {
            lines,
            more,
            reported: HashMap::new(),
            taken: HashMap::new(),
            rounds: HashMap::new(),
            attempts: HashMap::new(),
            latest: None,
            loops: loop_progress::Position::default(),
            seconds: 0,
            shown: false,
            list: c.focus_handle().tab_stop(true),
            chosen: None,
            scroll: ScrollHandle::new(),
            follows: true,
        }
    }

    pub(super) fn latest(&self) -> Option<&StepUpdate> {
        self.latest.as_ref()
    }

    pub(super) fn observe(&mut self, update: StepUpdate) {
        let (node, ordinal) = (&update.event.node, update.ordinal);
        self.loops.observe(&update.event);
        match update.event.phase {
            Phase::Selected(branch) => {
                self.taken.insert(node.clone(), (ordinal, branch));
            }
            Phase::Started | Phase::Iteration { .. } => {
                self.rounds.insert(node.clone(), ordinal);
            }
            Phase::Attempt { number, total } => {
                self.rounds.insert(node.clone(), ordinal);
                self.attempts.insert(node.clone(), (number, total));
            }
            Phase::Completed | Phase::WebPage { .. } => {}
        }
        self.reported
            .insert(node.clone(), (ordinal, update.event.phase));
        let moved = self.latest.as_ref().is_none_or(|l| l.event.node != *node);
        if moved && self.follows {
            let at = self.lines.iter().position(|line| line.id == *node);
            self.scroll.scroll_to_item(at.unwrap_or_default());
        }
        self.latest = Some(update);
    }

    pub(super) fn time(&self) -> String {
        clock(self.seconds)
    }

    /// Every step on the way has reported its end, so only the report is left.
    pub(super) fn ended(&self) -> bool {
        let last = self.lines.iter().rfind(|line| {
            // Of the lines in no loop and no branch.
            line.loops.is_empty() && line.arms.is_empty()
        });
        let last = last.filter(|_| self.more == 0);
        last.is_some_and(|line| self.line_stage(line) == Stage::Done)
    }

    /// The time that the panel says. True when it says another one now.
    pub(super) fn tick(&mut self, took: Duration, stopping: bool) -> bool {
        let shown = self.shown || stopping || took >= SHOWN_AFTER;
        let changed = shown != self.shown || took.as_secs() != self.seconds;
        (self.shown, self.seconds) = (shown, took.as_secs());
        changed
    }

    fn line_stage(&self, line: &Line) -> Stage {
        // What a loop said in an earlier round says nothing about this one.
        let round = |loops: &[Id]| {
            let rounds = loops.iter().filter_map(|id| self.rounds.get(id));
            rounds.max().copied().unwrap_or_default()
        };
        let since = round(&line.loops);
        let own = self.reported.get(&line.id).filter(|(at, _)| *at >= since);
        match own {
            Some((_, Phase::Completed)) => Stage::Done,
            // The Try around it has given up on this way since then.
            Some((at, _))
                if line.arms.iter().any(|(id, own, _)| {
                    let taken = self.taken.get(id).filter(|(taken, _)| taken > at);
                    *own == Branch::Try && taken.is_some()
                }) =>
            {
                Stage::Failed
            }
            Some(_) => Stage::Now,
            None => {
                let other = line.arms.iter().any(|(id, own, loops)| {
                    let since = round(&line.loops[..*loops]);
                    let taken = self.taken.get(id).filter(|(at, _)| *at >= since);
                    taken.is_some_and(|(_, branch)| branch != own)
                });
                // A loop that is over does not come back for it.
                let over = line.loops.iter().enumerate().any(|(at, id)| {
                    let since = round(&line.loops[..at]);
                    let own = self.reported.get(id).filter(|(at, _)| *at >= since);
                    matches!(own, Some((_, Phase::Completed)))
                });
                // Without an error nobody needs the steps for it.
                let fine = line.arms.iter().any(|(id, own, loops)| {
                    let since = round(&line.loops[..*loops]);
                    let around = self.reported.get(id).filter(|(at, _)| *at >= since);
                    *own == Branch::Catch && matches!(around, Some((_, Phase::Completed)))
                });
                match other || over || fine {
                    true => Stage::NotNeeded,
                    false => Stage::Waiting,
                }
            }
        }
    }

    pub(super) fn stage(&self, node: &Id) -> Option<Stage> {
        let line = self.lines.iter().find(|line| line.id == *node)?;
        Some(self.line_stage(line))
    }
}

/// "0:07", "12:30" or "1:02:03".
fn clock(seconds: u64) -> String {
    let (hours, minutes, rest) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{rest:02}"),
        _ => format!("{hours}:{minutes:02}:{rest:02}"),
    }
}

/// Where the progress of a run is.
#[derive(Clone, Copy, PartialEq)]
enum Room {
    /// In place of Properties, for a run that goes step by step.
    Beside,
    /// In place of Results, with the list of the steps.
    Below,
    /// In place of the line of Results. The steps have their marks above it.
    Line,
}

impl Studio {
    fn progress_room(&self, shell: &Shell) -> Option<Room> {
        let active = self.in_memory.as_ref()?.active.as_ref()?;
        if !active.progress.shown {
            return None;
        }
        Some(match shell.layout.results.h {
            _ if self.stepping_beside() => Room::Beside,
            height if height > crate::workbench::m::RESULTS_BAR => Room::Below,
            _ => Room::Line,
        })
    }

    /// The progress of a run is on the screen.
    pub(in crate::studio) fn progress_beside(&self) -> bool {
        self.in_memory
            .as_ref()
            .and_then(|panel| panel.active.as_ref())
            .is_some_and(|active| active.progress.shown)
    }

    /// Step by step has the place of Properties, where that is docked.
    pub(in crate::studio) fn stepping_beside(&self) -> bool {
        self.stepping_shows() && {
            let mut state = self.workbench.clone();
            state.drawer = None;
            let layout = state.solve_r4(self.last_width, self.last_height);
            !layout.focus && layout.panel(Side::Right).mode == Mode::Docked
        }
    }

    /// What there is to read or to press needs more than one line.
    pub(in crate::studio) fn run_needs_a_list(&self) -> bool {
        let active = self.in_memory.as_ref().and_then(|run| run.active.as_ref());
        active.is_some_and(|active| {
            active.disconnected
                || active.requested_stop
                || active.shows_stop() && !self.stepping_beside()
                || self.sheet.run_steps && !self.stepping_shows()
        })
    }

    /// What the list of the steps needs, with the line above it and the words
    /// below that. None: there is something to press as well.
    pub(in crate::studio) fn run_list_height(&self) -> Option<i32> {
        let panel = self.in_memory.as_ref()?;
        let active = panel.active.as_ref()?;
        if self.can_leave_lost_run() || active.shows_stop() {
            return None;
        }
        let rows = active.progress.lines.len() + usize::from(active.progress.more > 0);
        let note = panel.execution_status(self)?.detail(self.locale).is_some();
        let height = crate::workbench::m::RESULTS_BAR as f32
            + rows as f32 * 32.
            + if note { 28. } else { 0. }
            + 8.;
        Some((height as i32).max(120))
    }

    /// The line of a run that goes on opens the list of its steps.
    fn toggle_run_steps(&mut self, cx: &mut Context<Self>) {
        self.sheet.run_steps = !self.sheet.run_steps;
        cx.notify();
    }

    /// The workbench during a run: it can be seen and not edited.
    pub(super) fn running_view(
        &self,
        panel: &Panel,
        active: &Active,
        window: &Window,
        c: &Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let mut shell = self.measure_shell(window, c.text_scale_factor());
        // An open drawer would take the place of the list.
        shell.layout.drawer = None;
        let shown = self.stage(active, &shell, window, c);
        let room = self.progress_room(&shell).filter(|_| !self.run_on_page());
        let page = self.run_on_page();
        let gap = shell.layout.chrome.status;
        let below = shell.layout.results;
        let right = shell.layout.panel(Side::Right).size as f32;
        let actions = shell.layout.panel(Side::Left);
        let actions = match actions.mode {
            Mode::Docked => (actions.size + 2 * shell.layout.gutter) as f32,
            _ => 0.,
        };
        self.canvas_controls
            .borrow_mut()
            .values_mut()
            .for_each(|control| control.drawn = false);
        let place = div().absolute();
        let place = match room {
            Some(Room::Beside) => place
                .top_0()
                .bottom(px(shell.layout.below_canvas() as f32))
                .right(px(shell.layout.gutter as f32))
                .w(px(right)),
            None | Some(_) => place
                .bottom(px(gap as f32))
                .left(px(below.x as f32))
                .w(px(below.w as f32))
                .h(px(below.h as f32)),
        };
        let surface = room.map(|room| {
            place.child(TabPlace::Below.wrap(self.progress_view(
                panel,
                active,
                (room, shell.detail),
                theme,
                c,
            )))
        });
        // On the bar, Run cannot be pressed before the visit is over.
        let mut stops = Vec::new();
        stops.extend(
            self.toolbar_stop_available()
                .then(|| self.runtime_run_trigger.clone()),
        );
        match active.stepping.as_ref().filter(|_| self.stepping_shows()) {
            Some(stepping) => {
                let (before, after) = stepping.stops();
                stops.splice(..0, before);
                stops.extend(after);
            }
            None => stops.extend([
                self.sheet.bar.clone(),
                active.progress.list.clone(),
                panel.back.clone(),
            ]),
        }
        if self.sheet.results && active.stepping.is_none() {
            stops.extend(self.result_page_focus().cloned());
            stops.push(self.sheet.menus[results::results_menu::SheetMenu::View as usize].clone());
        }
        let still = |_: &gpui::MouseDownEvent, w: &mut Window, c: &mut App| {
            w.prevent_default();
            c.stop_propagation();
        };
        let values = shown.as_ref();
        let values = values.and_then(|shown| self.stop_on_canvas(active, shown, theme, c));
        let holds = shown.is_some();
        div()
            .id("runtime-v1-run-designer")
            .debug_selector(|| "runtime-v1-run-designer".into())
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(rgb(theme.ground))
            .text_color(rgb(theme.ink))
            .font_family(adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .capture_key_up(c.listener(Self::run_key_up))
            .capture_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                s.running_key(&stops, event, w, c);
            }))
            .child(self.shell_bar(&shell, theme, c))
            .when(active.web && !active.disconnected, |view| {
                view.child(
                    Parts::new(theme, Density::Compact)
                        .caption(self.locale.label(web_run::STOP_NOTICE))
                        .id("web-stop-notice")
                        .debug_selector(|| "web-stop-notice".into())
                        .flex_none()
                        .px_4()
                        .py_1()
                        .text_right()
                        .bg(rgb(theme.titlebar)),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.run_body(&shell, theme, window, c))
                    .child(
                        div()
                            .id("runtime-v1-readonly-designer-scrim")
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                c.listener(move |s, event: &gpui::MouseDownEvent, w, c| {
                                    still(event, w, c);
                                    if let Some(step) = s.stop_dot_at(event.position) {
                                        s.turn_mark(step, c);
                                    }
                                }),
                            )
                            .on_mouse_down(MouseButton::Right, still)
                            // Nothing can be changed, but it can be looked at.
                            .when(holds, |scrim| {
                                scrim.on_scroll(c.listener(|s, event: &gpui::ScrollEvent, _, c| {
                                    let by = event.delta.pixel_delta(px(40.));
                                    let by = match event.modifiers.shift && by.x == px(0.) {
                                        true => point(by.y, px(0.)),
                                        false => by,
                                    };
                                    s.move_held_canvas(by, c);
                                }))
                            })
                            // Actions cannot be used now, and looks like it.
                            .when(actions > 0. && !page && active.progress.shown, |scrim| {
                                let veil = gpui::Hsla::from(rgb(theme.ground)).opacity(0.55);
                                scrim.child(
                                    div().absolute().left_0().w(px(actions)).h_full().bg(veil),
                                )
                            })
                            .children(values),
                    )
                    .children(surface),
            )
            .into_any_element()
    }

    /// Tab stays with the controls of the run, and Stop has its key wherever
    /// the keyboard is.
    fn running_key(
        &mut self,
        stops: &[FocusHandle],
        event: &KeyDownEvent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let plain = key.modifiers == Modifiers::default();
        let shift = key.modifiers == Modifiers::shift();
        let stops: Vec<_> = stops.iter().filter(|stop| stop.is_rendered(w)).collect();
        let at = stops.iter().position(|stop| stop.is_focused(w));
        match key.key.as_str() {
            "f5" if shift => {
                if !event.is_held && w.is_window_active() {
                    self.stop_in_memory(w, c);
                }
            }
            "f10" if plain => self.step_key_in_run(w, c),
            "f5" if plain => self.go_on_key(w, c),
            "f9" if plain => {
                if !event.is_held {
                    self.mark_held_step(c);
                }
            }
            "escape" if plain && self.close_whole(w, c) => {}
            "escape" | "tab" if (plain || shift) && self.close_sheet_menu(w, c) => {}
            // The rows that are open have keys of their own.
            _ if self.whole_has_focus(w, c) && key.key != "tab" => return,
            // A press on Stop that lasts must not close what comes in its place.
            "enter" | "space" if event.is_held => {}
            "escape" if plain => {
                if !event.is_held {
                    self.leave_lost_run(w, c);
                }
            }
            "tab" if plain || shift => {
                let step = if shift { stops.len().max(1) - 1 } else { 1 };
                let next = at.map_or(0, |at| (at + step) % stops.len());
                if let Some(stop) = stops.get(next) {
                    w.focus(stop, c);
                }
            }
            // Only navigation in the read-only View menu passes through.
            _ if self.sheet.menu == Some(results::results_menu::SheetMenu::View)
                && self.sheet.entries.iter().any(|entry| entry.is_focused(w))
                && plain
                && matches!(
                    key.key.as_str(),
                    "enter" | "space" | "up" | "down" | "home" | "end"
                ) =>
            {
                return;
            }
            // A key of the locked workbench brings the keyboard back.
            _ if at.is_none() => {
                if let Some(stop) = stops.first() {
                    w.focus(stop, c);
                }
            }
            _ => return,
        }
        w.prevent_default();
        c.stop_propagation();
    }

    /// Stop was asked for, or the run is lost: there may never be a report, so
    /// the user can go without it.
    fn can_leave_lost_run(&self) -> bool {
        self.in_memory.as_ref().is_some_and(|panel| {
            let active = panel.active.as_ref();
            panel.current(self)
                && active.is_some_and(|active| active.requested_stop || active.disconnected)
        })
    }

    fn leave_lost_run(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if w.is_window_active() && self.can_leave_lost_run() {
            self.run_left = Some(c.background_executor().now());
            self.close_in_memory(w, c);
        }
    }

    fn progress_view(
        &self,
        panel: &Panel,
        active: &Active,
        (room, detail): (Room, shell_bar::Detail),
        theme: Theme,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let shape = (room == Room::Line, room == Room::Beside);
        if let Some(view) = self.stepping_view(active, shape, theme, c) {
            return view;
        }
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let status = panel
            .execution_status(self)
            .expect("the run of this workflow");
        let progress = &active.progress;
        let time = progress.time();
        let line = room == Room::Line;
        // In one line, the step says more than the word for the run.
        let step = progress.latest.as_ref().filter(|_| line);
        let step = step.and_then(|latest| {
            let mut lines = progress.lines.iter();
            Some(
                lines
                    .find(|line| line.id == latest.event.node)?
                    .title
                    .clone(),
            )
        });
        let words = match step {
            Some(step) => format!("{}: {step}", status.label(locale)),
            None => status.label(locale).to_owned(),
        };
        let words = if let Some(Phase::WebPage { number, max, rows }) =
            progress.latest().map(|update| update.event.phase)
        {
            let [number, max, rows] = [number, max, rows].map(|n| locale.quantity(n));
            match locale {
                Locale::En => {
                    format!("{words} · Request {number} of up to {max} · {rows} rows read")
                }
                Locale::Vi => {
                    format!("{words} · Yêu cầu {number}, tối đa {max} · Đã đọc {rows} dòng")
                }
            }
        } else {
            words
        };
        let left = panel.time_left(self).filter(|_| line);
        let mut close = self.can_leave_lost_run().then(|| {
            let close = say("Close without a result", "Đóng, không chờ kết quả");
            parts
                .button("runtime-v1-back", Button::Secondary, close, None)
                .debug_selector(|| "runtime-v1-back".into())
                .flex_none()
                .track_focus(&panel.back)
                .on_click(c.listener(|s, _, w, c| {
                    // The second of two quick presses on Stop was not for this.
                    let active = s.in_memory.as_ref().and_then(|p| p.active.as_ref());
                    let stopped = active.and_then(|active| active.stopped_at);
                    if !stopped.is_some_and(|at| second_press(at, c)) {
                        s.leave_lost_run(w, c);
                    }
                }))
        });
        let note = status.detail(locale).filter(|_| !line);
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .min_w_0()
            .h(px(crate::workbench::m::RESULTS_BAR as f32))
            .px_3()
            .child(run_rows::disc(status.icon(), status.tone(theme)))
            .child(
                div()
                    .id("run-progress-status")
                    .debug_selector(|| "run-progress-status".into())
                    .role(Role::Status)
                    .aria_label(words.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(words),
            )
            // Not in the status: they would be read out every second.
            .children(left.map(|left| {
                parts
                    .caption(left.clone())
                    .id("run-progress-left")
                    .role(Role::Label)
                    .aria_label(left)
                    .flex_none()
            }))
            .when(
                detail == shell_bar::Detail::Tiny || self.toolbar_run_time().is_none(),
                |head| {
                    head.child(
                        div()
                            .id("run-progress-time")
                            .debug_selector(|| "run-progress-time".into())
                            .role(Role::Label)
                            .aria_label(format!("{} {time}", say("Time so far", "Đã chạy")))
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(time),
                    )
                },
            )
            .children(line.then(|| close.take()).flatten())
            .children(
                (line || room == Room::Below)
                    .then(|| self.run_steps_button(active, parts, theme, c))
                    .flatten(),
            );
        div()
            .id("run-progress")
            .debug_selector(|| "run-progress".into())
            .role(Role::Group)
            .aria_label(say("The run", "Lượt chạy"))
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
            .children(note.map(|note| {
                parts
                    .caption(note)
                    .flex_none()
                    .px_4()
                    .pb_2()
                    .whitespace_normal()
            }))
            .when(!line, |view| {
                view.child(self.progress_lines(panel, active, theme, c))
                    .children(close.map(|close| div().flex().flex_none().p_3().child(close)))
            })
    }

    /// Opens the list, and closes it when nothing but the user keeps it open.
    fn run_steps_button(
        &self,
        active: &Active,
        parts: Parts,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if active.disconnected || active.requested_stop {
            return None;
        }
        let open = self.sheet.run_steps;
        let name = self.locale.label(match open {
            true => Msg::Source("Hide the steps", "Ẩn các bước"),
            false => Msg::Source("Show the steps", "Hiện các bước"),
        });
        let icon = if open {
            Icon::Expanded
        } else {
            Icon::Collapsed
        };
        let glyph = icon.glyph(theme.muted).when(!open, |glyph| {
            glyph.with_transformation(gpui::Transformation::rotate(gpui::percentage(0.75)))
        });
        let button = parts
            .action("run-progress-toggle", Button::Icon, name)
            .debug_selector(|| "run-progress-toggle".into())
            .aria_expanded(open)
            .tooltip(commands::tip(theme, name))
            .track_focus(&self.sheet.bar)
            .flex_none()
            .child(glyph);
        Some(super::pressed(button, c, |s, _, c| s.toggle_run_steps(c)))
    }

    fn progress_lines(
        &self,
        panel: &Panel,
        active: &Active,
        theme: Theme,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let progress = &active.progress;
        let parts = Parts::new(theme, Density::Compact);
        let waiting = active.waiting.as_ref().map(|(node, _)| node);
        let left = panel.time_left(self);
        let rows = progress.lines.iter().enumerate().map(|(at, line)| {
            let stage = match progress.line_stage(line) {
                Stage::Now if active.disconnected => Stage::Unknown,
                stage => stage,
            };
            let now = stage == Stage::Now;
            let attempt = progress.attempts.get(&line.id);
            let attempt = attempt.filter(|(_, total)| *total > 1);
            let round = [line.id.clone()];
            let round = progress.loops.of(&round);
            let words = match stage {
                Stage::Done | Stage::Waiting => None,
                Stage::Now if waiting == Some(&line.id) => left.clone(),
                Stage::Now if line.is_loop && !round.is_empty() => {
                    loop_progress::text(&round, locale)
                }
                Stage::Now if let Some((number, total)) = attempt => Some(match locale {
                    Locale::En => format!("Attempt {number} of {total}"),
                    Locale::Vi => format!("Lần thử {number}/{total}"),
                }),
                Stage::Now | Stage::NotNeeded | Stage::Failed | Stage::Unknown => {
                    Some(stage.label(locale).to_owned())
                }
            };
            let mark = match stage {
                Stage::Done => Icon::Check.glyph(theme.success).into_any_element(),
                Stage::Now => Icon::Start.glyph(theme.accent).into_any_element(),
                Stage::Failed => Icon::Warning.glyph(theme.warning).into_any_element(),
                Stage::Waiting => Icon::Clock.glyph(theme.muted).into_any_element(),
                Stage::NotNeeded => Icon::Branch.glyph(theme.muted).into_any_element(),
                Stage::Unknown => Icon::Warning.glyph(theme.warning).into_any_element(),
            };
            let said = words.clone().filter(|_| stage != Stage::NotNeeded);
            let mut name = format!("{}. {}. {}", line.number, line.title, stage.label(locale));
            if let Some(said) = said.filter(|said| said != stage.label(locale)) {
                name.push_str(". ");
                name.push_str(&said);
            }
            let quiet = matches!(stage, Stage::Waiting | Stage::NotNeeded | Stage::Unknown);
            let selector = format!("run-progress-step-{}", line.id.as_str());
            let around = |id: &Id| line.arms.iter().any(|(arm, ..)| arm == id);
            let loops = line.loops.iter().filter(|id| !around(id)).count();
            let depth = loops + line.arms.len();
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(Role::ListItem)
                .aria_label(name)
                .aria_selected(progress.chosen == Some(at))
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .min_w_0()
                .h(px(32.))
                .px_2()
                .pl(px(8. + 12. * depth.min(6) as f32))
                .rounded(px(metrics::CONTROL_RADIUS))
                .hover(move |row| row.bg(rgb(theme.hover)))
                .when(progress.chosen == Some(at), |row| {
                    row.bg(rgb(theme.selection)).aria_active_descendant()
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_center()
                        .w(px(20.))
                        .child(mark),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(now, |title| title.font_weight(FontWeight::SEMIBOLD))
                        .when(quiet, |title| title.text_color(rgb(theme.muted)))
                        .child(line.title.clone()),
                )
                .children(
                    words.map(|words| parts.caption(words).flex_none().max_w(px(160.)).truncate()),
                )
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .on_click(c.listener(move |s, _, w, c| s.show_running_step(at, w, c)))
        });
        let more = (progress.more > 0).then(|| {
            let more = locale.quantity(progress.more);
            parts
                .caption(match locale {
                    Locale::En => format!("{more} more steps are not listed."),
                    Locale::Vi => format!("Còn {more} bước không liệt kê ở đây."),
                })
                .px_2()
                .py_1()
        });
        div()
            .id("run-progress-steps")
            .debug_selector(|| "run-progress-steps".into())
            .role(Role::List)
            .aria_label(locale.label(Msg::Source("Steps of this run", "Các bước của lượt chạy")))
            .track_focus(&progress.list)
            .focus_visible(move |style| theme.focus_ring(style))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .mx_2()
            .mb_2()
            .rounded(px(metrics::CONTROL_RADIUS))
            .overflow_y_scroll()
            .track_scroll(&progress.scroll)
            .on_scroll(c.listener(|s, _, _, _| {
                if let Some(progress) = s.progress_mut() {
                    progress.follows = false;
                }
            }))
            .on_key_down(c.listener(|s, event: &KeyDownEvent, w, c| {
                if event.keystroke.modifiers == Modifiers::default()
                    && s.progress_key(&event.keystroke.key, w, c)
                {
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .children(rows)
            .children(more)
    }

    fn progress_key(&mut self, key: &str, w: &mut Window, c: &mut Context<Self>) -> bool {
        let Some(progress) = self.progress_mut() else {
            return false;
        };
        let Some(last) = progress.lines.len().checked_sub(1) else {
            return false;
        };
        let now = progress.latest.as_ref().and_then(|latest| {
            let mut lines = progress.lines.iter();
            lines.position(|line| line.id == latest.event.node)
        });
        let at = progress.chosen.or(now);
        let next = match (key, at) {
            ("down", Some(at)) => (at + 1).min(last),
            ("up", Some(at)) => at.saturating_sub(1),
            ("home" | "down" | "up", _) => 0,
            ("end", _) => last,
            ("enter" | "space", Some(at)) => at,
            _ => return false,
        };
        self.show_running_step(next, w, c);
        true
    }

    #[cfg(test)]
    pub(super) fn progress_list_focus(&self) -> FocusHandle {
        let active = self.in_memory.as_ref().and_then(|p| p.active.as_ref());
        active.expect("a run that is on").progress.list.clone()
    }

    #[cfg(test)]
    pub(super) fn progress_key_for_test(
        &mut self,
        key: &str,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        assert!(self.progress_key(key, w, c));
    }

    fn progress_mut(&mut self) -> Option<&mut Progress> {
        let active = self.in_memory.as_mut()?.active.as_mut()?;
        Some(&mut active.progress)
    }

    /// Bring the step of this line into sight. The run and the selection stay.
    fn show_running_step(&mut self, at: usize, w: &mut Window, c: &mut Context<Self>) {
        let Some(progress) = self.progress_mut() else {
            return;
        };
        let Some(line) = progress.lines.get(at) else {
            return;
        };
        let node = line.id.clone();
        progress.chosen = Some(at);
        progress.follows = false;
        progress.scroll.scroll_to_item(at);
        c.notify();
        self.show_running_node(&node, w);
    }

    /// The same without a mark in the list.
    pub(in crate::studio) fn show_running_node(&self, node: &Id, w: &mut Window) {
        let controls = self.canvas_controls.borrow();
        let control = controls.get(&format!("node-{}", node.as_str()));
        let control = control.filter(|control| control.drawn && control.focus.is_rendered(w));
        let bounds = control.map(|control| control.bounds.get());
        drop(controls);
        let Some(bounds) = bounds.filter(|bounds| !bounds.is_empty()) else {
            return;
        };
        // A step that is in sight does not move what the user looks at.
        let clear = self.clear_view();
        let inside = bounds.left() >= clear.left()
            && bounds.right() <= clear.right()
            && bounds.top() >= clear.top()
            && bounds.bottom() <= clear.bottom();
        if !clear.is_empty() && !inside {
            self.reveal(bounds, w);
        }
    }
}

/// Holds the real worker after one event until the test lets it go on.
#[cfg(test)]
pub(super) struct WorkerPause {
    pub(super) after: usize,
    pub(super) reached: mpsc::Sender<()>,
    pub(super) resume: mpsc::Receiver<()>,
}

#[cfg(test)]
impl WorkerPause {
    pub(super) fn pass(&self, ordinal: usize) {
        if ordinal == self.after {
            let _ = self.reached.send(());
            // A failed test drops its sender; the worker then just finishes.
            let _ = self.resume.recv();
        }
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[test]
    fn the_time_of_a_run_reads_as_a_clock() {
        let shown = [0, 7, 60, 750, 3_723].map(clock);
        assert_eq!(shown, ["0:00", "0:07", "1:00", "12:30", "1:02:03"]);
    }
}
