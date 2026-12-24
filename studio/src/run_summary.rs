//! Exact authored step-state projection from one accepted terminal RunReport.
use super::*;
use lensweft_editor::Branch;

const MAX_STEPS: usize = 256;

#[derive(Clone, Copy, Default)]
struct Facts {
    started: bool,
    completed: bool,
    selected: Option<Branch>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Completed,
    Failed,
    /// It failed inside a Try, which decides what comes next.
    Caught,
    /// Raised the business exception that ended the run.
    Raised,
    Started,
    SelectedOnly,
    Rejected,
    NotTaken,
    NoEvent,
}

impl State {
    fn label(self, locale: Locale) -> &'static str {
        let (en, vi) = match self {
            Self::Completed => ("Completed", "Đã hoàn tất"),
            Self::Failed => (
                "Started here; run failed before completion",
                "Đã bắt đầu bước này; lượt chạy thất bại trước khi hoàn tất",
            ),
            Self::Caught => ("Failed inside a Try", "Bị lỗi bên trong bước Thử"),
            Self::Raised => (
                "Ended the run with a business exception",
                "Kết thúc lượt chạy bằng ngoại lệ nghiệp vụ",
            ),
            Self::Started => (
                "Started; not known to have finished",
                "Đã bắt đầu; chưa biết đã xong hay chưa",
            ),
            Self::SelectedOnly => (
                "Branch selection reported; no completion reported",
                "Đã ghi nhận chọn nhánh; chưa ghi nhận hoàn tất",
            ),
            Self::Rejected => ("Rejected before execution", "Bị từ chối trước khi chạy"),
            Self::NotTaken => (
                "Branch not taken (selected other arm)",
                "Không chọn nhánh này (đã chọn nhánh kia)",
            ),
            Self::NoEvent => ("No event reported", "Chưa ghi nhận sự kiện"),
        };
        locale.label(Msg::Source(en, vi))
    }
}

impl State {
    /// One short word at the row edge. The full sentence stays in the name.
    fn word(self, locale: Locale) -> &'static str {
        let (en, vi) = match self {
            Self::Completed => ("Completed", "Hoàn tất"),
            Self::Failed => ("Failed", "Thất bại"),
            Self::Caught => ("Failed in Try", "Lỗi trong Thử"),
            Self::Raised => ("Business exception", "Ngoại lệ nghiệp vụ"),
            Self::Started => ("Not finished", "Chưa xong"),
            Self::SelectedOnly => ("Branch reported", "Đã ghi nhận nhánh"),
            Self::Rejected => ("Refused", "Bị từ chối"),
            Self::NotTaken => ("Not taken", "Không chọn"),
            Self::NoEvent => ("No event", "Không có sự kiện"),
        };
        locale.label(Msg::Source(en, vi))
    }

    fn glyph(self, theme: Theme) -> (Icon, u32) {
        match self {
            Self::Completed => TerminalMark::Completed.glyph(theme),
            Self::Failed => TerminalMark::Failed.glyph(theme),
            Self::Caught => TerminalMark::Caught.glyph(theme),
            Self::Raised => TerminalMark::Raised.glyph(theme),
            Self::Rejected => TerminalMark::Rejected.glyph(theme),
            Self::NotTaken => TerminalMark::NotTaken.glyph(theme),
            // It began and nothing says how it ended.
            Self::Started => (Icon::Clock, theme.warning),
            Self::SelectedOnly => (Icon::Branch, theme.muted),
            Self::NoEvent => (Icon::Info, theme.muted),
        }
    }
}

/// The same Summary state powers both terminal rows and Designer badges.
/// Started/SelectedOnly/NoEvent are deliberately not terminal outcome marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::studio) enum TerminalMark {
    Completed,
    Failed,
    /// It failed inside a Try, which decides what comes next.
    Caught,
    Raised,
    Rejected,
    NotTaken,
}

impl TerminalMark {
    pub(in crate::studio) fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Completed => State::Completed,
            Self::Failed => State::Failed,
            Self::Caught => State::Caught,
            Self::Raised => State::Raised,
            Self::Rejected => State::Rejected,
            Self::NotTaken => State::NotTaken,
        }
        .label(locale)
    }

    /// The run stopped at this step.
    pub(in crate::studio) fn ended(self) -> bool {
        matches!(self, Self::Failed | Self::Raised | Self::Rejected)
    }

    pub(in crate::studio) fn glyph(self, theme: Theme) -> (Icon, u32) {
        match self {
            Self::Completed => (Icon::Check, theme.success),
            Self::Failed => (Icon::Close, theme.danger),
            Self::Caught => (Icon::Warning, theme.warning),
            Self::Raised => (Icon::Warning, theme.warning),
            Self::Rejected => (Icon::CannotRun, theme.danger),
            Self::NotTaken => (Icon::Stop, theme.muted),
        }
    }
}

pub(super) struct Step {
    pub(super) id: Id,
    pub(super) focus: FocusHandle,
    ordinal: usize,
    title: String,
    state: State,
    selected: Option<Branch>,
    /// Item numbers of the loops around this step when it last reported.
    items: Vec<(usize, usize)>,
    is_loop: bool,
    /// A loop that reported no item of its own in its last run.
    no_items: bool,
}
pub(super) struct Summary {
    pub(super) steps: Vec<Step>,
    pub(super) scroll: ScrollHandle,
    pub(super) revealed: Option<Id>,
    truncated: bool,
    locale: Locale,
}

impl Step {
    fn progress(&self, locale: Locale) -> Option<String> {
        if self.no_items && self.state == State::Completed {
            let none = locale.label(Msg::Source("no items", "không có phần tử"));
            return Some(match loop_progress::text(&self.items, locale) {
                Some(outer) => format!("{outer} › {none}"),
                None => none.into(),
            });
        }
        if !self.is_loop && matches!(self.state, State::Completed | State::Rejected) {
            return None;
        }
        loop_progress::text(&self.items, locale)
    }
}

/// The loops around a step, and the item each was on at its last event.
type ItemsAround = (Vec<Id>, Vec<(usize, usize)>);

impl Summary {
    pub(super) fn capture(draft: &Draft, report: &RunReport, locale: Locale, c: &App) -> Self {
        let mut facts = HashMap::<Id, Facts>::new();
        let mut position = loop_progress::Position::default();
        let mut around = HashMap::<Id, ItemsAround>::new();
        for event in &report.events {
            position.observe(event);
            let (loops, items) = around
                .entry(event.node.clone())
                .or_insert_with(|| (loop_progress::loops_around(draft, &event.node), Vec::new()));
            if !loops.is_empty() {
                *items = position.of(loops);
            }
            let entry = facts.entry(event.node.clone()).or_default();
            match event.phase {
                // Inside a loop a step runs once per item. Its last run decides.
                Phase::Started => {
                    entry.started = true;
                    entry.completed = false;
                }
                Phase::Iteration { .. } | Phase::Attempt { .. } => entry.started = true,
                Phase::Completed => entry.completed = true,
                Phase::Selected(branch) => entry.selected = Some(branch),
            }
        }
        // Runtime V1 executes one action at a time. Only a terminal
        // Failed whose *last* recorded event is this Action's Started
        // supplies a causal incomplete-action receipt. Ancestor If starts
        // and other unfinished/no-event steps must not be marked failed.
        let failed_action = matches!(
            report.terminal,
            lensweft_runtime::runtime_v1::Terminal::Failed(_)
        )
        .then(|| {
            report
                .events
                .last()
                .filter(|e| e.phase == Phase::Started)
                .map(|e| &e.node)
        })
        .flatten();
        struct Walk<'a> {
            draft: &'a Draft,
            report: &'a RunReport,
            locale: Locale,
            c: &'a App,
            facts: HashMap<Id, Facts>,
            items: HashMap<Id, ItemsAround>,
            failed_action: Option<&'a Id>,
            steps: Vec<Step>,
            visited: usize,
        }
        impl Walk<'_> {
            fn nodes(&mut self, nodes: &[Node], not_taken: bool) {
                for node in nodes {
                    self.visited += 1;
                    // Keep the projection bounded, but reserve the first visible
                    // row for the exact refusal, including Runtime's node 257.
                    let rejected = self.report.rejected_node.as_ref() == Some(node.id());
                    if self.steps.len() == MAX_STEPS && !rejected {
                        if self.report.rejected_node.is_none()
                            || self.report.rejected_node.as_ref() == Some(&self.steps[0].id)
                        {
                            return;
                        }
                        for (_, nodes) in node.arms() {
                            self.nodes(nodes, false);
                        }
                        continue;
                    }
                    let facts = self.facts.get(node.id()).copied().unwrap_or_default();
                    let state = if rejected {
                        // A loop that reached a limit had already run some rounds.
                        use lensweft_runtime::runtime_v1::{Failure, Terminal};
                        match self.report.terminal {
                            Terminal::Rejected(_) => State::Rejected,
                            Terminal::Failed(Failure::BusinessException) => State::Raised,
                            _ => State::Failed,
                        }
                    } else if facts.started
                        && matches!(node, Node::Action { .. })
                        && self.failed_action == Some(node.id())
                    {
                        State::Failed
                    } else if facts.completed {
                        State::Completed
                    } else if facts.started
                        && self.report.caught.iter().any(|one| &one.step == node.id())
                    {
                        State::Caught
                    } else if facts.started {
                        State::Started
                    } else if facts.selected.is_some() {
                        State::SelectedOnly
                    } else if not_taken {
                        State::NotTaken
                    } else {
                        State::NoEvent
                    };
                    let is_loop = matches!(node, Node::ForEach { .. });
                    let (loops, items) = self.items.remove(node.id()).unwrap_or_default();
                    let step = Step {
                        ordinal: self.visited,
                        id: node.id().clone(),
                        focus: self.c.focus_handle().tab_stop(true),
                        title: match node {
                            Node::ForEach { items, .. } => format!(
                                "{} · {}",
                                self.draft.localized_title(node, self.locale),
                                loop_form::caption(
                                    self.draft,
                                    items,
                                    node.loop_locals(),
                                    self.locale
                                )
                            ),
                            _ => self.draft.localized_title(node, self.locale).to_owned(),
                        },
                        state,
                        selected: facts.selected,
                        no_items: is_loop && items.len() < loops.len(),
                        items,
                        is_loop,
                    };
                    if rejected {
                        self.steps.truncate(MAX_STEPS - 1);
                        self.steps.insert(0, step);
                    } else {
                        self.steps.push(step);
                    }
                    if let Some((then_body, else_body)) = node.if_branches() {
                        self.nodes(then_body, not_taken || facts.selected == Some(Branch::Else));
                        self.nodes(else_body, not_taken || facts.selected == Some(Branch::Then));
                    } else {
                        for (branch, body) in node.arms() {
                            // Nothing failed for the last time, so the catch did
                            // not run.
                            let passed = branch == Branch::Catch
                                && facts.completed
                                && facts.selected.is_none();
                            self.nodes(body, not_taken || passed);
                        }
                    }
                }
            }
        }
        let mut walk = Walk {
            draft,
            report,
            locale,
            c,
            facts,
            items: around,
            failed_action,
            steps: Vec::new(),
            visited: 0,
        };
        walk.nodes(draft.document().body(), false);
        Self {
            steps: walk.steps,
            scroll: ScrollHandle::new(),
            revealed: None,
            truncated: walk.visited > MAX_STEPS,
            locale,
        }
    }

    pub(super) fn titles(&self) -> Vec<(Id, String)> {
        self.steps
            .iter()
            .map(|step| (step.id.clone(), step.title.clone()))
            .collect()
    }

    fn step(&self, node: &Id) -> Option<&Step> {
        self.steps.iter().find(|step| &step.id == node)
    }

    /// The item a loop reached, or the item on which a step did not finish.
    pub(super) fn progress(&self, node: &Id) -> Option<String> {
        self.step(node)?.progress(self.locale)
    }

    /// The loop limit this run hit, naming the loop.
    pub(super) fn loop_limit(
        &self,
        report: &RunReport,
        node: &Id,
        locale: Locale,
    ) -> Option<String> {
        let lensweft_runtime::runtime_v1::Terminal::Failed(failure) = report.terminal else {
            return None;
        };
        let step = self.step(node).filter(|step| step.is_loop)?;
        loop_progress::limit(failure, &step.title, locale)
    }

    /// The failure in one line for the terminal report, when a loop is
    /// involved: the limit it hit, or the step and its item number.
    pub(super) fn loop_failure(&self, report: &RunReport, locale: Locale) -> Option<String> {
        if let Some(node) = &report.rejected_node {
            let limit = self.loop_limit(report, node, locale);
            let too_long = lensweft_runtime::runtime_v1::Failure::Limit;
            // A step inside the loop, not the loop, can be over a limit.
            if limit.is_some()
                || report.terminal != lensweft_runtime::runtime_v1::Terminal::Failed(too_long)
            {
                return limit;
            }
        }
        let step = self.step(self.failed_step()?)?;
        let progress = step.progress(locale)?;
        let caption = locale.label(Msg::Source("Failed step", "Bước thất bại"));
        Some(format!("{caption}: {} · {progress}", step.title))
    }

    pub(super) fn failed_step(&self) -> Option<&Id> {
        self.steps
            .iter()
            .find(|step| matches!(step.state, State::Failed))
            .map(|step| &step.id)
    }

    pub(super) fn terminal_mark(&self, node: &Id) -> Option<TerminalMark> {
        match self.steps.iter().find(|step| &step.id == node)?.state {
            State::Completed => Some(TerminalMark::Completed),
            State::Failed => Some(TerminalMark::Failed),
            State::Caught => Some(TerminalMark::Caught),
            State::Raised => Some(TerminalMark::Raised),
            State::Rejected => Some(TerminalMark::Rejected),
            State::NotTaken => Some(TerminalMark::NotTaken),
            State::Started | State::SelectedOnly | State::NoEvent => None,
        }
    }

    /// The branch that this condition took last.
    pub(super) fn taken(&self, node: &Id) -> Option<Branch> {
        let step = self.steps.iter().find(|step| &step.id == node)?;
        step.selected
            .filter(|branch| matches!(branch, Branch::Then | Branch::Else))
    }

    pub(super) fn view(
        &self,
        studio: &Studio,
        identity: RunIdentity,
        w: &Window,
        c: &Context<Studio>,
    ) -> AnyElement {
        let locale = studio.locale;
        let theme = studio.theme();
        let msg = |en, vi| locale.label(Msg::Source(en, vi));
        let title = msg("Steps", "Các bước");
        let mut rows = div()
            .id("run-summary-step-rows")
            .debug_selector(|| "run-summary-step-rows".into())
            .role(Role::List)
            .aria_label(title)
            .flex()
            .flex_col()
            .min_w_0()
            .max_h(px(172.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for step in &self.steps {
            let state = step.state.label(locale);
            let mut caption = format!(
                "{} · {} · {} · {state}",
                step.ordinal,
                step.title,
                step.id.as_str()
            );
            if let Some(branch) = step.selected {
                caption.push_str(" · ");
                caption.push_str(match branch {
                    Branch::Body => msg("Loop body", "Thân vòng lặp"),
                    Branch::Then => msg("Took Yes", "Đã chọn nhánh Thì"),
                    Branch::Else => msg("Took No", "Đã chọn nhánh Khác"),
                    Branch::Try => locale.label(crate::model::TRY_ARM),
                    Branch::Catch => msg("Went on after an error", "Đã đi tiếp sau lỗi"),
                });
            }
            let progress = step.progress(locale);
            if let Some(progress) = &progress {
                caption.push_str(" · ");
                caption.push_str(progress);
            }
            if self.revealed.as_ref() == Some(&step.id) {
                caption.push_str(" · ");
                caption.push_str(msg("Shown in Designer", "Đã hiện trong trình thiết kế"));
            }
            let revealed = self.revealed.as_ref() == Some(&step.id);
            let (icon, tone) = step.state.glyph(theme);
            let cells = div()
                .flex()
                .flex_1()
                .items_center()
                .min_w_0()
                .gap_2()
                .child(icon.glyph(tone))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(format!("{:02}", step.ordinal)),
                )
                .child(div().flex_1().min_w_0().truncate().child(
                    if step.state == State::Rejected {
                        format!("{} · {}", msg("Show step", "Hiện bước"), step.title)
                    } else {
                        step.title.clone()
                    },
                ))
                .when_some(step.selected, |row, branch| {
                    row.child(run_rows::badge(
                        theme,
                        match branch {
                            Branch::Body => msg("Loop body", "Thân vòng lặp"),
                            Branch::Then => msg("Yes", "Thì"),
                            Branch::Else => msg("No", "Khác"),
                            Branch::Try => locale.label(crate::model::TRY_ARM),
                            Branch::Catch => msg("After an error", "Sau lỗi"),
                        },
                        theme.muted,
                    ))
                })
                .when_some(progress, |row, progress| {
                    let selector = format!("run-summary-progress-{}", step.id.as_str());
                    row.child(
                        div()
                            .debug_selector(move || selector)
                            .flex_none()
                            .text_size(px(metrics::CAPTION))
                            .child(progress),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(step.state.word(locale)),
                );
            let selector = format!("run-summary-step-{}", step.id.as_str());
            if studio.run_summary_reveal_bounds(&step.id, w).is_some() {
                let node = step.id.clone();
                let key_node = node.clone();
                let focus = step.focus.clone();
                let key_focus = focus.clone();
                let click_focus = focus.clone();
                let reveal = msg("Reveal in Designer", "Hiện trong trình thiết kế");
                rows = rows.child(
                    button(theme, (ElementId::from(&focus), "run-summary-step"))
                        .debug_selector(move || selector.clone())
                        .track_focus(&focus)
                        .min_w_0()
                        .w_full()
                        .h(px(run_rows::ROW))
                        .px_2()
                        .when(revealed, |row| row.bg(rgb(theme.selection)))
                        .aria_label(format!("{caption} · {reveal}"))
                        .aria_keyshortcuts("Enter Space")
                        .child(cells)
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .on_click(c.listener(move |s, _, w, c| {
                            s.invoke_run_summary_reveal(identity, &node, &click_focus, w, c)
                        }))
                        .capture_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                            if key_focus.is_focused(w)
                                && !e.keystroke.modifiers.modified()
                                && matches!(e.keystroke.key.as_str(), "enter" | "space")
                            {
                                w.prevent_default();
                                c.stop_propagation();
                                if !e.is_held {
                                    s.invoke_run_summary_reveal(
                                        identity, &key_node, &key_focus, w, c,
                                    );
                                }
                            }
                        })),
                );
            } else {
                rows = rows.child(
                    div()
                        .id(selector.clone())
                        .debug_selector(move || selector.clone())
                        .role(Role::Label)
                        .aria_label(caption)
                        .flex()
                        .items_center()
                        .min_w_0()
                        .h(px(run_rows::ROW))
                        .px_2()
                        .child(cells),
                );
            }
        }
        if self.steps.is_empty() {
            rows = rows.child(div().child(msg("No steps", "Không có bước")));
        }
        div()
            .id("run-summary-steps")
            .debug_selector(|| "run-summary-steps".into())
            .flex()
            .flex_col()
            .min_w_0()
            .child(run_rows::heading(theme, msg("Steps", "Các bước"), None))
            .when(self.truncated, |group| {
                group.child(msg("Showing the first 256 steps", "Hiện 256 bước đầu tiên"))
            })
            .child(rows)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_runtime::runtime_v1::{Event, Terminal};

    #[gpui::test]
    fn summary_projection_never_marks_unobserved_branch_not_taken_without_selected_event(
        cx: &mut gpui::TestAppContext,
    ) {
        let draft = Draft::sample();
        let id = |key| Id::new(key).unwrap();
        let condition = id("intake_valid");
        let mut report = RunReport {
            workflow_id: draft.document().id().clone(),
            revision: draft.document().revision(),
            generation: 1,
            terminal: Terminal::Succeeded,
            rejected_node: None,
            refused_file: None,
            refused_column: None,
            refused_variable: None,
            events: vec![
                Event {
                    node: condition.clone(),
                    phase: Phase::Selected(Branch::Then),
                },
                Event {
                    node: id("accepted"),
                    phase: Phase::Completed,
                },
            ],
            log: Default::default(),
            business_reason: None,
            caught: Vec::new(),
            cells: Vec::new(),
            tables: Vec::new(),
            first_rows: Default::default(),
            outputs: vec![],
        };
        cx.update(|c| {
            let projected = Summary::capture(&draft, &report, Locale::En, c);
            assert!(
                projected
                    .steps
                    .iter()
                    .any(|step| step.id == condition && step.state == State::SelectedOnly)
            );
            assert!(
                projected
                    .steps
                    .iter()
                    .any(|step| step.id == id("accepted") && step.state == State::Completed)
            );
            assert!(
                projected
                    .steps
                    .iter()
                    .any(|step| step.id == id("review") && step.state == State::NotTaken)
            );
        });
        report.events.remove(0);
        cx.update(|c| {
            let projected = Summary::capture(&draft, &report, Locale::En, c);
            assert!(
                projected
                    .steps
                    .iter()
                    .any(|step| step.id == condition && step.state == State::NoEvent)
            );
            assert!(
                projected
                    .steps
                    .iter()
                    .any(|step| step.id == id("review") && step.state == State::NoEvent)
            );
        });
    }
}
