//! Explicit, effect-free draft test. The editor is out of the focus tree while
//! this screen owns the snapshot. Closing it drops the task and all results.
use super::*;
use crate::catalog::Msg;
use gpui::Modifiers;
use lensweft_editor::Id;
use lensweft_runtime::simulation::{
    Diagnostic, Location, Outcome, Plan, Problem, Simulation, Status, Step,
};
use lensweft_wait::StopSignal;
use std::time::Duration;

#[path = "draft_help.rs"]
mod help;

/// Height of a "Check again" notice, which the shell layout subtracts.
pub(super) const RECHECK_HEIGHT: f32 = 32.;

pub(super) struct Panel {
    draft_pin: DraftPin,
    draft_instance: Rc<()>,
    review_return: Option<super::debugger::ReviewReturn>,
    workflow: Id,
    revision: u64,
    state: State,
    selected: Option<usize>,
    primary: FocusHandle,
    back: FocusHandle,
    condition: FocusHandle,
    help: FocusHandle,
    guide_show: FocusHandle,
    review_finding: FocusHandle,
    observed_inspect: FocusHandle,
    observed_detail: Option<ObservedDetail>,
    finding_epoch: u64,
    group: ProblemGroup,
    group_selection: [Option<usize>; ProblemGroup::ALL.len()],
    group_epoch: u64,
    group_focus: [FocusHandle; 4],
    // None for all existing routes; used only to fence remounted controls.
    remount: Option<FocusHandle>,
    guide: Option<help::Guide>,
    scroll: ScrollHandle,
}

// A Blocked visit is moved out of the live modal while its finding is being
// read. Its Review token is always removed first, avoiding nested receipts.
pub(super) struct FindingReturn(Box<Panel>);

impl FindingReturn {
    pub(super) fn matches(&self, studio: &Studio, id: &Id) -> bool {
        let panel = &self.0;
        panel.review_return.is_none()
            && panel.guide.is_none()
            && panel.current_draft(studio)
            && matches!(panel.state, State::Blocked(_))
            && panel.target(studio.locale) == Some(id)
    }

    pub(super) fn restore(
        self,
        studio: &mut Studio,
        review: super::debugger::ReviewReturn,
        w: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        let mut panel = *self.0;
        panel.review_return = Some(review);
        panel.remount(studio, w, cx);
    }
}

#[derive(Clone, Copy)]
enum StandaloneRepairKind {
    Field(&'static lensweft_catalog::Field),
    BlankLog,
}

// The exact typed Picker or Log editor owns this once. Explicit Cancel
// returns to Problems (or its same Guide); Back still
// owns the separately guarded return to Draft Review.
pub(super) struct StandaloneRepairReturn {
    panel: Box<Panel>,
    previous_selection: Option<Id>,
    target: Id,
    kind: StandaloneRepairKind,
    drawer: Option<Side>,
}

impl StandaloneRepairReturn {
    fn current(&self, studio: &Studio) -> bool {
        if !self.panel.current_draft(studio) {
            return false;
        }
        let Some(draft) = studio.document.editable() else {
            return false;
        };
        if draft.selected.as_ref() != Some(&self.target) {
            return false;
        }
        match self.kind {
            StandaloneRepairKind::Field(expected) => self
                .panel
                .repair_field(draft)
                .is_some_and(|(_, field)| std::ptr::eq(expected, field)),
            StandaloneRepairKind::BlankLog => {
                matches!(
                    self.panel.selected_problem().map(|d| &d.problem),
                    Some(Problem::Blank(id)) if id == &self.target
                ) && draft
                    .message_target()
                    .is_some_and(|(_, text)| text.trim().is_empty())
            }
        }
    }

    pub(super) fn matches_log(&self, studio: &Studio, target: &BindingTarget) -> bool {
        matches!(self.kind, StandaloneRepairKind::BlankLog)
            && self.current(studio)
            && studio
                .document
                .editable()
                .and_then(Draft::binding_target)
                .as_ref()
                == Some(target)
    }

    pub(super) fn standalone_log_recheck(
        &self,
        studio: &Studio,
        target: &BindingTarget,
    ) -> Option<LogRecheckOrigin> {
        // An Apply invalidates the suspended Review/Guide snapshot.
        // Its Cancel path may restore the snapshot, but must not use it
        // to introduce a standalone Check again route after a mutation.
        if self.panel.review_return.is_some()
            || self.panel.guide.is_some()
            || !self.matches_log(studio, target)
        {
            return None;
        }
        let State::Blocked(problems) = &self.panel.state else {
            return None;
        };
        let index = self.panel.selected?;
        let next = problems
            .iter()
            .skip(index + 1)
            .chain(problems.iter().take(index))
            .find_map(|d| match &d.problem {
                Problem::Blank(id) if id != &self.target => {
                    Some(RecheckTarget::BlankLog(id.clone()))
                }
                _ => None,
            });
        Some(LogRecheckOrigin {
            repaired: self.target.clone(),
            next,
            typed: false,
            group: ProblemGroup::All,
        })
    }

    pub(super) fn standalone_typed_recheck(&self, studio: &Studio) -> Option<LogRecheckOrigin> {
        let StandaloneRepairKind::Field(repaired) = self.kind else {
            return None;
        };
        // A standalone Problems Guide owns the same diagnosed field and
        // list scope. Draft Review still needs its separate return contract.
        if self.panel.review_return.is_some() || !self.current(studio) {
            return None;
        }
        let State::Blocked(problems) = &self.panel.state else {
            return None;
        };
        let index = self.panel.selected?;
        let location = &problems.get(index)?.location;
        let next = problems
            .iter()
            .find_map(|d| match &d.problem {
                Problem::BlankInput(id, field)
                    if id == &self.target && field.key() != repaired.key =>
                {
                    Some(RecheckTarget::BlankInput(id.clone(), *field))
                }
                _ => None,
            })
            .or_else(|| {
                // After the last required field of this step, continue with
                // the next typed issue in the same authored branch. The
                // explicit fresh check must still prove that exact issue.
                problems
                    .iter()
                    .skip(index + 1)
                    .find_map(|d| match &d.problem {
                        Problem::BlankInput(id, field)
                            if id != &self.target && &d.location == location =>
                        {
                            Some(RecheckTarget::BlankInput(id.clone(), *field))
                        }
                        _ => None,
                    })
            });
        Some(LogRecheckOrigin {
            repaired: self.target.clone(),
            next,
            typed: true,
            group: self.panel.group,
        })
    }

    pub(super) fn restore(
        self,
        studio: &mut Studio,
        w: &mut Window,
        cx: &mut Context<Studio>,
    ) -> bool {
        if !w.is_window_active()
            || studio.blocked(cx)
            || studio.test_panel.is_some()
            || studio.debugger.is_some()
            || studio.variables.is_some()
            || studio.binding_lens.is_some()
            || studio.live_presentation.is_some()
            || studio.workbench.drag.is_some()
            || self
                .panel
                .review_return
                .as_ref()
                .is_some_and(|review| !review.matches(studio, cx))
            || !self.current(studio)
        {
            return false;
        }
        let Some(draft) = studio.document.editable_mut() else {
            return false;
        };
        draft.selected = self.previous_selection;
        studio.workbench.drawer = self.drawer;
        (*self.panel).remount(studio, w, cx);
        true
    }
}

enum RecheckTarget {
    BlankLog(Id),
    BlankInput(Id, lensweft_editor::TextField),
}

impl RecheckTarget {
    fn matches(&self, problem: &Problem) -> bool {
        match (self, problem) {
            (Self::BlankLog(expected), Problem::Blank(id)) => expected == id,
            (Self::BlankInput(expected, field), Problem::BlankInput(id, current)) => {
                expected == id && field == current
            }
            _ => false,
        }
    }
}

pub(super) struct LogRecheckOrigin {
    repaired: Id,
    next: Option<RecheckTarget>,
    typed: bool,
    group: ProblemGroup,
}

pub(super) struct LogRecheck {
    origin: LogRecheckOrigin,
    draft: DraftPin,
    focus: FocusHandle,
}

impl LogRecheck {
    fn current(&self, s: &Studio) -> bool {
        self.draft.matches(s)
            && s.document
                .editable()
                .is_some_and(|d| d.selected.as_ref() == Some(&self.origin.repaired))
    }
}

impl Studio {
    pub(super) fn offer_log_recheck(&mut self, origin: LogRecheckOrigin, cx: &mut Context<Self>) {
        self.log_recheck = DraftPin::current(self).map(|draft| LogRecheck {
            origin,
            draft,
            focus: cx.focus_handle().tab_stop(true),
        });
    }

    pub(super) fn prune_log_recheck(&mut self) {
        if self
            .log_recheck
            .as_ref()
            .is_some_and(|notice| !notice.current(self))
        {
            self.log_recheck = None;
        }
    }

    fn log_recheck_available(&self, cx: &App) -> bool {
        !self.blocked(cx)
            && self.test_panel.is_none()
            && self.debugger.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.live_presentation.is_none()
    }

    pub(super) fn log_recheck_view(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let receipt = self
            .log_recheck
            .as_ref()
            .filter(|p| self.log_recheck_available(cx) && p.current(self))?;
        let painted = receipt.focus.clone();
        let typed = receipt.origin.typed;
        let label = self
            .locale
            .label(Msg::Source("Check again", "Kiểm tra lại"));
        Some(
            div()
                .id("standalone-log-repair-notice")
                .flex()
                .items_center()
                .w_full()
                .h(px(RECHECK_HEIGHT))
                .flex_none()
                .min_w_0()
                .px_3()
                .gap_2()
                .bg(rgb(theme.titlebar))
                .border_t_1()
                .border_color(rgb(theme.border))
                .child(
                    div()
                        .id("standalone-log-repair-status")
                        .role(Role::Status)
                        .min_w_0()
                        .truncate()
                        .child(self.locale.label(if typed {
                            Msg::ActionUpdated
                        } else {
                            Msg::UpdatedLog
                        })),
                )
                .child(
                    button(theme, ElementId::from(&painted))
                        .debug_selector(move || {
                            if typed {
                                "recheck-after-typed-repair".into()
                            } else {
                                "recheck-after-log-repair".into()
                            }
                        })
                        .track_focus(&receipt.focus)
                        .aria_label(label)
                        .flex_none()
                        .ml_auto()
                        .h(px(26.))
                        .px_2()
                        .child(label)
                        .on_click(
                            cx.listener(move |s, _, w, c| s.activate_log_recheck(&painted, w, c)),
                        ),
                ),
        )
    }

    fn activate_log_recheck(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.log_recheck_available(cx)
            || !painted.is_rendered(w)
            || !self
                .log_recheck
                .as_ref()
                .is_some_and(|p| &p.focus == painted && p.current(self))
        {
            return;
        }
        let Some(receipt) = self.log_recheck.take() else {
            return;
        };
        // This exact explicit gesture runs only the existing authoring check,
        // never the operation offered by a subsequently Ready panel.
        self.check_draft(w, cx);
        if let Some(panel) = &mut self.test_panel
            && let State::Blocked(problems) = &panel.state
        {
            // A fresh check owns a fresh list. Keep only an available
            // category, never a previous index or an empty filtered view.
            let group = receipt.origin.group;
            if group != ProblemGroup::All && panel.group_counts()[group as usize] > 0 {
                panel.group = group;
            }
            let index = receipt
                .origin
                .next
                .as_ref()
                .and_then(|next| {
                    problems
                        .iter()
                        .position(|d| panel.group.includes(&d.problem) && next.matches(&d.problem))
                })
                .or_else(|| {
                    panel
                        .selected
                        .filter(|index| panel.problem_position(*index).is_some())
                })
                .or_else(|| panel.problem_indices().next());
            if let Some(index) = index {
                panel.select_problem(index);
                if let Some(position) = panel.problem_position(index) {
                    panel.scroll.scroll_to_item(position);
                }
                cx.notify();
            }
        }
    }
}

impl Panel {
    fn current_draft(&self, studio: &Studio) -> bool {
        self.draft_pin.matches(studio)
            && studio
                .document
                .editable()
                .is_some_and(|draft| Rc::ptr_eq(&self.draft_instance, &draft.debugger_draft))
    }

    fn stale_check(&self, studio: &Studio) -> bool {
        matches!(self.state, State::Ready(_) | State::Blocked(_)) && !self.current_draft(studio)
    }

    fn remount(mut self, studio: &mut Studio, w: &mut Window, cx: &mut Context<Studio>) {
        // Preserve the diagnosed rows, exact selection and same ScrollHandle.
        // Retire every old actionable focus before mounting the results again.
        self.primary = cx.focus_handle().tab_stop(true);
        self.back = cx.focus_handle().tab_stop(true);
        self.condition = cx.focus_handle().tab_stop(true);
        self.help = cx.focus_handle().tab_stop(true);
        self.guide_show = cx.focus_handle().tab_stop(true);
        if let Some(guide) = &mut self.guide {
            // Preserve advisory scroll but retire old Guide paint.
            guide.visit = cx.focus_handle();
        }
        self.review_finding = cx.focus_handle().tab_stop(true);
        self.observed_inspect = cx.focus_handle().tab_stop(true);
        self.group_focus = std::array::from_fn(|_| cx.focus_handle().tab_stop(true));
        self.remount = Some(self.primary.clone());
        w.focus(&self.primary, cx);
        studio.test_panel = Some(self);
        cx.notify();
    }
}

enum State {
    Blocked(Vec<Diagnostic>),
    Ready(Plan),
    Started {
        test: Simulation,
        stop: StopSignal,
        _ticker: gpui::Task<()>,
    },
}

#[derive(Clone, PartialEq, Eq)]
struct ReviewBackPaint {
    back: FocusHandle,
    guide: Option<FocusHandle>,
}

impl ReviewBackPaint {
    fn element_id(&self) -> ElementId {
        match &self.guide {
            Some(guide) => ElementId::from((ElementId::from(guide), "review-guide-back")),
            None => ElementId::from((ElementId::from(&self.back), "review-back")),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct ReviewFindingPaint {
    focus: FocusHandle,
    epoch: u64,
    index: usize,
    node: Id,
    filtered: bool,
}

impl ReviewFindingPaint {
    fn element_id(&self) -> ElementId {
        ElementId::from((
            ElementId::from(&self.focus),
            format!(
                "test-review-finding-{}-{}-{}-{}",
                self.epoch,
                self.index,
                self.node.as_str(),
                self.filtered
            ),
        ))
    }
}

#[derive(Clone, PartialEq, Eq)]
struct GuideShowTarget {
    visit: FocusHandle,
    diagnostic: usize,
    node: Id,
}

impl GuideShowTarget {
    fn element_id(&self) -> ElementId {
        ElementId::NamedChild(
            ElementId::from(&self.visit).into(),
            format!("test-guide-show-step-{}", self.diagnostic).into(),
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
struct ObservedPaint {
    focus: FocusHandle,
    index: usize,
    node: Id,
}

struct ObservedDetail {
    result: ObservedPaint,
    cursor: usize,
    paint: u64,
    back: FocusHandle,
    previous: FocusHandle,
    next: FocusHandle,
    show_in_list: FocusHandle,
    show_in_designer: FocusHandle,
    scroll: ScrollHandle,
}

#[derive(Clone, PartialEq, Eq)]
struct ObservedNeighbour {
    dialog: FocusHandle,
    painted: FocusHandle,
    epoch: u64,
    direction: bool,
    index: usize,
    node: Id,
}

enum Choice {
    Primary,
    Back,
    Condition,
}

enum ResultPresentation {
    Blocked {
        category: &'static str,
        message: String,
        context: String,
        typed_target: Option<String>,
    },
    Observed {
        icon: Icon,
        text: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProblemGroup {
    All,
    Setup,
    Support,
    Limit,
}

impl ProblemGroup {
    const ALL: [Self; 4] = [Self::All, Self::Setup, Self::Support, Self::Limit];

    fn for_problem(problem: &Problem) -> Self {
        match problem {
            Problem::Empty | Problem::Blank(_) | Problem::BlankInput(..) => Self::Setup,
            Problem::Unsupported(..) => Self::Support,
            Problem::TooManyNodes(_) | Problem::TooMuchText(_) => Self::Limit,
        }
    }

    fn includes(self, problem: &Problem) -> bool {
        self == Self::All || self == Self::for_problem(problem)
    }

    fn short(self) -> Msg {
        match self {
            Self::All => Msg::Source("All", "Tất cả"),
            Self::Setup => Msg::Source("Setup", "Cấu hình"),
            Self::Support => Msg::Source("Support", "Hỗ trợ"),
            Self::Limit => Msg::Source("Limits", "Giới hạn"),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct GroupPaint {
    panel: FocusHandle,
    control: FocusHandle,
    epoch: u64,
    target: ProblemGroup,
}

fn problem_category(problem: &Problem, locale: Locale) -> &'static str {
    locale.label(match ProblemGroup::for_problem(problem) {
        ProblemGroup::All => Msg::DraftProblems,
        ProblemGroup::Setup => Msg::Source("Required configuration", "Cấu hình bắt buộc"),
        ProblemGroup::Support => Msg::Source("Simulator support", "Hỗ trợ mô phỏng"),
        ProblemGroup::Limit => Msg::Source("Inspection limit", "Giới hạn kiểm tra"),
    })
}

fn step_problem_display(count: usize, current: Option<usize>, key: &str) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let current = current.filter(|index| *index <= last);
    Some(match key {
        "home" => 0,
        "end" => last,
        "up" => current.map_or(last, |i| i.saturating_sub(1)),
        "down" => current.map_or(0, |i| (i + 1).min(last)),
        _ => return None,
    })
}

// Preserve the original diagnostic/ID; add line-break opportunities only for
// presentation when a stable token is longer than the compact list column.
fn wrapped_technical_text(s: &str) -> String {
    let mut text = String::with_capacity(s.len());
    let mut word = 0;
    for ch in s.chars() {
        if ch.is_whitespace() {
            word = 0;
        } else {
            if word == 20 {
                text.push('\u{200b}');
                word = 0;
            }
            word += 1;
        }
        text.push(ch);
    }
    text
}

fn context(location: &Location, locale: Locale) -> String {
    let (status, step) = match location {
        Location::Main => return locale.label(Msg::DraftMain).into(),
        Location::Active(step) => (locale.label(Msg::DraftActive), step),
        Location::Inactive(step) => (locale.label(Msg::DraftInactive), step),
    };
    let arm = match step.branch {
        Branch::Body => {
            return format!(
                "{status} · {} {}",
                locale.label(Msg::Source("For each", "Lặp từng phần tử")),
                step.parent.as_str()
            );
        }
        Branch::Then => locale.label(Msg::DraftThen),
        Branch::Else => locale.label(Msg::DraftElse),
        Branch::Try | Branch::Catch => {
            return format!(
                "{status} · {} {} / {}",
                locale.label(Msg::Source("Try", "Thử")),
                step.parent.as_str(),
                locale.label(if step.branch == Branch::Try {
                    crate::model::TRY_ARM
                } else {
                    crate::model::CATCH_ARM
                })
            );
        }
    };
    format!("{status} · If {} / {arm}", step.parent.as_str())
}

fn problem_summary(problems: &[Diagnostic], locale: Locale) -> String {
    let label = match problems.last().map(|d| &d.problem) {
        Some(Problem::TooManyNodes(_) | Problem::TooMuchText(_)) => {
            locale.label(Msg::DraftIncomplete)
        }
        _ => locale.label(Msg::DraftProblems),
    };
    format!("{label} · {}", problems.len())
}

fn receipt_shell(theme: Theme, id: ElementId, title: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Dialog)
        .aria_label(title)
        .size_full()
        .bg(rgb(theme.workspace))
        .flex()
        .justify_center()
        .p_4()
        .font_family(adaptive::FAMILY)
        .text_size(px(metrics::BODY))
        .line_height(px(20.))
        .text_color(rgb(theme.ink))
}

fn receipt_card(theme: Theme) -> Div {
    div()
        .w_full()
        .max_w(px(640.))
        .rounded(px(metrics::DIALOG_RADIUS))
        .bg(rgb(theme.panel))
        .flex()
        .flex_col()
        .p_4()
        .gap_3()
}

// The same already-redacted outcome feeds both the receipt and its detail.
// Never look up the source Log text or expand the completed prefix.
fn observed_outcome(outcome: &Outcome, locale: Locale) -> (Icon, String) {
    match outcome {
        Outcome::Message(Some(value)) => (Icon::Log, format!("Log  ·  {value}")),
        Outcome::Message(None) => (Icon::Log, locale.label(Msg::DraftLogHidden).into()),
        Outcome::Branch(true) => (Icon::Branch, locale.label(Msg::DraftTrue).into()),
        Outcome::Branch(false) => (Icon::Branch, locale.label(Msg::DraftFalse).into()),
    }
}

/// The fields and messages the draft still needs, in document order.
pub(super) fn setup_issues(draft: &Draft, locale: Locale) -> Vec<(Option<Id>, String)> {
    let found = Plan::diagnose(draft.document(), &[])
        .err()
        .unwrap_or_default();
    found
        .iter()
        .map(|found| &found.problem)
        .filter(|problem| ProblemGroup::for_problem(problem) == ProblemGroup::Setup)
        .map(|problem| {
            let (step, message) = issue(problem, locale);
            (step.cloned(), message)
        })
        .collect()
}

fn issue(problem: &Problem, locale: Locale) -> (Option<&Id>, String) {
    let (id, message) = match problem {
        Problem::Empty => (None, locale.label(Msg::DraftEmpty)),
        Problem::Blank(id) => (Some(id), locale.label(Msg::DraftMissingMessage)),
        Problem::BlankInput(id, field) => (Some(id), file_form::required(*field, locale)),
        Problem::Unsupported(id, action) => {
            let reason = locale.label(Msg::DraftUnsupported);
            return (Some(id), format!("{action} · {reason}"));
        }
        Problem::TooManyNodes(id) => (Some(id), locale.label(Msg::DraftStepLimit)),
        Problem::TooMuchText(id) => (Some(id), locale.label(Msg::DraftLogLimit)),
    };
    (id, message.to_owned())
}

impl Panel {
    fn control_id(&self, name: &'static str) -> ElementId {
        if self.group_epoch > 0 {
            return ElementId::from((
                ElementId::from(&self.primary),
                format!("{name}-group-{}", self.group_epoch),
            ));
        }
        self.remount.as_ref().map_or_else(
            || ElementId::from(name),
            |visit| ElementId::from((ElementId::from(visit), name)),
        )
    }

    fn review_back_paint(&self) -> Option<ReviewBackPaint> {
        self.review_return.as_ref()?;
        Some(ReviewBackPaint {
            back: self.back.clone(),
            guide: self.guide.as_ref().map(|guide| guide.visit.clone()),
        })
    }

    fn review_finding_node(&self, studio: &Studio) -> Option<&Id> {
        if self.guide.is_some() || !self.current_draft(studio) || self.finding_epoch == u64::MAX {
            return None;
        }
        match &self.selected_problem()?.problem {
            Problem::Blank(node) | Problem::BlankInput(node, _) | Problem::Unsupported(node, _) => {
                Some(node)
            }
            Problem::Empty | Problem::TooManyNodes(_) | Problem::TooMuchText(_) => None,
        }
    }

    fn review_finding_missing(&self, studio: &Studio, c: &App) -> bool {
        self.review_finding_node(studio).is_some_and(|node| {
            self.review_return.as_ref().is_some_and(|review| {
                review.matches(studio, c) && !review.finding_visible(studio, c, node)
            })
        })
    }

    fn review_finding_paint(&self, studio: &Studio, c: &App) -> Option<ReviewFindingPaint> {
        let node = self.review_finding_node(studio)?;
        let review = self.review_return.as_ref()?;
        review
            .finding_inspectable(studio, c, node)
            .then(|| ReviewFindingPaint {
                focus: self.review_finding.clone(),
                epoch: self.finding_epoch,
                index: self.selected.expect("selected diagnostic"),
                node: node.clone(),
                filtered: !review.finding_visible(studio, c, node),
            })
    }

    fn select_problem(&mut self, index: usize) {
        if self.selected != Some(index) {
            self.finding_epoch = self.finding_epoch.saturating_add(1);
            self.selected = Some(index);
        }
    }

    // A running test exposes progress, never a navigation target. Stopping
    // makes only the completed prefix available for inspection.
    fn rows(&self) -> usize {
        match &self.state {
            State::Blocked(problems)
                if !matches!(problems.first().map(|d| &d.problem), Some(Problem::Empty)) =>
            {
                problems.len()
            }
            State::Started { test, .. } if test.status() != Status::Running => test.results().len(),
            _ => 0,
        }
    }

    fn problem_indices(&self) -> impl Iterator<Item = usize> + '_ {
        let slice: &[Diagnostic] = match &self.state {
            State::Blocked(problems) if self.rows() > 0 => problems,
            _ => &[],
        };
        slice
            .iter()
            .enumerate()
            .filter_map(|(raw, item)| self.group.includes(&item.problem).then_some(raw))
    }

    fn problem_position(&self, raw: usize) -> Option<usize> {
        self.problem_indices().position(|visible| visible == raw)
    }

    fn group_counts(&self) -> [usize; 4] {
        let mut counts = [0; 4];
        if let State::Blocked(problems) = &self.state
            && self.rows() > 0
        {
            for item in problems {
                counts[0] += 1;
                counts[ProblemGroup::for_problem(&item.problem) as usize] += 1;
            }
        }
        counts
    }

    fn group_paint(&self, target: ProblemGroup, studio: &Studio) -> Option<GroupPaint> {
        if self.guide.is_some() || !self.current_draft(studio) || self.group_epoch == u64::MAX {
            return None;
        }
        let counts = self.group_counts();
        (counts[1..].iter().filter(|&&count| count > 0).count() >= 2 && counts[target as usize] > 0)
            .then(|| GroupPaint {
                panel: self.primary.clone(),
                control: self.group_focus[target as usize].clone(),
                epoch: self.group_epoch,
                target,
            })
    }

    fn problem_page(&self, forward: bool) -> Option<usize> {
        if self.guide.is_some() || !matches!(self.state, State::Blocked(_)) {
            return None;
        }
        let rows = self.problem_indices().count();
        let current = self.problem_position(self.selected?)?;
        let position = self.measured_page(rows, current, forward)?;
        self.problem_indices().nth(position)
    }

    fn observed_page(&self, forward: bool) -> Option<usize> {
        if self.guide.is_some()
            || self.observed_detail.is_some()
            || self.scroll.bounds().size.width <= px(0.)
        {
            return None;
        }
        let rows = self.rows();
        // A terminal receipt starts at its tail, without a selected row.
        let current = self.selected.unwrap_or(rows.checked_sub(1)?);
        self.completed_receipt_row(current)?;
        let position = self.measured_page(rows, current, forward)?;
        self.completed_receipt_row(position)?;
        Some(position)
    }

    fn measured_page(&self, rows: usize, current: usize, forward: bool) -> Option<usize> {
        let page = self.scroll.bounds().size.height;
        if page <= px(0.) {
            return None;
        }
        let anchor = self.scroll.bounds_for_item(current)?.top();
        let mut index = current;
        while let Some(next) = if forward {
            (index + 1 < rows).then_some(index + 1)
        } else {
            index.checked_sub(1)
        } {
            let top = self.scroll.bounds_for_item(next)?.top();
            let distance = if forward { top - anchor } else { anchor - top };
            if distance > page {
                // A wrapped row can exceed the viewport; still move one row.
                return Some(if index == current { next } else { index });
            }
            index = next;
        }
        Some(index)
    }

    fn observed_step(&self, studio: &Studio) -> Option<(usize, &Step)> {
        if !self.current_draft(studio) {
            return None;
        }
        let index = self.selected?;
        Some((index, self.completed_receipt_row(index)?))
    }

    fn completed_receipt_row(&self, index: usize) -> Option<&Step> {
        let State::Started { test, .. } = &self.state else {
            return None;
        };
        if test.status() == Status::Running {
            return None;
        }
        test.results().get(index)
    }

    fn observed_neighbour(&self, studio: &Studio, forward: bool) -> Option<ObservedNeighbour> {
        let detail = self.observed_detail.as_ref()?;
        if detail.paint == u64::MAX || self.observed_paint(studio).as_ref() != Some(&detail.result)
        {
            return None;
        }
        let index = if forward {
            detail.cursor.checked_add(1)?
        } else {
            detail.cursor.checked_sub(1)?
        };
        let node = self.completed_receipt_row(index)?.id.clone();
        Some(ObservedNeighbour {
            dialog: detail.back.clone(),
            painted: if forward {
                detail.next.clone()
            } else {
                detail.previous.clone()
            },
            epoch: detail.paint,
            direction: forward,
            index,
            node,
        })
    }

    fn observed_paint(&self, studio: &Studio) -> Option<ObservedPaint> {
        let (index, step) = self.observed_step(studio)?;
        Some(ObservedPaint {
            focus: self.observed_inspect.clone(),
            index,
            node: step.id.clone(),
        })
    }

    fn target(&self, locale: Locale) -> Option<&Id> {
        let index = self.selected?;
        match &self.state {
            State::Blocked(_) => issue(&self.selected_problem()?.problem, locale).0,
            State::Started { test, .. } if test.status() != Status::Running => {
                Some(&test.results().get(index)?.id)
            }
            _ => None,
        }
    }

    fn selected_problem(&self) -> Option<&Diagnostic> {
        let State::Blocked(problems) = &self.state else {
            return None;
        };
        problems
            .get(self.selected?)
            .filter(|item| self.group.includes(&item.problem))
    }

    fn controlling_if(&self) -> Option<&Id> {
        match &self.selected_problem()?.location {
            Location::Main => None,
            Location::Active(step) | Location::Inactive(step) => Some(&step.parent),
        }
    }

    fn guide_show_step(&self, studio: &Studio) -> Option<GuideShowTarget> {
        let index = self.selected?;
        let (Problem::Blank(id) | Problem::BlankInput(id, _)) = &self.selected_problem()?.problem
        else {
            // Non-repair diagnostics already have their ordinary Show step.
            return None;
        };
        let guide = self.guide.as_ref()?;
        if !self.current_draft(studio) {
            return None;
        }
        let draft = studio.document.editable()?;
        (draft.document().id() == &self.workflow && draft.action_target_for(id).is_some()).then(
            || GuideShowTarget {
                visit: guide.visit.clone(),
                diagnostic: index,
                node: id.clone(),
            },
        )
    }

    fn selected_typed_target(&self, studio: &Studio) -> Option<String> {
        let Problem::BlankInput(id, missing) = &self.selected_problem()?.problem else {
            return None;
        };
        if !self.current_draft(studio) {
            return None;
        }
        let draft = studio.document.editable()?;
        if draft.document().id() != &self.workflow {
            return None;
        }

        // Only look up the reported stable node in the authored structure.
        // This is a bounded presentation lookup, not another diagnostic pass:
        // do not inspect action inputs, binding values or resource contents.
        let mut pending = vec![draft.document().body().iter()];
        for _ in 0..64 {
            let node = loop {
                if let Some(node) = pending.last_mut()?.next() {
                    break node;
                }
                pending.pop();
            };
            match node {
                Node::Action { id: found, action } if found == id => {
                    let entry = binding_entry(action)?;
                    let field = entry.fields().find(|f| {
                        f.key == missing.key()
                            && f.role == lensweft_catalog::Role::Input
                            && f.ty == lensweft_catalog::FieldType::Text
                            && f.required
                    })?;
                    let l = studio.locale;
                    let name = l.label(crate::catalog::binding_label(field)?);
                    let input = l.label(Msg::Source("Text input", "Đầu vào Text"));
                    let required = l.label(Msg::Required);
                    let action = l.label(entry.title);
                    return Some(format!("{action} · {name} · {input} · {required}"));
                }
                Node::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    pending.push(else_body.iter());
                    pending.push(then_body.iter());
                }
                _ => {}
            }
        }
        None
    }

    fn repair_field(
        &self,
        draft: &Draft,
    ) -> Option<(&'static Entry, &'static lensweft_catalog::Field)> {
        let Problem::BlankInput(id, missing) = &self.selected_problem()?.problem else {
            return None;
        };
        let Node::Action {
            id: selected,
            action,
        } = draft.selected_node()?
        else {
            return None;
        };
        if id != selected {
            return None;
        }
        let entry = binding_entry(action)?;
        let field = entry
            .fields()
            .find(|f| f.role == lensweft_catalog::Role::Input && f.key == missing.key())?;
        Some((entry, field))
    }

    fn row(
        &self,
        index: usize,
        id: &Id,
        item: ResultPresentation,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> impl IntoElement {
        let selected = self.selected == Some(index);
        let problem = matches!(&item, ResultPresentation::Blocked { .. });
        let painted = self.primary.clone();
        let group_epoch = self.group_epoch;
        let row_id = if problem && group_epoch > 0 {
            ElementId::from((
                ElementId::from(&painted),
                format!("test-row-{group_epoch}-{index}"),
            ))
        } else {
            ElementId::from(("test-row", index))
        };
        let label = format!("{}   {}", index + 1, id.as_str());
        let accessible = match &item {
            ResultPresentation::Blocked {
                category,
                message,
                context,
                typed_target,
            } => {
                let detail = typed_target
                    .as_ref()
                    .map_or_else(String::new, |value| format!(" · {value}"));
                format!("{category} · {message} · {context}{detail} · {label}")
            }
            ResultPresentation::Observed { text, .. } => format!("{label} · {text}"),
        };
        div()
            .id(row_id)
            .debug_selector(move || format!("test-row-{index}"))
            .border_t_1()
            .border_color(rgb(theme.border))
            .p_2()
            .when(self.rows() > 0, |row| {
                row.role(Role::ListBoxOption)
                    .aria_label(accessible)
                    .aria_selected(selected)
                    .when(selected, |row| {
                        row.aria_active_descendant().bg(rgb(theme.selection))
                    })
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(theme.hover)))
                    .on_click(cx.listener(move |studio, _, w, c| {
                        if problem {
                            if studio
                                .test_panel
                                .as_ref()
                                .is_some_and(|p| p.group_epoch == group_epoch)
                            {
                                studio.select_test_problem(&painted, index, w, c);
                            }
                        } else if studio.test_panel.as_ref().is_some_and(|panel| {
                            panel.observed_detail.is_none()
                                && panel.primary == painted
                                && painted.is_rendered(w)
                                && panel.current_draft(studio)
                                && index < panel.rows()
                        }) && let Some(panel) = &mut studio.test_panel
                        {
                            panel.selected = Some(index);
                            studio.test_action(Choice::Primary, w, c);
                        }
                    }))
            })
            .child(match item {
                ResultPresentation::Blocked {
                    category,
                    message,
                    context,
                    typed_target,
                } => {
                    let format_context = wrapped_technical_text(&context);
                    let stable = wrapped_technical_text(id.as_str());
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(div().flex_none().child(Icon::Info.glyph(theme.muted)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(
                                    div()
                                        .text_size(px(metrics::CAPTION))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(category),
                                )
                                .child(div().mt_1().child(message))
                                .when_some(typed_target, |row, target| {
                                    row.child(
                                        div()
                                            .id("test-row-typed-target")
                                            .debug_selector(|| "test-row-typed-target".into())
                                            .mt_1()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(target),
                                    )
                                })
                                .child(
                                    div()
                                        .mt_1()
                                        .text_color(rgb(theme.muted))
                                        .child(format_context),
                                )
                                .child(
                                    div()
                                        .id("test-row-stable-id")
                                        .debug_selector(move || {
                                            format!("test-row-stable-id-{index}")
                                        })
                                        .text_size(px(metrics::CAPTION))
                                        .text_color(rgb(theme.muted))
                                        .child(stable),
                                ),
                        )
                        .into_any_element()
                }
                ResultPresentation::Observed { icon, text } => div()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .text_color(rgb(if selected { theme.accent } else { theme.muted }))
                            .child(icon.glyph(theme.muted))
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .when(self.rows() > 0, |row| {
                                row.child(Icon::Right.glyph(theme.muted))
                            }),
                    )
                    .child(div().mt_1().child(text))
                    .into_any_element(),
            })
    }
}

impl Studio {
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn draft_check_ready_for_test(&self) -> bool {
        self.test_panel
            .as_ref()
            .is_some_and(|panel| matches!(panel.state, State::Ready(_)))
    }

    pub(super) fn check_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_draft_with_caller(None, window, cx);
    }

    pub(super) fn check_draft_from_review(
        &mut self,
        review: super::debugger::ReviewReturn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_draft_with_caller(Some(review), window, cx);
    }

    fn check_draft_with_caller(
        &mut self,
        review: Option<super::debugger::ReviewReturn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(draft_pin) = DraftPin::current(self) else {
            return;
        };
        let workflow = draft.document().id().clone();
        let draft_instance = draft.debugger_draft.clone();
        let revision = draft.document().revision();
        let state = match Plan::diagnose(draft.document(), &crate::model::SAMPLE_MESSAGES) {
            Ok(plan) => State::Ready(plan),
            Err(problem) => State::Blocked(problem),
        };
        self.log_recheck = None;
        self.cancel_navigation();
        self.cancel_resize();
        cx.stop_active_drag(window);
        let primary = cx.focus_handle().tab_stop(true);
        window.focus(&primary, cx);
        self.test_panel = Some(Panel {
            draft_pin,
            draft_instance,
            review_return: review,
            workflow,
            revision,
            selected: matches!(state, State::Blocked(_)).then_some(0),
            state,
            primary,
            back: cx.focus_handle().tab_stop(true),
            condition: cx.focus_handle().tab_stop(true),
            help: cx.focus_handle().tab_stop(true),
            guide_show: cx.focus_handle().tab_stop(true),
            review_finding: cx.focus_handle().tab_stop(true),
            observed_inspect: cx.focus_handle().tab_stop(true),
            observed_detail: None,
            finding_epoch: 0,
            group: ProblemGroup::All,
            group_selection: [None; ProblemGroup::ALL.len()],
            group_epoch: 0,
            group_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            remount: None,
            guide: None,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    fn select_test_problem(
        &mut self,
        painted: &FocusHandle,
        index: usize,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        // A blocked list-box option selects a diagnostic for Help or the
        // explicit footer action. A retained click must not select a row in a
        // fresh panel (even with the same wire) or while its Guide owns the view.
        let Some(panel) = self.test_panel.as_ref().filter(|panel| {
            &panel.primary == painted
                && panel.primary.is_rendered(w)
                && panel.current_draft(self)
                && panel.guide.is_none()
                && matches!(panel.state, State::Blocked(_))
                && panel.problem_position(index).is_some()
        }) else {
            return;
        };
        let position = panel
            .problem_position(index)
            .expect("current visible diagnostic");
        let focus = panel.primary.clone();
        let panel = self.test_panel.as_mut().expect("current Problems");
        panel.select_problem(index);
        panel.scroll.scroll_to_item(position);
        w.focus(&focus, c);
        c.notify();
    }

    fn group_current(&self, paint: &GroupPaint, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.debugger.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.live_presentation.is_none()
            && paint.control.is_rendered(w)
            && self
                .test_panel
                .as_ref()
                .is_some_and(|p| p.group_paint(paint.target, self).as_ref() == Some(paint))
    }

    fn choose_problem_group(&mut self, paint: &GroupPaint, w: &mut Window, c: &mut Context<Self>) {
        if !paint.control.is_focused(w) || !self.group_current(paint, w, c) {
            return;
        }
        let panel = self.test_panel.as_mut().expect("current Blocked Problems");
        if panel.group == paint.target {
            return;
        }
        panel.group_selection[panel.group as usize] = panel.selected;
        panel.group = paint.target;
        panel.group_epoch = panel.group_epoch.saturating_add(1);
        panel.finding_epoch = panel.finding_epoch.saturating_add(1);
        let visible = panel
            .selected
            .filter(|&index| panel.problem_position(index).is_some());
        let parked = panel.group_selection[paint.target as usize]
            .filter(|&index| panel.problem_position(index).is_some());
        // Entering All follows the live diagnostic. A named scope owns a
        // separate bookmark while that exact diagnostic is still projected.
        let raw = (if paint.target == ProblemGroup::All {
            visible.or(parked)
        } else {
            parked.or(visible)
        })
        .or_else(|| panel.problem_indices().next());
        panel.selected = raw;
        panel.scroll = ScrollHandle::new();
        if let Some(position) = raw.and_then(|index| panel.problem_position(index)) {
            panel.scroll.scroll_to_item(position);
        }
        c.notify();
    }

    fn problem_group_button(
        &self,
        paint: GroupPaint,
        panel: &Panel,
        count: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = self.locale.label(paint.target.short());
        let key = paint.target as usize;
        let press = paint.clone();
        let active = panel.group == paint.target;
        button(
            theme,
            ElementId::from((
                ElementId::from(&paint.control),
                format!("test-group-{}-{key}", paint.epoch),
            )),
        )
        .debug_selector(move || format!("test-group-{key}"))
        .track_focus(&paint.control)
        .aria_label(format!("{label} · {count}"))
        .aria_toggled(if active {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .px_2()
        .when(active, |b| b.bg(rgb(theme.selection)))
        .child(format!("{label} · {count}"))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, _: &gpui::MouseDownEvent, w, c| {
                if !s.group_current(&press, w, c) {
                    w.prevent_default();
                    c.stop_propagation();
                }
            }),
        )
        .on_click(cx.listener(move |s, click, w, c| {
            if let gpui::ClickEvent::Keyboard(key) = click
                && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
            {
                return;
            }
            s.choose_problem_group(&paint, w, c);
        }))
    }

    fn review_back_is_current(&self, painted: &ReviewBackPaint, w: &Window) -> bool {
        self.test_panel.as_ref().is_some_and(|panel| {
            painted.back.is_rendered(w) && panel.review_back_paint().as_ref() == Some(painted)
        })
    }

    fn review_finding_current(&self, paint: &ReviewFindingPaint, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.debugger.is_none()
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.live_presentation.is_none()
            && paint.focus.is_rendered(w)
            && self
                .test_panel
                .as_ref()
                .is_some_and(|panel| panel.review_finding_paint(self, c).as_ref() == Some(paint))
    }

    fn review_selected_finding(
        &mut self,
        paint: &ReviewFindingPaint,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !paint.focus.is_focused(w) || !self.review_finding_current(paint, w, c) {
            return;
        }
        let Some(mut panel) = self.test_panel.take() else {
            return;
        };
        let Some(finding) = panel.selected_problem() else {
            return;
        };
        let summary = issue(&finding.problem, self.locale).1;
        if let Some(review) = panel.review_return.take() {
            self.restore_review_finding(
                review,
                &paint.node,
                summary,
                FindingReturn(Box::new(panel)),
                w,
                c,
            );
        }
    }

    fn show_observed_detail(
        &mut self,
        painted: &ObservedPaint,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !painted.focus.is_rendered(w)
            || !self.test_panel.as_ref().is_some_and(|panel| {
                panel.observed_detail.is_none()
                    && panel.observed_paint(self).as_ref() == Some(painted)
            })
        {
            return;
        }
        let back = c.focus_handle().tab_stop(true);
        let panel = self.test_panel.as_mut().expect("current observed result");
        panel.observed_detail = Some(ObservedDetail {
            result: painted.clone(),
            cursor: painted.index,
            paint: 0,
            back: back.clone(),
            previous: c.focus_handle().tab_stop(true),
            next: c.focus_handle().tab_stop(true),
            show_in_list: c.focus_handle().tab_stop(true),
            show_in_designer: c.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        });
        w.focus(&back, c);
        c.notify();
    }

    fn close_observed_detail(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.test_panel.as_ref().filter(|panel| {
            panel
                .observed_detail
                .as_ref()
                .is_some_and(|detail| &detail.back == painted && painted.is_rendered(w))
        }) else {
            return;
        };
        let current = panel
            .observed_detail
            .as_ref()
            .is_some_and(|detail| panel.observed_paint(self).as_ref() == Some(&detail.result));
        let mut panel = self.test_panel.take().expect("current observed detail");
        if current {
            // The parent visit (including the native list offset and selected
            // row) survives, but old painted list/Inspect actions do not.
            panel.observed_detail = None;
            panel.remount(self, w, c);
            let fresh = self
                .test_panel
                .as_ref()
                .expect("remounted list")
                .observed_inspect
                .clone();
            w.focus(&fresh, c);
        } else {
            // A same-wire replacement is not entitled to the old receipt.
            w.focus(&self.focus, c);
            c.notify();
        }
    }

    fn show_observed_result_in_list(
        &mut self,
        source: &FocusHandle,
        epoch: u64,
        index: usize,
        node: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !source.is_rendered(w)
            || !self.test_panel.as_ref().is_some_and(|panel| {
                panel.observed_detail.as_ref().is_some_and(|detail| {
                    detail.show_in_list == *source
                        && detail.paint == epoch
                        && detail.cursor == index
                        && panel.observed_paint(self).as_ref() == Some(&detail.result)
                        && panel
                            .completed_receipt_row(index)
                            .is_some_and(|step| &step.id == node)
                })
            })
        {
            return;
        }
        let mut panel = self.test_panel.take().expect("current result detail");
        panel.observed_detail = None;
        panel.selected = Some(index);
        panel.scroll.scroll_to_item(index);
        panel.remount(self, w, c);
    }

    fn show_observed_result_in_designer(
        &mut self,
        source: &FocusHandle,
        epoch: u64,
        index: usize,
        node: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.blocked(c)
            || self.binding_lens.is_some()
            || self.variables.is_some()
            || self.live_presentation.is_some()
            || self.debugger.is_some()
            || !w.is_window_active()
            || !source.is_rendered(w)
            || !self.test_panel.as_ref().is_some_and(|panel| {
                panel.observed_detail.as_ref().is_some_and(|detail| {
                    detail.show_in_designer == *source
                        && detail.paint == epoch
                        && detail.cursor == index
                        && panel.observed_paint(self).as_ref() == Some(&detail.result)
                        && panel
                            .completed_receipt_row(index)
                            .is_some_and(|step| &step.id == node)
                })
            })
        {
            return;
        }
        self.reveal_test_step_in_designer(node.clone(), w, c);
    }

    fn browse_observed_neighbour(
        &mut self,
        target: &ObservedNeighbour,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !target.dialog.is_rendered(w)
            || !target.painted.is_rendered(w)
            || !self.test_panel.as_ref().is_some_and(|panel| {
                panel.observed_neighbour(self, target.direction).as_ref() == Some(target)
            })
        {
            return;
        }
        let detail = self
            .test_panel
            .as_mut()
            .and_then(|p| p.observed_detail.as_mut())
            .expect("validated receipt detail");
        detail.cursor = target.index;
        detail.paint += 1;
        detail.scroll.set_offset(point(px(0.), px(0.)));
        // Never leave focus on a direction button that may retire at a boundary.
        w.focus(&detail.back, c);
        c.notify();
    }

    fn observed_detail_view(
        &self,
        panel: &Panel,
        detail: &ObservedDetail,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = self.locale;
        let title = locale.label(Msg::Source("Result detail", "Chi tiết kết quả"));
        let close = locale.label(Msg::Back);
        let back_label = locale.label(Msg::Source("Back to results", "Quay lại kết quả"));
        let back = detail.back.clone();
        let current = panel.observed_paint(self).as_ref() == Some(&detail.result);
        let step = current
            .then(|| panel.completed_receipt_row(detail.cursor))
            .flatten();
        let previous = panel.observed_neighbour(self, false);
        let next = panel.observed_neighbour(self, true);
        let keyboard_previous = previous.clone();
        let keyboard_next = next.clone();
        let show_in_list = step
            .filter(|_| detail.cursor != detail.result.index)
            .map(|step| {
                (
                    detail.show_in_list.clone(),
                    detail.paint,
                    detail.cursor,
                    step.id.clone(),
                )
            });
        let keyboard_show = show_in_list.clone();
        let show_in_designer = step.map(|step| {
            (
                detail.show_in_designer.clone(),
                detail.paint,
                detail.cursor,
                step.id.clone(),
            )
        });
        let keyboard_designer = show_in_designer.clone();
        let direction = |target: ObservedNeighbour| {
            let (id, label, accessible) = if target.direction {
                (
                    "test-observed-next",
                    locale.label(Msg::Source("Next", "Tiếp")),
                    locale.label(Msg::Source("Next result", "Kết quả tiếp theo")),
                )
            } else {
                (
                    "test-observed-previous",
                    locale.label(Msg::Source("Previous", "Trước")),
                    locale.label(Msg::Source("Previous result", "Kết quả trước")),
                )
            };
            button(
                theme,
                (
                    ElementId::from(&target.painted),
                    format!("{id}-{}", target.epoch),
                ),
            )
            .debug_selector(move || id.into())
            .track_focus(&target.painted)
            .aria_label(accessible)
            .px_2()
            .child(label)
            .on_click(cx.listener(move |s, _, w, c| s.browse_observed_neighbour(&target, w, c)))
        };
        receipt_shell(
            theme,
            ElementId::from((ElementId::from(&detail.back), "draft-observed-detail")),
            title,
        )
        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
            let from_previous = keyboard_previous
                .as_ref()
                .filter(|p| p.painted.is_focused(w));
            let from_next = keyboard_next.as_ref().filter(|p| p.painted.is_focused(w));
            let from_show = keyboard_show
                .as_ref()
                .filter(|(focus, ..)| focus.is_focused(w));
            let from_designer = keyboard_designer
                .as_ref()
                .filter(|(focus, ..)| focus.is_focused(w));
            let focused = back.is_focused(w)
                || from_previous.is_some()
                || from_next.is_some()
                || from_show.is_some()
                || from_designer.is_some();
            let mods = e.keystroke.modifiers;
            if !focused {
                return;
            }
            match e.keystroke.key.as_str() {
                "tab" if mods == Modifiers::default() || mods == Modifiers::shift() => {
                    let controls = [
                        Some(&back),
                        keyboard_previous.as_ref().map(|p| &p.painted),
                        keyboard_next.as_ref().map(|p| &p.painted),
                        keyboard_designer.as_ref().map(|(focus, ..)| focus),
                        keyboard_show.as_ref().map(|(focus, ..)| focus),
                    ]
                    .into_iter()
                    .flatten()
                    .filter(|f| f.is_rendered(w))
                    .collect::<Vec<_>>();
                    if let Some(index) = controls.iter().position(|f| f.is_focused(w)) {
                        let advance = if mods.shift { controls.len() - 1 } else { 1 };
                        w.focus(controls[(index + advance) % controls.len()], c);
                    }
                }
                _ if mods != Modifiers::default() => return,
                "escape" => {
                    if !e.is_held {
                        s.close_observed_detail(&back, w, c);
                    }
                }
                "enter" | "space" => {
                    if !e.is_held {
                        if let Some(target) = from_previous.or(from_next) {
                            s.browse_observed_neighbour(target, w, c);
                        } else if let Some((focus, epoch, index, node)) = from_designer {
                            s.show_observed_result_in_designer(focus, *epoch, *index, node, w, c);
                        } else if let Some((focus, epoch, index, node)) = from_show {
                            s.show_observed_result_in_list(focus, *epoch, *index, node, w, c);
                        } else {
                            s.close_observed_detail(&back, w, c);
                        }
                    }
                }
                "left" | "right" => {
                    let target = if e.keystroke.key == "left" {
                        &keyboard_previous
                    } else {
                        &keyboard_next
                    };
                    if !e.is_held
                        && let Some(target) = target
                    {
                        s.browse_observed_neighbour(target, w, c);
                    }
                }
                "pageup" | "pagedown" | "up" | "down" | "home" | "end" => {
                    let Some(detail) = s
                        .test_panel
                        .as_ref()
                        .and_then(|p| p.observed_detail.as_ref())
                        .filter(|d| d.back == back)
                    else {
                        return;
                    };
                    let scroll = &detail.scroll;
                    let end = -scroll.max_offset().y;
                    let offset = scroll.offset();
                    let target = match e.keystroke.key.as_str() {
                        "home" => px(0.),
                        "end" => end,
                        "pageup" => offset.y + scroll.bounds().size.height,
                        "pagedown" => offset.y - scroll.bounds().size.height,
                        "up" => offset.y + px(20.),
                        _ => offset.y - px(20.),
                    };
                    scroll.set_offset(point(offset.x, target.clamp(end, px(0.))));
                    c.notify();
                }
                _ => return,
            }
            w.prevent_default();
            c.stop_propagation();
        }))
        .child(
            receipt_card(theme)
                .child(
                    div()
                        .id("draft-test-observed-detail-heading")
                        .role(Role::Heading)
                        .aria_level(1)
                        .aria_label(title)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(metrics::HEADING))
                        .child(title),
                )
                .child(
                    div()
                        .text_color(rgb(theme.muted))
                        .child(locale.label(Msg::DraftScope)),
                )
                .child(
                    div()
                        .id("test-observed-detail")
                        .debug_selector(|| "test-observed-detail".into())
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&detail.scroll)
                        .when_some(step, |view, step| {
                            let (_, outcome) = observed_outcome(&step.outcome, locale);
                            let position = format!("{} · {}", detail.cursor + 1, step.id.as_str());
                            let badge = step.id.clone();
                            view.child(
                                div()
                                    .id("draft-test-observed-position-heading")
                                    .debug_selector(move || {
                                        format!("test-observed-step-{}", badge.as_str())
                                    })
                                    .role(Role::Heading)
                                    .aria_level(2)
                                    .aria_label(position.clone())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(wrapped_technical_text(&position)),
                            )
                            .child(
                                div()
                                    .id("test-observed-outcome")
                                    .debug_selector(|| "test-observed-outcome".into())
                                    .mt_3()
                                    .whitespace_normal()
                                    .child(outcome),
                            )
                        })
                        .when(step.is_none(), |view| {
                            let label = locale.label(Msg::Source(
                                "The draft changed. This result is no longer available.",
                                "Bản nháp đã thay đổi. Kết quả này không còn khả dụng.",
                            ));
                            view.child(
                                div()
                                    .id("test-observed-unavailable")
                                    .role(Role::Status)
                                    .aria_label(label)
                                    .child(label),
                            )
                        }),
                )
                .when_some(show_in_designer, |card, (focus, epoch, index, node)| {
                    let label = locale.label(Msg::Source(
                        "Show step in Designer",
                        "Hiện bước trong Designer",
                    ));
                    card.child(
                        button(
                            theme,
                            (
                                ElementId::from(&focus),
                                format!("observed-designer-{epoch}"),
                            ),
                        )
                        .debug_selector(|| "test-observed-show-in-designer".into())
                        .track_focus(&focus)
                        .aria_label(label)
                        .px_2()
                        .child(label)
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.show_observed_result_in_designer(&focus, epoch, index, &node, w, c);
                        })),
                    )
                })
                .when_some(show_in_list, |card, (focus, epoch, index, node)| {
                    let label =
                        locale.label(Msg::Source("Select in results", "Chọn trong kết quả"));
                    card.child(
                        button(
                            theme,
                            (ElementId::from(&focus), format!("observed-select-{epoch}")),
                        )
                        .debug_selector(|| "test-observed-select-in-results".into())
                        .track_focus(&focus)
                        .aria_label(label)
                        .px_2()
                        .child(label)
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.show_observed_result_in_list(&focus, epoch, index, &node, w, c);
                        })),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_end()
                        .gap_2()
                        .when_some(previous, |footer, target| footer.child(direction(target)))
                        .when_some(next, |footer, target| footer.child(direction(target)))
                        .child({
                            let painted = detail.back.clone();
                            button(theme, (ElementId::from(&detail.back), "observed-back"))
                                .debug_selector(|| "test-observed-back".into())
                                .px_3()
                                .track_focus(&detail.back)
                                .aria_label(back_label)
                                .child(close)
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.close_observed_detail(&painted, w, c);
                                }))
                        }),
                ),
        )
        .into_any_element()
    }

    fn test_action(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .test_panel
            .as_ref()
            .is_some_and(|panel| panel.observed_detail.is_some())
        {
            return;
        }
        let Some(mut panel) = self.test_panel.take() else {
            return;
        };
        if !matches!(choice, Choice::Back) && panel.stale_check(self) {
            // A late native callback must not configure or navigate a
            // replacement Draft, even if it has the same wire and revision.
            self.test_panel = Some(panel);
            cx.notify();
            return;
        }
        if matches!(choice, Choice::Back) && panel.guide.take().is_some() {
            // Back from the nested Guide keeps the same diagnostics visit
            // and list scroll, while retiring its painted controls.
            panel.remount(self, window, cx);
            return;
        }
        if matches!(choice, Choice::Condition) && panel.controlling_if().is_none() {
            self.test_panel = Some(panel);
            return;
        }
        if matches!(choice, Choice::Back)
            && matches!(panel.state, State::Ready(_) | State::Blocked(_))
            && panel.guide.is_none()
            && panel.current_draft(self)
            && let Some(review) = panel.review_return.take()
            && self.restore_checked_review(review, window, cx)
        {
            return;
        }
        let repair_guide = panel.guide.is_some()
            && matches!(
                panel.selected_problem().map(|d| &d.problem),
                Some(Problem::Blank(_) | Problem::BlankInput(..))
            );
        let same_draft = panel.current_draft(self);
        if matches!(choice, Choice::Primary) && repair_guide && !same_draft {
            self.test_panel = Some(panel);
            return;
        }
        let retain_repair = matches!(choice, Choice::Primary)
            && (panel.guide.is_none() || repair_guide)
            && same_draft
            && panel
                .review_return
                .as_ref()
                .is_none_or(|review| review.matches(self, cx));
        let mut reveal = false;
        let mut repair = None;
        match panel.state {
            State::Ready(plan) if matches!(choice, Choice::Primary) => {
                // Back from the preflight is reciprocal. Once simulation starts,
                // retain the existing Stop/Done and result-reveal journey.
                panel.review_return = None;
                let stop = StopSignal::default();
                let test = plan.start(&stop);
                let executor = cx.background_executor().clone();
                let ticker = cx.spawn(async move |this, cx| {
                    loop {
                        executor.timer(Duration::from_millis(300)).await;
                        let running = this.update(cx, |studio, cx| {
                            let Some(Panel {
                                state: State::Started { test, .. },
                                scroll,
                                ..
                            }) = &mut studio.test_panel
                            else {
                                return false;
                            };
                            // Stop may have unlocked inspection while this tick slept.
                            if test.status() != Status::Running {
                                return false;
                            }
                            let status = test.advance();
                            scroll.scroll_to_bottom();
                            cx.notify();
                            status == Status::Running
                        });
                        if !matches!(running, Ok(true)) {
                            break;
                        }
                    }
                });
                panel.state = State::Started {
                    test,
                    stop,
                    _ticker: ticker,
                };
                self.test_panel = Some(panel);
            }
            State::Started {
                ref mut test,
                ref stop,
                ..
            } if test.status() == Status::Running => {
                stop.stop();
                test.advance();
                self.test_panel = Some(panel);
            }
            _ => {
                let target = match choice {
                    Choice::Primary => panel.target(self.locale),
                    Choice::Condition => panel.controlling_if(),
                    Choice::Back => None,
                };
                if same_draft
                    && let Some(id) = target
                    && let Some(draft) = self.document.editable_mut()
                    && draft.document().id() == &panel.workflow
                    && draft.document().revision() == panel.revision
                {
                    let previous_selection = retain_repair.then(|| draft.selected.clone());
                    let drawer = self.workbench.drawer;
                    draft.selected = Some(id.clone());
                    self.workbench.drawer = None;
                    reveal = true;
                    if matches!(choice, Choice::Primary) {
                        // Only a blank Log diagnostic opens the editor. A masked
                        // simulation result and the controlling If just navigate.
                        if matches!(
                            panel.selected_problem().map(|d| &d.problem),
                            Some(Problem::Blank(_))
                        ) && let Some((binding, text)) = draft.message_target()
                            && text.trim().is_empty()
                        {
                            let target = id.clone();
                            let continuation = previous_selection.map(|previous_selection| {
                                StandaloneRepairReturn {
                                    panel: Box::new(panel),
                                    previous_selection,
                                    target,
                                    kind: StandaloneRepairKind::BlankLog,
                                    drawer,
                                }
                            });
                            self.edit_message(window, cx);
                            if let Some(edit) = self.property.as_mut().filter(|edit| {
                                edit.json.is_none()
                                    && edit.file_info.is_none()
                                    && edit.target == binding
                            }) {
                                edit.standalone_repair = continuation;
                            }
                            return;
                        }
                        if let Some((entry, field)) = panel.repair_field(draft) {
                            let target = id.clone();
                            let continuation = previous_selection.map(|previous_selection| {
                                StandaloneRepairReturn {
                                    panel: Box::new(panel),
                                    previous_selection,
                                    target,
                                    kind: StandaloneRepairKind::Field(field),
                                    drawer,
                                }
                            });
                            repair = Some((entry, field, continuation));
                        }
                    }
                }
            }
        }
        if self.test_panel.is_none() {
            window.focus(&self.focus, cx);
            if let Some((entry, field, continuation)) = repair {
                self.edit_fields(
                    entry,
                    file_form::FormMode::Single(field),
                    self.focus.clone(),
                    window,
                    cx,
                );
                if let Some(picker) = self.picker.as_mut().filter(
                    |picker| matches!(&picker.phase, Phase::Bindings(form) if form.editing()),
                ) {
                    picker.standalone_repair = continuation;
                }
                cx.notify();
                return;
            }
            cx.on_next_frame(window, move |this, w, c| {
                if reveal {
                    this.focus_selection(w, c);
                } else if this.test_trigger.is_rendered(w) {
                    w.focus(&this.test_trigger, c);
                }
            });
        }
        cx.notify();
    }

    fn show_test_guide_step(
        &mut self,
        painted: &FocusHandle,
        expected: &GuideShowTarget,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.blocked(c)
            || self.binding_lens.is_some()
            || self.variables.is_some()
            || self.live_presentation.is_some()
            || self.debugger.is_some()
            || !self.test_panel.as_ref().is_some_and(|panel| {
                &panel.guide_show == painted
                    && painted.is_rendered(w)
                    && panel.guide_show_step(self).as_ref() == Some(expected)
            })
        {
            return;
        }
        self.reveal_test_step_in_designer(expected.node.clone(), w, c);
    }

    fn reveal_test_step_in_designer(&mut self, id: Id, w: &mut Window, c: &mut Context<Self>) {
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let view = draft.view;
        // Navigation only. In particular, do not feed this gesture to the
        // primary action (which opens the existing repair editor).
        draft.selected = Some(id.clone());
        self.test_panel = None;
        self.workbench.drawer = None;
        w.focus(&self.focus, c);
        // Let the Designer remount before delegating to the existing reveal.
        c.on_next_frame(w, move |_, w, c| {
            c.on_next_frame(w, move |s, w, c| {
                if pin.matches(s)
                    && s.focus.is_focused(w)
                    && !s.blocked(c)
                    && s.test_panel.is_none()
                    && s.binding_lens.is_none()
                    && s.variables.is_none()
                    && s.live_presentation.is_none()
                    && s.debugger.is_none()
                    && s.document.editable().is_some_and(|draft| {
                        draft.view == view && draft.selected.as_ref() == Some(&id)
                    })
                    && let Some(control) = s
                        .canvas_controls
                        .borrow()
                        .get(&format!("node-{}", id.as_str()))
                        .filter(|control| {
                            control.drawn
                                && control.node.as_ref() == Some(&id)
                                && control.focus.is_rendered(w)
                                && control.bounds.get().size.width > px(0.)
                                && control.bounds.get().size.height > px(0.)
                        })
                        .cloned()
                {
                    // Focus and reveal the measured current control in the
                    // same pinned callback, with no unpinned later scroll.
                    w.focus(&control.focus, c);
                    s.reveal(control.bounds.get(), w);
                }
            });
        });
        c.notify();
    }

    fn toggle_test_guide_key(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(panel) = &mut self.test_panel
            && (panel.review_finding.is_focused(w)
                || panel.group_focus.iter().any(|handle| handle.is_focused(w)))
        {
            panel.finding_epoch = panel.finding_epoch.saturating_add(1);
            panel.group_epoch = panel.group_epoch.saturating_add(1);
            w.focus(&panel.primary, c);
        }
        let back_to_primary = self
            .test_panel
            .as_ref()
            .is_some_and(|panel| panel.guide.is_some() && panel.guide_show.is_focused(w));
        self.toggle_test_help(c);
        if back_to_primary && let Some(panel) = &self.test_panel {
            w.focus(&panel.primary, c);
        }
    }

    fn test_key(&mut self, event: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        // These are plain Problems navigation keys, not system or editor
        // chords. A modified Left must not leave the panel for an If.
        if event.is_held
            || (modifiers != Modifiers::default()
                && !(key == "tab" && modifiers == Modifiers::shift()))
        {
            return;
        }
        let guide_show = event.keystroke.key == "tab"
            && self.test_panel.as_ref().is_some_and(|panel| {
                panel.guide_show.is_rendered(w) && panel.guide_show_step(self).is_some()
            });
        let review_finding = event.keystroke.key == "tab"
            && self.test_panel.as_ref().is_some_and(|panel| {
                panel.review_finding.is_rendered(w) && panel.review_finding_paint(self, c).is_some()
            });
        let group_keyboard = matches!(event.keystroke.key.as_str(), "tab" | "left" | "right")
            && self
                .test_panel
                .as_ref()
                .is_some_and(|panel| panel.group_paint(ProblemGroup::All, self).is_some());
        let observed_detail = event.keystroke.key == "tab"
            && self.test_panel.as_ref().is_some_and(|panel| {
                panel.observed_inspect.is_rendered(w) && panel.observed_paint(self).is_some()
            });
        let observed_page = matches!(key, "pageup" | "pagedown")
            .then(|| {
                self.test_panel
                    .as_ref()
                    .filter(|panel| {
                        w.is_window_active()
                            && panel.current_draft(self)
                            && ((panel.primary.is_rendered(w) && panel.primary.is_focused(w))
                                || (panel.observed_inspect.is_rendered(w)
                                    && panel.observed_inspect.is_focused(w)
                                    && panel.observed_paint(self).is_some()))
                    })
                    .and_then(|panel| panel.observed_page(key == "pagedown"))
            })
            .flatten();
        let stale_check = self
            .test_panel
            .as_ref()
            .is_some_and(|panel| panel.stale_check(self));
        let Some(panel) = &mut self.test_panel else {
            return;
        };
        if stale_check && !matches!(key, "escape" | "tab") {
            return;
        }
        match key {
            "f1" if panel.selected_problem().is_some() => self.toggle_test_guide_key(w, c),
            "escape" if panel.guide.is_some() => self.toggle_test_guide_key(w, c),
            _ if panel
                .guide
                .as_ref()
                .is_some_and(|guide| guide.scroll_key(key)) =>
            {
                c.notify()
            }
            "tab" => {
                let controls = [
                    (!stale_check).then_some(&panel.primary),
                    (!matches!(panel.state, State::Started { .. })).then_some(&panel.back),
                    panel
                        .selected_problem()
                        .filter(|_| !stale_check)
                        .map(|_| &panel.help),
                    panel
                        .controlling_if()
                        .filter(|_| !stale_check)
                        .map(|_| &panel.condition),
                    guide_show.then_some(&panel.guide_show),
                    observed_detail.then_some(&panel.observed_inspect),
                ];
                let controls = controls
                    .into_iter()
                    .flatten()
                    .chain(
                        panel
                            .group_focus
                            .iter()
                            .filter(|handle| group_keyboard && handle.is_rendered(w)),
                    )
                    .chain(review_finding.then_some(&panel.review_finding))
                    .collect::<Vec<_>>();
                let delta = if event.keystroke.modifiers.shift {
                    controls.len() - 1
                } else {
                    1
                };
                let next = controls
                    .iter()
                    .position(|h| h.is_focused(w))
                    .map_or(0, |i| (i + delta) % controls.len());
                w.focus(controls[next], c);
            }
            "escape" => self.test_action(Choice::Back, w, c),
            "left" | "right"
                if group_keyboard
                    && panel
                        .group_focus
                        .iter()
                        .any(|handle| handle.is_rendered(w) && handle.is_focused(w)) =>
            {
                let controls: Vec<_> = panel
                    .group_focus
                    .iter()
                    .filter(|h| h.is_rendered(w))
                    .collect();
                if let Some(index) = controls.iter().position(|h| h.is_focused(w)) {
                    let next = if key == "left" {
                        index.saturating_sub(1)
                    } else {
                        (index + 1).min(controls.len() - 1)
                    };
                    w.focus(controls[next], c);
                    w.prevent_default();
                }
            }
            "left" if panel.controlling_if().is_some() => self.test_action(Choice::Condition, w, c),
            "pageup" | "pagedown" if observed_page.is_some() => {
                let index = observed_page.expect("current measured terminal result");
                panel.selected = Some(index);
                panel.scroll.scroll_to_item(index);
                w.prevent_default();
                c.notify();
            }
            "pageup" | "pagedown" => {
                let Some(index) = panel.problem_page(key == "pagedown") else {
                    return;
                };
                let Some(position) = panel.problem_position(index) else {
                    return;
                };
                panel.select_problem(index);
                panel.scroll.scroll_to_item(position);
                w.focus(&panel.primary, c);
                c.notify();
            }
            "down" | "up" | "home" | "end" if matches!(panel.state, State::Blocked(_)) => {
                let current = panel
                    .selected
                    .and_then(|index| panel.problem_position(index));
                let Some(position) =
                    step_problem_display(panel.problem_indices().count(), current, key)
                else {
                    return;
                };
                let Some(index) = panel.problem_indices().nth(position) else {
                    return;
                };
                panel.select_problem(index);
                panel.scroll.scroll_to_item(position);
                w.focus(&panel.primary, c);
                c.notify();
            }
            "down" | "up" | "home" | "end" if panel.rows() > 0 => {
                let last = panel.rows() - 1;
                let index = match key {
                    "home" => 0,
                    "end" => last,
                    "up" => panel.selected.map_or(last, |i| i.saturating_sub(1)),
                    _ => panel.selected.map_or(0, |i| (i + 1).min(last)),
                };
                panel.selected = Some(index);
                panel.scroll.scroll_to_item(index);
                w.focus(&panel.primary, c);
                c.notify();
            }
            _ => return,
        }
        c.stop_propagation();
    }

    pub(super) fn test_view(&self, panel: &Panel, theme: Theme, cx: &Context<Self>) -> AnyElement {
        if let Some(detail) = &panel.observed_detail {
            return self.observed_detail_view(panel, detail, theme, cx);
        }
        let l = self.locale;
        let observed_paging = panel.current_draft(self) && panel.completed_receipt_row(0).is_some();
        let stale_check = panel.stale_check(self);
        let (body_id, scroll) = match &panel.guide {
            Some(guide) => ("test-help-body", &guide.scroll),
            None => ("test-results", &panel.scroll),
        };
        let mut body = div()
            .id(body_id)
            .debug_selector(move || body_id.into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .when(panel.guide.is_none() && panel.rows() > 0, |body| {
                body.role(Role::ListBox)
                    .aria_label(l.label(Msg::DraftInspect))
                    .when(observed_paging, |body| {
                        body.aria_keyshortcuts("PageUp PageDown")
                    })
            });
        let mut running = false;
        let mut color = theme.accent;
        let mut summary = None;
        let (title, action) = match &panel.state {
            State::Blocked(problems) => {
                color = theme.danger;
                if let Some(guide) = &panel.guide {
                    summary = Some(guide.heading.clone());
                    body = body
                        .when_some(panel.selected_typed_target(self), |body, target| {
                            body.child(
                                div()
                                    .id("test-help-typed-target")
                                    .debug_selector(|| "test-help-typed-target".into())
                                    .role(Role::Heading)
                                    .aria_level(3)
                                    .aria_label(target.clone())
                                    .mb_3()
                                    .text_color(rgb(theme.ink))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(target),
                            )
                        })
                        .child(guide.view(theme));
                } else {
                    summary = Some(problem_summary(problems, l));
                    for (i, diagnostic) in problems
                        .iter()
                        .enumerate()
                        .filter(|(_, issue)| panel.group.includes(&issue.problem))
                    {
                        let (id, message) = issue(&diagnostic.problem, l);
                        body = match id {
                            Some(id) => {
                                let item = ResultPresentation::Blocked {
                                    category: problem_category(&diagnostic.problem, l),
                                    message,
                                    context: context(&diagnostic.location, l),
                                    typed_target: (panel.selected == Some(i))
                                        .then(|| panel.selected_typed_target(self))
                                        .flatten(),
                                };
                                body.child(panel.row(i, id, item, theme, cx))
                            }
                            None => body.child(message),
                        };
                    }
                }
                (l.label(Msg::DraftUnavailable), l.label(Msg::DraftEdit))
            }
            State::Ready(plan) => {
                let hint = l.label(Msg::DraftReadyHint);
                body = body
                    .child(l.path_summary(plan.revision(), plan.count()))
                    .child(div().mt_3().child(hint));
                (l.label(Msg::DraftReady), l.label(Msg::DraftSimulate))
            }
            State::Started { test, .. } => {
                let title = match test.status() {
                    Status::Running => {
                        running = true;
                        l.label(Msg::DraftRunning)
                    }
                    Status::Complete => {
                        color = theme.success;
                        l.label(Msg::DraftComplete)
                    }
                    Status::Stopped => l.label(Msg::DraftStopped),
                    Status::TimedOut => {
                        color = theme.danger;
                        l.label(Msg::DraftTimeLimit)
                    }
                };
                summary = Some(l.format(crate::catalog::Pattern::DraftProgress {
                    revision: test.plan().revision(),
                    complete: test.results().len(),
                    count: test.plan().count(),
                }));
                for (i, step) in test.results().iter().enumerate() {
                    let (icon, text) = observed_outcome(&step.outcome, l);
                    body = body.child(panel.row(
                        i,
                        &step.id,
                        ResultPresentation::Observed { icon, text },
                        theme,
                        cx,
                    ));
                }
                (
                    title,
                    if running {
                        l.label(Msg::Stop)
                    } else {
                        l.label(Msg::Done)
                    },
                )
            }
        };
        let problem = panel.selected_problem().map(|d| &d.problem);
        let action = if matches!(problem, Some(Problem::Blank(_)))
            && !self.file_busy
            && self.picker.is_none()
            && self.property.is_none()
            && self.document.editable().is_some_and(|draft| {
                draft.document().id() == &panel.workflow
                    && draft.document().revision() == panel.revision
            }) {
            l.label(Msg::EditMessage)
        } else if matches!(problem, Some(Problem::BlankInput(..))) {
            l.label(Msg::EditField)
        } else if panel.target(l).is_some() {
            l.label(Msg::ShowStep)
        } else {
            action
        };
        let back_paint = panel.review_back_paint();
        // Retain the short visible caption so the compact footer's If and
        // Primary targets do not shift. Announce the specific return target.
        let cancel = l.label(Msg::Back);
        let back_label = if panel.guide.is_some() {
            l.label(Msg::Source("Back to Problems", "Quay lại danh sách vấn đề"))
        } else if panel.current_draft(self)
            && panel
                .review_return
                .as_ref()
                .is_some_and(|review| review.matches(self, cx))
        {
            l.label(Msg::Source("Back to Draft Review", "Quay lại xem bản nháp"))
        } else {
            cancel
        };
        let guide_step = panel.guide_show_step(self);
        let finding = panel.review_finding_paint(self, cx);
        let finding_missing = panel.review_finding_missing(self, cx);
        let finding_filtered = finding.as_ref().is_some_and(|paint| paint.filtered);
        let observed = panel.observed_paint(self);
        let group_counts = panel.group_counts();
        let groups = ProblemGroup::ALL
            .into_iter()
            .filter_map(|target| {
                panel.group_paint(target, self).map(|paint| {
                    self.problem_group_button(
                        paint,
                        panel,
                        group_counts[target as usize],
                        theme,
                        cx,
                    )
                })
            })
            .collect::<Vec<_>>();
        let footer_visit = panel.remount.clone();
        let primary_visit = panel.primary.clone();
        let condition_visit = footer_visit.clone();
        let group_epoch = panel.group_epoch;
        // A resumed visit has a new GPUI ID prefix for all descendants,
        // so an old mouse-down cannot become a click on the remounted UI.
        receipt_shell(theme, panel.control_id("draft-test"), title)
            .on_key_down(cx.listener(Self::test_key))
            .child(
                receipt_card(theme)
                    .child(
                        div()
                            .text_color(rgb(color))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(metrics::HEADING))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_color(rgb(theme.muted))
                            .child(l.label(Msg::DraftScope)),
                    )
                    .when(stale_check, |view| {
                        let message = l.label(Msg::Source(
                            "This check belongs to a previous draft. Go Back and check the current draft.",
                            "Kết quả này thuộc bản nháp trước. Quay lại rồi kiểm tra bản nháp hiện tại.",
                        ));
                        view.child(
                            div()
                                .id("test-stale-check")
                                .debug_selector(|| "test-stale-check".into())
                                .role(Role::Status)
                                .aria_label(message)
                                .flex_none()
                                .min_w_0()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(message),
                        )
                    })
                    .when_some(summary, |view, label| {
                        view.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("test-summary")
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(rgb(theme.muted))
                                        .when(panel.guide.is_some(), |title| {
                                            title
                                                .role(Role::Heading)
                                                .aria_level(2)
                                                .aria_label(label.clone())
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme.ink))
                                                .truncate()
                                        })
                                        .child(label),
                                )
                                .when(!stale_check && panel.selected_problem().is_some(), |bar| {
                                    bar.child(panel.help_button(l, theme, cx))
                                })
                                .when_some(observed, |bar, paint| {
                                    let label =
                                        l.label(Msg::Source("Result detail", "Chi tiết kết quả"));
                                    let key = paint.clone();
                                    bar.child(
                                        button(
                                            theme,
                                            (
                                                ElementId::from(&paint.focus),
                                                format!("observed-result-{}", paint.index),
                                            ),
                                        )
                                        .debug_selector(|| "test-observed-inspect".into())
                                        .track_focus(&paint.focus)
                                        .aria_label(label)
                                        .aria_keyshortcuts("PageUp PageDown")
                                        .px_2()
                                        .child(label)
                                        .on_key_down(cx.listener(
                                            move |s, e: &KeyDownEvent, w, c| {
                                                if key.focus.is_focused(w)
                                                    && e.keystroke.modifiers == Default::default()
                                                    && matches!(
                                                        e.keystroke.key.as_str(),
                                                        "enter" | "space"
                                                    )
                                                {
                                                    if !e.is_held {
                                                        s.show_observed_detail(&key, w, c);
                                                    }
                                                    w.prevent_default();
                                                    c.stop_propagation();
                                                }
                                            },
                                        ))
                                        .on_click(
                                            cx.listener(move |s, _, w, c| {
                                                s.show_observed_detail(&paint, w, c);
                                            }),
                                        ),
                                    )
                                })
                                .when(panel.guide.is_some() && guide_step.is_none(), |bar| {
                                    // Keep Escape/F1 reachable if a once-focused
                                    // Show step control is retired by a draft change.
                                    bar.child(
                                        div()
                                            .absolute()
                                            .w(px(0.))
                                            .h(px(0.))
                                            .track_focus(&panel.guide_show),
                                    )
                                })
                                .when_some(guide_step, |bar, expected| {
                                    let label = l.label(Msg::ShowStep);
                                    let painted = panel.guide_show.clone();
                                    let key_focus = painted.clone();
                                    let key_target = expected.clone();
                                    bar.child(
                                        button(theme, expected.element_id())
                                            .debug_selector(|| "test-guide-show-step".into())
                                            .track_focus(&panel.guide_show)
                                            .aria_label(label)
                                            .px_2()
                                            .child(label)
                                            .on_key_down(cx.listener(
                                                move |s, event: &KeyDownEvent, w, c| {
                                                    if key_focus.is_focused(w)
                                                        && event.keystroke.modifiers
                                                            == Default::default()
                                                        && matches!(
                                                            event.keystroke.key.as_str(),
                                                            "enter" | "space"
                                                        )
                                                    {
                                                        w.prevent_default();
                                                        c.stop_propagation();
                                                        if !event.is_held {
                                                            s.show_test_guide_step(
                                                                &key_focus,
                                                                &key_target,
                                                                w,
                                                                c,
                                                            );
                                                        }
                                                    }
                                                },
                                            ))
                                            .on_click(cx.listener(move |s, _, w, c| {
                                                s.show_test_guide_step(&painted, &expected, w, c);
                                            })),
                                    )
                                }),
                        )
                    })
                    .when(!groups.is_empty(), |view| {
                        view.child(
                            div()
                                .id("test-groups")
                                .debug_selector(|| "test-groups".into())
                                .role(Role::Group)
                                .aria_label(l.label(Msg::Source("Problem groups", "Nhóm vấn đề")))
                                .flex_none()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .children(groups),
                        )
                    })
                    .when(finding_missing, |view| {
                        let message = l.label(if finding_filtered {
                            Msg::Source(
                                "This step is not available in the current Review results. Inspecting it keeps your filter.",
                                "Không thể xem bước này trong kết quả bản nháp hiện tại. Xem chi tiết sẽ giữ bộ lọc.",
                            )
                        } else {
                            Msg::Source(
                                "This step is not available in the current Review results. Go Back to change the search or scope.",
                                "Không thể xem bước này trong kết quả bản nháp hiện tại. Quay lại để đổi tìm kiếm hoặc phạm vi.",
                            )
                        });
                        view.child(div()
                            .id("test-review-finding-unavailable")
                            .debug_selector(|| "test-review-finding-unavailable".into())
                            .role(Role::Status)
                            .aria_label(message)
                            .flex_none()
                            .min_w_0()
                            .text_color(rgb(theme.muted))
                            .text_size(px(metrics::CAPTION))
                            .child(message))
                    })
                    .when_some(finding, |view, finding| {
                        let filtered = finding.filtered;
                        let label = l.label(if filtered {
                            Msg::Source("Inspect filtered step", "Xem bước ngoài bộ lọc")
                        } else {
                            Msg::Source("Review this step", "Xem lại bước này")
                        });
                        let pressed = finding.clone();
                        view.child(
                            div().flex_none().child(
                                button(theme, finding.element_id())
                                    .debug_selector(move || {
                                        if filtered {
                                            "test-review-finding-filtered".into()
                                        } else {
                                            "test-review-finding".into()
                                        }
                                    })
                                    .track_focus(&finding.focus)
                                    .aria_label(label)
                                    .px_2()
                                    .child(label)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(
                                            move |studio, _: &gpui::MouseDownEvent, w, c| {
                                                if !studio.review_finding_current(&pressed, w, c) {
                                                    w.prevent_default();
                                                    c.stop_propagation();
                                                }
                                            },
                                        ),
                                    )
                                    .on_click(cx.listener(move |studio, click, w, c| {
                                        if let gpui::ClickEvent::Keyboard(key) = click
                                            && (key.bounds.size.width <= px(0.)
                                                || key.bounds.size.height <= px(0.))
                                        {
                                            return;
                                        }
                                        studio.review_selected_finding(&finding, w, c);
                                    })),
                            ),
                        )
                    })
                    .child(body)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .mr_auto()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(if running {
                                        l.label(Msg::DraftStopShortcut)
                                    } else if panel.guide.is_some() {
                                        l.label(Msg::DraftListShortcut)
                                    } else if observed_paging {
                                        "↑ ↓ · PgUp/PgDn · Enter · Esc"
                                    } else if panel.rows() > 0 {
                                        "↑ ↓ · Enter · Esc"
                                    } else {
                                        "Esc"
                                    }),
                            )
                            .when(!matches!(panel.state, State::Started { .. }), |bar| {
                                let element = back_paint.as_ref().map_or_else(
                                    || ElementId::from("test-back"),
                                    ReviewBackPaint::element_id,
                                );
                                bar.child(
                                    button(theme, element)
                                        .debug_selector(|| "test-back".into())
                                        .px_3()
                                        .aria_label(back_label)
                                        .track_focus(&panel.back)
                                        .child(cancel)
                                        .when_some(back_paint.clone(), |button, painted| {
                                            button.capture_any_mouse_down(cx.listener(
                                                move |s, event: &gpui::MouseDownEvent, w, c| {
                                                    if event.button == MouseButton::Left
                                                        && !s.review_back_is_current(&painted, w)
                                                    {
                                                        w.prevent_default();
                                                        c.stop_propagation();
                                                    }
                                                },
                                            ))
                                        })
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            if back_paint.as_ref().is_none_or(|paint| {
                                                s.review_back_is_current(paint, w)
                                            }) {
                                                s.test_action(Choice::Back, w, c);
                                            }
                                        })),
                                )
                            })
                            .when_some(panel.controlling_if().filter(|_| !stale_check), |bar, id| {
                                let show = l.label(Msg::DraftRevealCondition);
                                bar.child(
                                    button(theme, "test-condition")
                                        .debug_selector(|| "test-condition".into())
                                        .px_2()
                                        .aria_label(format!("{show} · {}", id.as_str()))
                                        .track_focus(&panel.condition)
                                        .child("← If")
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            if s.test_panel
                                                .as_ref()
                                                .is_some_and(|p| p.group_epoch == group_epoch)
                                                && condition_visit.as_ref().is_none_or(|visit| {
                                                    s.test_panel
                                                        .as_ref()
                                                        .and_then(|p| p.remount.as_ref())
                                                        == Some(visit)
                                                })
                                            {
                                                s.test_action(Choice::Condition, w, c);
                                            }
                                        })),
                                )
                            })
                            .when(stale_check, |bar| {
                                // Keep the retired primary handle routed to this
                                // dialog until the user uses Back, Escape or Tab.
                                bar.child(div().absolute().w(px(0.)).h(px(0.)).track_focus(&panel.primary))
                            })
                            .when(!stale_check, |bar| bar.child(
                                button_base(theme, "test-action")
                                    .px_3()
                                    .debug_selector(|| "test-action".into())
                                    .track_focus(&panel.primary)
                                    .aria_label(action)
                                    .bg(rgb(theme.accent))
                                    .text_color(rgb(theme.accent_on))
                                    .child(action)
                                    .on_click(cx.listener(move |s, _, w, c| {
                                        if s.test_panel.as_ref().is_some_and(|p| {
                                            p.group_epoch == group_epoch
                                                && p.primary == primary_visit
                                        }) && footer_visit.as_ref().is_none_or(|visit| {
                                            s.test_panel.as_ref().and_then(|p| p.remount.as_ref())
                                                == Some(visit)
                                        }) {
                                            s.test_action(Choice::Primary, w, c);
                                        }
                                    })),
                            )),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    fn press(cx: &mut VisualTestContext, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }

    #[gpui::test]
    fn draft_test_runs_and_stops_without_editing(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        let original =
            studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
        for stop in [true, false] {
            cx.simulate_keystrokes("f5");
            press(cx, "f1");
            assert!(studio.read_with(cx, |s, _| matches!(
                s.test_panel.as_ref().unwrap().state,
                State::Ready(_)
            )));
            press(cx, if stop { "space" } else { "enter" });
            cx.run_until_parked();
            press(cx, "f1");
            assert!(studio.read_with(cx, |s, _| s.test_panel.as_ref().unwrap().guide.is_none()));
            for tick in 0..4 {
                cx.executor().advance_clock(Duration::from_millis(310));
                cx.run_until_parked();
                if tick == 0 && stop {
                    cx.simulate_keystrokes("escape");
                }
            }
            studio.read_with(cx, |s, _| {
                let State::Started { test, .. } = &s.test_panel.as_ref().unwrap().state else {
                    panic!()
                };
                if stop {
                    assert_eq!(test.status(), Status::Stopped);
                    assert_eq!(test.results().len(), 1);
                } else {
                    assert_eq!(test.status(), Status::Complete);
                    assert_eq!(test.results()[2].id.as_str(), "accepted");
                }
            });
            cx.simulate_keystrokes("end");
            if stop {
                cx.simulate_keystrokes("escape");
            } else {
                press(cx, "enter");
            }
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    draft.selected.as_ref().unwrap().as_str(),
                    if stop { "intake" } else { "accepted" }
                );
                assert_eq!(draft.document(), &original);
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn draft_test_stopped_prefix_click_reveals_only_completed_steps(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        studio.update(cx, |s, _| {
            s.locale = Locale::Vi;
            s.document.editable_mut().unwrap().selected = None;
        });
        cx.simulate_resize(size(px(352.), px(320.)));
        cx.simulate_keystrokes("f5");
        press(cx, "enter");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(310));
        cx.run_until_parked();
        let row = cx.debug_bounds("test-row-0").unwrap();
        cx.simulate_click(row.center(), Default::default());
        cx.simulate_keystrokes("end");
        studio.read_with(cx, |s, _| {
            let panel = s.test_panel.as_ref().unwrap();
            assert_eq!(panel.rows(), 0);
            assert!(panel.selected.is_none());
        });
        press(cx, "escape");
        cx.run_until_parked();
        let list = cx.debug_bounds("test-results").unwrap();
        let action = cx.debug_bounds("test-action").unwrap();
        let row = cx.debug_bounds("test-row-0").unwrap();
        assert!(action.right() <= px(352.) && action.bottom() <= px(320.));
        assert!(list.contains(&row.center()) && list.bottom() <= action.top());
        assert!(cx.debug_bounds("test-row-1").is_none());
        cx.simulate_click(row.center(), Default::default());
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert!(s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "intake");
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn terminal_draft_receipt_pages_only_the_exact_completed_prefix(cx: &mut TestAppContext) {
        use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let workflow = WorkflowDocument::new(
            Id::new("page_receipt").unwrap(),
            7,
            (0..42)
                .map(|i| Node::Action {
                    id: Id::new(&format!("page_{i:02}")).unwrap(),
                    action: Action::Log {
                        message: "synthetic masked value".into(),
                    },
                })
                .collect(),
        )
        .unwrap();
        for (locale, width, height, stop) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let saved = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(stop, c);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                        "Synthetic paging",
                        EditorSession::new(workflow.clone()),
                    )))),
                    "",
                    w,
                    c,
                );
                w.activate_window();
                w.focus(&s.focus, c);
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            });
            cx.simulate_resize(size(px(width), px(height)));
            cx.simulate_accessibility_activation();
            cx.simulate_keystrokes("f5");
            draw(cx);
            press(cx, "pageup");
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.as_ref().unwrap().selected.is_none())
            });
            press(cx, "enter");
            draw(cx);
            for ticks in 0..if stop { 27 } else { 44 } {
                cx.executor().advance_clock(Duration::from_millis(310));
                draw(cx);
                if ticks == 0 {
                    press(cx, "pageup");
                    studio.read_with(cx, |s, _| {
                        assert!(s.test_panel.as_ref().unwrap().selected.is_none())
                    });
                }
            }
            if stop {
                press(cx, "escape");
                draw(cx);
            }
            let count = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                let State::Started { test, .. } = &p.state else {
                    panic!("real terminal local receipt")
                };
                assert_eq!(
                    test.status(),
                    if stop {
                        Status::Stopped
                    } else {
                        Status::Complete
                    }
                );
                let count = test.results().len();
                assert!(count > 12 && if stop { count < 42 } else { count == 42 });
                assert!(p.selected.is_none() && p.scroll.max_offset().y > px(0.));
                count
            });
            press(cx, "pageup");
            draw(cx);
            let chosen = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                let idx = p.selected.expect("TERMINAL_RECEIPT_PAGEUP_DID_NOT_SELECT");
                assert!(idx > 0 && idx < count - 1);
                let mut row = p.scroll.bounds_for_item(idx).unwrap();
                row.origin += p.scroll.offset();
                assert!(row.intersects(&p.scroll.bounds()));
                idx
            });
            press(cx, "pagedown");
            draw(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.as_ref().unwrap().selected.unwrap() > chosen)
            });
            press(cx, "end");
            press(cx, "pagedown");
            draw(cx);
            studio.update_in(cx, |s, _, _| {
                assert_eq!(s.test_panel.as_ref().unwrap().selected, Some(count - 1));
                s.document_session = Rc::new(());
            });
            press(cx, "pageup");
            draw(cx);
            studio.read_with(cx, |s, _| {
                assert_eq!(s.test_panel.as_ref().unwrap().selected, Some(count - 1));
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    saved
                );
                assert!(s.property.is_none() && s.picker.is_none());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn terminal_draft_receipt_continues_paging_from_the_restored_result_detail_control(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let workflow = WorkflowDocument::new(
            Id::new("page_receipt").unwrap(),
            7,
            (0..42)
                .map(|i| Node::Action {
                    id: Id::new(&format!("page_{i:02}")).unwrap(),
                    action: Action::Log {
                        message: "synthetic masked value".into(),
                    },
                })
                .collect(),
        )
        .unwrap();
        for (locale, width, height, stop) in [
            (Locale::En, 1320., 820., false),
            (Locale::Vi, 352., 320., true),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let saved = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(stop, c);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                        "Synthetic paging",
                        EditorSession::new(workflow.clone()),
                    )))),
                    "",
                    w,
                    c,
                );
                w.activate_window();
                w.focus(&s.focus, c);
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            });
            cx.simulate_resize(size(px(width), px(height)));
            cx.simulate_accessibility_activation();
            cx.simulate_keystrokes("f5");
            draw(cx);
            press(cx, "pageup");
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.as_ref().unwrap().selected.is_none())
            });
            press(cx, "enter");
            draw(cx);
            for ticks in 0..if stop { 27 } else { 44 } {
                cx.executor().advance_clock(Duration::from_millis(310));
                draw(cx);
                if ticks == 0 {
                    press(cx, "pageup");
                    studio.read_with(cx, |s, _| {
                        assert!(s.test_panel.as_ref().unwrap().selected.is_none())
                    });
                }
            }
            if stop {
                press(cx, "escape");
                draw(cx);
            }
            let count = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                let State::Started { test, .. } = &p.state else {
                    panic!("real terminal local receipt")
                };
                assert_eq!(
                    test.status(),
                    if stop {
                        Status::Stopped
                    } else {
                        Status::Complete
                    }
                );
                let count = test.results().len();
                assert!(count > 12 && if stop { count < 42 } else { count == 42 });
                assert!(p.selected.is_none() && p.scroll.max_offset().y > px(0.));
                count
            });
            press(cx, "pageup");
            draw(cx);
            let (index, offset, old_inspect, old_node) = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                let index = p.selected.unwrap();
                assert!(index > 0 && index < count - 1);
                (
                    index,
                    p.scroll.offset(),
                    p.observed_inspect.clone(),
                    p.observed_paint(s).unwrap().node,
                )
            });
            if stop {
                press(cx, "tab");
                press(cx, "enter");
            } else {
                let inspect = cx.debug_bounds("test-observed-inspect").unwrap();
                cx.simulate_click(inspect.center(), Default::default());
            }
            draw(cx);
            assert!(cx.debug_bounds("test-observed-detail").is_some());
            if stop {
                press(cx, "escape");
            } else {
                let back = cx.debug_bounds("test-observed-back").unwrap();
                cx.simulate_click(back.center(), Default::default());
            }
            draw(cx);
            let returned = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                assert!(p.observed_detail.is_none());
                assert_eq!(p.selected, Some(index));
                assert_eq!(p.scroll.offset(), offset);
                assert_eq!(p.observed_paint(s).unwrap().node, old_node);
                assert!(p.observed_inspect != old_inspect);
                assert!(p.observed_inspect.is_focused(w) && p.observed_inspect.is_rendered(w));
                p.observed_inspect.clone()
            });
            press(cx, "pagedown");
            draw(cx);
            let moved = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                let next = p.selected.unwrap();
                assert!(
                    next > index && next < count,
                    "RESTORED_RESULT_INSPECT_CANNOT_CONTINUE_PAGING"
                );
                let mut row = p.scroll.bounds_for_item(next).unwrap();
                row.origin += p.scroll.offset();
                assert!(row.intersects(&p.scroll.bounds()));
                assert!(returned.is_focused(w) && returned.is_rendered(w));
                p.observed_paint(s).unwrap().node
            });
            press(cx, "enter");
            draw(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.observed_detail.as_ref().unwrap().result.node, moved);
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    saved
                );
                assert!(s.property.is_none() && s.picker.is_none());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn terminal_draft_result_detail_returns_to_the_exact_scrolled_receipt(cx: &mut TestAppContext) {
        use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        let log = |index| Node::Action {
            id: Id::new(&format!("result_{index}")).unwrap(),
            action: Action::Log {
                message: "synthetic private draft value".into(),
            },
        };
        let pivot = Id::new("receipt_decision").unwrap();
        let workflow = WorkflowDocument::new(
            Id::new("observed_details").unwrap(),
            7,
            (0..4)
                .map(log)
                .chain([
                    Node::If {
                        id: pivot.clone(),
                        condition: true,
                        then_body: vec![log(4)],
                        else_body: vec![log(99)],
                    },
                    log(5),
                    log(6),
                ])
                .collect(),
        )
        .unwrap();
        for (locale, dark, width, height) in [
            (Locale::Vi, true, 352., 320.),
            (Locale::En, false, 960., 480.),
        ] {
            let baseline = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                    "Synthetic Result Detail",
                    EditorSession::new(workflow.clone()),
                ))));
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            });
            cx.simulate_resize(size(px(width), px(height)));
            cx.simulate_keystrokes("f5");
            draw(cx);
            assert!(cx.debug_bounds("test-observed-inspect").is_none());
            press(cx, "enter");
            draw(cx);
            cx.executor().advance_clock(Duration::from_millis(310));
            draw(cx);
            assert!(cx.debug_bounds("test-observed-inspect").is_none());
            for _ in 0..8 {
                cx.executor().advance_clock(Duration::from_millis(310));
                draw(cx);
            }
            press(cx, "home");
            for _ in 0..4 {
                press(cx, "down");
                draw(cx);
            }
            let saved = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                let State::Started { test, .. } = &p.state else {
                    panic!("SETUP: real local simulation must have produced a receipt");
                };
                assert_eq!(test.status(), Status::Complete);
                assert_eq!(p.selected, Some(4));
                assert_eq!(test.results()[4].id, pivot);
                assert_eq!(test.results()[4].outcome, Outcome::Branch(true));
                assert_eq!(test.results()[5].outcome, Outcome::Message(None));
                assert!(p.primary.is_focused(w));
                assert!(p.draft_pin.matches(s));
                assert_eq!(test.results().len(), 8);
                assert!(
                    test.results()
                        .iter()
                        .all(|step| step.id.as_str() != "result_99")
                );
                let offset = p.scroll.offset();
                if locale == Locale::Vi {
                    assert!(
                        offset.y < px(-2.),
                        "SETUP: expected an actually scrolled compact receipt"
                    );
                }
                offset
            });
            let inspect = cx.debug_bounds("test-observed-inspect")
                .expect("DRAFT_RECEIPT_DETAIL_MISSING: a completed selected result needs an explicit read-only details route");
            assert!(inspect.left() >= px(0.) && inspect.right() <= px(width));
            if locale == Locale::Vi {
                press(cx, "tab");
                press(cx, "enter");
            } else {
                cx.simulate_click(inspect.center(), Modifiers::default());
            }
            draw(cx);
            let dt = cx.debug_bounds("test-observed-detail").unwrap();
            let back = cx.debug_bounds("test-observed-back").unwrap();
            let output = cx.debug_bounds("test-observed-outcome").unwrap();
            assert!(dt.contains(&output.center()) && dt.bottom() <= back.top());
            assert!(back.bottom() <= px(height) && back.right() <= px(width));
            assert!(cx.debug_bounds("test-results").is_none());
            assert!(cx.debug_bounds("test-action").is_none());
            for key in ["f5", "down"] {
                press(cx, key);
                draw(cx);
                assert!(cx.debug_bounds("test-observed-outcome").is_some());
            }
            if locale == Locale::Vi {
                press(cx, "escape");
            } else {
                cx.simulate_click(back.center(), Modifiers::default());
            }
            draw(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.selected, Some(4));
                assert_eq!(p.scroll.offset(), saved);
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    (
                        draft.workflow_bytes(),
                        draft.editor().history_state(),
                        draft.selected.clone()
                    ),
                    baseline
                );
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
                assert!(s.debugger.is_none() && s.picker.is_none() && s.property.is_none());
            });
            assert!(cx.debug_bounds("test-observed-outcome").is_none());
            // Enter without moving focus must reopen the same read-only
            // details, not take the existing footer's Show step route.
            press(cx, "enter");
            draw(cx);
            assert!(cx.debug_bounds("test-observed-outcome").is_some());
            if locale == Locale::Vi {
                press(cx, "escape");
                draw(cx);
                press(cx, "down");
                draw(cx);
                press(cx, "tab");
                press(cx, "enter");
                draw(cx);
                assert!(cx.debug_bounds("test-observed-outcome").is_some());
                studio.read_with(cx, |s, _| {
                    let p = s.test_panel.as_ref().unwrap();
                    let State::Started { test, .. } = &p.state else {
                        panic!();
                    };
                    assert_eq!(p.selected, Some(5));
                    assert_eq!(test.results()[5].outcome, Outcome::Message(None));
                });
                // Fault-inject the same document/session replacement token used
                // by Open, retaining byte/revision equality. This is not
                // a public Open while the Draft Test owns the application.
                studio.update(cx, |s, c| {
                    s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                        "Synthetic Result Detail",
                        EditorSession::new(workflow.clone()),
                    ))));
                    s.document_session = Rc::new(());
                    assert_eq!(s.document.editable().unwrap().workflow_bytes(), baseline.0);
                    c.notify();
                });
                draw(cx);
                assert!(cx.debug_bounds("test-observed-outcome").is_none());
                press(cx, "escape");
                draw(cx);
                assert!(studio.read_with(cx, |s, _| s.test_panel.is_none()));
            } else {
                press(cx, "escape");
                draw(cx);
                let show_step = cx.debug_bounds("test-action").unwrap();
                cx.simulate_click(show_step.center(), Modifiers::default());
                draw(cx);
                studio.read_with(cx, |s, _| {
                    assert!(s.test_panel.is_none());
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.selected.as_ref(), Some(&pivot));
                    assert_eq!(draft.workflow_bytes(), baseline.0);
                    assert_eq!(draft.editor().history_state(), baseline.1);
                });
            }
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn observed_detail_selects_the_displayed_completed_result_in_the_parent_list(
        cx: &mut TestAppContext,
    ) {
        observed_detail_route(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn observed_detail_reveals_its_exact_step_in_designer(cx: &mut TestAppContext) {
        observed_detail_route(cx, true);
    }

    #[cfg(debug_assertions)]
    fn observed_detail_route(cx: &mut TestAppContext, designer: bool) {
        use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let log = |name| Node::Action {
            id: Id::new(name).unwrap(),
            action: Action::Log {
                message: "local masked fixture".into(),
            },
        };
        let workflow = WorkflowDocument::new(
            Id::new("observed_neighbours").unwrap(),
            7,
            vec![
                log("before"),
                Node::If {
                    id: Id::new("pivot").unwrap(),
                    condition: true,
                    then_body: vec![log("inside")],
                    else_body: vec![log("not_taken")],
                },
                log("after"),
                log("last"),
            ],
        )
        .unwrap();
        for (locale, dark, width, height, stop) in [
            (Locale::Vi, true, 352., 320., true),
            (Locale::En, false, 960., 480., false),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            let baseline = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                    "Observed prefix",
                    EditorSession::new(workflow.clone()),
                ))));
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            draw(cx);
            cx.simulate_keystrokes("f5");
            draw(cx);
            press(cx, "enter");
            draw(cx);
            for _ in 0..if stop { 3 } else { 5 } {
                cx.executor().advance_clock(Duration::from_millis(310));
                draw(cx);
            }
            if stop {
                press(cx, "escape");
                draw(cx);
            }
            press(cx, "home");
            draw(cx);
            press(cx, "down");
            draw(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                let State::Started { test, .. } = &p.state else {
                    panic!("SETUP: real terminal receipt");
                };
                assert_eq!(
                    test.status(),
                    if stop {
                        Status::Stopped
                    } else {
                        Status::Complete
                    }
                );
                assert_eq!(test.results().len(), if stop { 3 } else { 5 });
                assert_eq!(p.selected, Some(1));
                assert_eq!(test.results()[1].id.as_str(), "pivot");
                assert_eq!(test.results()[2].id.as_str(), "inside");
                assert!(
                    !test
                        .results()
                        .iter()
                        .any(|row| row.id.as_str() == "not_taken")
                );
                if stop {
                    assert!(!test.results().iter().any(|row| row.id.as_str() == "after"));
                }
                p.scroll.offset()
            });
            press(cx, "tab");
            press(cx, "enter");
            draw(cx);
            assert!(cx.debug_bounds("test-observed-outcome").is_some());
            let next = cx.debug_bounds("test-observed-next").expect(
                "OBSERVED_RECEIPT_DETAIL_CANNOT_BROWSE: actual detail needs a safe next result",
            );
            let back = cx.debug_bounds("test-observed-back").unwrap();
            assert!(
                next.left() >= px(0.) && next.right() <= px(width) && next.bottom() <= px(height)
            );
            assert!(back.bottom() <= px(height));
            assert!(cx.debug_bounds("test-observed-step-pivot").is_some());
            press(cx, "down");
            draw(cx);
            assert!(cx.debug_bounds("test-observed-step-pivot").is_some());
            if stop {
                // Tab to Previous, then Next, then native keyboard activation.
                press(cx, "tab");
                draw(cx);
                press(cx, "tab");
                draw(cx);
                press(cx, "enter");
            } else {
                cx.simulate_click(next.center(), Modifiers::default());
            }
            draw(cx);
            assert!(cx.debug_bounds("test-observed-step-inside").is_some());
            assert!(cx.debug_bounds("test-observed-step-pivot").is_none());
            if designer {
                let reveal = cx
                    .debug_bounds("test-observed-show-in-designer")
                    .expect("OBSERVED_DETAIL_CANNOT_REVEAL_CURRENT_STEP");
                assert!(reveal.top() >= px(0.) && reveal.bottom() <= px(height));
                if stop {
                    press(cx, "shift-tab");
                    draw(cx);
                    press(cx, "shift-tab");
                    draw(cx);
                    press(cx, "enter");
                } else {
                    cx.simulate_click(reveal.center(), Modifiers::default());
                }
                for _ in 0..3 {
                    cx.run_until_parked();
                    cx.update(|w, c| {
                        w.simulate_next_frame(c);
                        w.refresh();
                        w.draw(c).clear(c);
                    });
                }
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert!(s.test_panel.is_none());
                    assert!(s.property.is_none() && s.picker.is_none());
                    let d = s.document.editable().unwrap();
                    assert_eq!(d.selected.as_ref().unwrap().as_str(), "inside");
                    assert_eq!(
                        (d.workflow_bytes(), d.editor().history_state()),
                        (baseline.0, baseline.1)
                    );
                    let controls = s.canvas_controls.borrow();
                    let card = &controls["node-inside"];
                    assert!(card.drawn && card.focus.is_focused(w));
                });
                continue;
            }
            let select = cx
                .debug_bounds("test-observed-select-in-results")
                .expect("OBSERVED_RESULT_CANNOT_SELECT_DISPLAYED_ROW");
            assert!(select.top() >= px(0.) && select.bottom() <= px(height));
            if stop {
                press(cx, "shift-tab");
                draw(cx);
                press(cx, "enter");
            } else {
                cx.simulate_click(select.center(), Modifiers::default());
            }
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().expect("actual result list");
                assert!(p.observed_detail.is_none() && p.primary.is_focused(w));
                assert_eq!(p.selected, Some(2));
                assert_eq!(p.completed_receipt_row(2).unwrap().id.as_str(), "inside");
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    baseline
                );
            });
        }
    }

    #[gpui::test]
    fn observed_detail_browses_only_the_receipt_prefix_and_returns_to_the_origin(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let log = |name| Node::Action {
            id: Id::new(name).unwrap(),
            action: Action::Log {
                message: "local masked fixture".into(),
            },
        };
        let workflow = WorkflowDocument::new(
            Id::new("observed_neighbours").unwrap(),
            7,
            vec![
                log("before"),
                Node::If {
                    id: Id::new("pivot").unwrap(),
                    condition: true,
                    then_body: vec![log("inside")],
                    else_body: vec![log("not_taken")],
                },
                log("after"),
                log("last"),
            ],
        )
        .unwrap();
        for (locale, dark, width, height, stop) in [
            (Locale::Vi, true, 352., 320., true),
            (Locale::En, false, 960., 480., false),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(width), px(height)));
            let baseline = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                    "Observed prefix",
                    EditorSession::new(workflow.clone()),
                ))));
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            draw(cx);
            cx.simulate_keystrokes("f5");
            draw(cx);
            press(cx, "enter");
            draw(cx);
            for _ in 0..if stop { 3 } else { 5 } {
                cx.executor().advance_clock(Duration::from_millis(310));
                draw(cx);
            }
            if stop {
                press(cx, "escape");
                draw(cx);
            }
            press(cx, "home");
            draw(cx);
            press(cx, "down");
            draw(cx);
            let original_scroll = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                let State::Started { test, .. } = &p.state else {
                    panic!("SETUP: real terminal receipt");
                };
                assert_eq!(
                    test.status(),
                    if stop {
                        Status::Stopped
                    } else {
                        Status::Complete
                    }
                );
                assert_eq!(test.results().len(), if stop { 3 } else { 5 });
                assert_eq!(p.selected, Some(1));
                assert_eq!(test.results()[1].id.as_str(), "pivot");
                assert_eq!(test.results()[2].id.as_str(), "inside");
                assert!(
                    !test
                        .results()
                        .iter()
                        .any(|row| row.id.as_str() == "not_taken")
                );
                if stop {
                    assert!(!test.results().iter().any(|row| row.id.as_str() == "after"));
                }
                p.scroll.offset()
            });
            press(cx, "tab");
            press(cx, "enter");
            draw(cx);
            assert!(cx.debug_bounds("test-observed-outcome").is_some());
            let next = cx.debug_bounds("test-observed-next").expect(
                "OBSERVED_RECEIPT_DETAIL_CANNOT_BROWSE: actual detail needs a safe next result",
            );
            let back = cx.debug_bounds("test-observed-back").unwrap();
            assert!(
                next.left() >= px(0.) && next.right() <= px(width) && next.bottom() <= px(height)
            );
            assert!(back.bottom() <= px(height));
            assert!(cx.debug_bounds("test-observed-step-pivot").is_some());
            press(cx, "down");
            draw(cx);
            assert!(cx.debug_bounds("test-observed-step-pivot").is_some());
            if stop {
                // Tab to Previous, then Next, then native keyboard activation.
                press(cx, "tab");
                draw(cx);
                press(cx, "tab");
                draw(cx);
                press(cx, "enter");
            } else {
                cx.simulate_click(next.center(), Modifiers::default());
            }
            draw(cx);
            assert!(cx.debug_bounds("test-observed-step-inside").is_some());
            assert!(cx.debug_bounds("test-observed-step-pivot").is_none());
            if stop {
                assert!(cx.debug_bounds("test-observed-next").is_none());
                press(cx, "right");
                draw(cx);
                assert!(cx.debug_bounds("test-observed-step-inside").is_some());
                assert!(cx.debug_bounds("test-observed-step-after").is_none());
            } else {
                press(cx, "right");
                draw(cx);
                assert!(cx.debug_bounds("test-observed-step-after").is_some());
            }
            let previous = cx.debug_bounds("test-observed-previous").unwrap();
            cx.simulate_click(previous.center(), Modifiers::default());
            draw(cx);
            assert!(
                cx.debug_bounds(if stop {
                    "test-observed-step-pivot"
                } else {
                    "test-observed-step-inside"
                })
                .is_some()
            );
            if stop {
                press(cx, "left");
                draw(cx);
                assert!(cx.debug_bounds("test-observed-step-before").is_some());
                assert!(cx.debug_bounds("test-observed-previous").is_none());
                press(cx, "left");
                draw(cx);
                assert!(cx.debug_bounds("test-observed-step-before").is_some());
            }
            press(cx, "escape");
            draw(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.selected, Some(1));
                assert_eq!(p.scroll.offset(), original_scroll);
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    baseline
                );
                assert!(!d.is_dirty() && !d.editor().can_undo());
                assert!(s.picker.is_none() && s.property.is_none() && s.debugger.is_none());
            });
            press(cx, "enter");
            draw(cx);
            assert!(cx.debug_bounds("test-observed-step-pivot").is_some());
        }
    }

    #[gpui::test]
    fn blocked_problems_page_by_visible_rows_without_activating(cx: &mut TestAppContext) {
        use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        for (locale, dark, viewport) in [
            (Locale::En, false, size(px(960.), px(480.))),
            (Locale::Vi, true, size(px(352.), px(320.))),
        ] {
            let blank = |index| Node::Action {
                id: Id::new(&format!("blank_{index}")).unwrap(),
                action: Action::Log {
                    message: " ".into(),
                },
            };
            let doc = WorkflowDocument::new(
                Id::new("paged_problems").unwrap(),
                17,
                vec![
                    blank(0),
                    Node::If {
                        id: Id::new("long_branch_for_a_wrapped_compact_problem_context").unwrap(),
                        condition: true,
                        then_body: (1..11).map(blank).collect(),
                        else_body: vec![],
                    },
                    blank(11),
                ],
            )
            .unwrap();
            let baseline = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                    "Synthetic Problems",
                    EditorSession::new(doc.clone()),
                ))));
                w.focus(&s.search_trigger, c);
                c.notify();
                s.document.editable().unwrap().portable_test_wire().unwrap()
            });
            cx.simulate_resize(viewport);
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("draft.test");
            press(cx, "enter");
            cx.run_until_parked();

            let last = cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s
                    .test_panel
                    .as_ref()
                    .expect("public draft check is mounted");
                assert!(matches!(panel.state, State::Blocked(_)));
                assert!(panel.primary.is_focused(w));
                assert_eq!(panel.selected, Some(0));
                assert_eq!(panel.rows(), 12);
                let view = panel.scroll.bounds();
                let end = panel.scroll.bounds_for_item(panel.rows() - 1).unwrap();
                assert!(view.size.height > px(0.) && end.top() > view.bottom());
                panel.rows() - 1
            });

            press(cx, "pagedown");
            cx.run_until_parked();
            let after_page = cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.test_panel.as_ref().unwrap();
                let index = panel.selected.unwrap();
                assert!(index > 0 && index < last);
                let view = panel.scroll.bounds();
                let row = panel.scroll.bounds_for_item(index).unwrap();
                let first = panel.scroll.bounds_for_item(0).unwrap();
                let following = panel.scroll.bounds_for_item(index + 1).unwrap();
                assert!(row.top() - first.top() <= view.size.height || index == 1);
                assert!(following.top() - first.top() > view.size.height);
                let offset = panel.scroll.offset().y;
                assert!(row.top() + offset < view.bottom() && row.bottom() + offset > view.top());
                assert!(panel.primary.is_focused(w));
                assert!(s.property.is_none() && s.picker.is_none());
                (index, panel.scroll.offset())
            });
            press(cx, "ctrl-pagedown");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let panel = s.test_panel.as_ref().unwrap();
                assert_eq!((panel.selected.unwrap(), panel.scroll.offset()), after_page);
            });
            press(cx, "f1");
            cx.run_until_parked();
            press(cx, "pagedown");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let panel = s.test_panel.as_ref().unwrap();
                assert!(panel.guide.is_some());
                assert_eq!((panel.selected.unwrap(), panel.scroll.offset()), after_page);
            });
            press(cx, "escape");
            cx.run_until_parked();
            press(cx, "pageup");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let panel = s.test_panel.as_ref().unwrap();
                assert!(panel.guide.is_none());
                assert_eq!(panel.selected, Some(0));
            });
            press(cx, "end");
            press(cx, "pagedown");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                assert_eq!(s.test_panel.as_ref().unwrap().selected, Some(last));
            });
            press(cx, "home");
            press(cx, "pageup");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.test_panel.as_ref().unwrap();
                assert_eq!(panel.selected, Some(0));
                assert!(panel.primary.is_focused(w));
                assert!(s.property.is_none() && s.picker.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.document(), &doc);
                assert_eq!(draft.portable_test_wire().unwrap(), baseline);
                assert!(draft.selected.is_none());
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            });
            press(cx, "escape");
            cx.run_until_parked();
            assert!(studio.read_with(cx, |s, _| s.test_panel.is_none()));
        }
    }

    #[gpui::test]
    fn problems_navigation_ignores_modified_arrows_without_revealing_the_controlling_if(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(bind_keys);
        for (locale, dark, viewport) in [
            (Locale::En, false, size(px(960.), px(600.))),
            (Locale::Vi, true, size(px(352.), px(320.))),
        ] {
            let blank = |id| Node::Action {
                id: Id::new(id).unwrap(),
                action: Action::Log {
                    message: " ".into(),
                },
            };
            let draft = WorkflowDocument::new(
                Id::new("synthetic_problems_shortcuts").unwrap(),
                1,
                vec![
                    Node::If {
                        id: Id::new("controlling_if").unwrap(),
                        condition: true,
                        then_body: vec![blank("nested_problem")],
                        else_body: vec![],
                    },
                    blank("main_problem"),
                ],
            )
            .unwrap();
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let before = studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                    "Synthetic Problems keyboard navigation",
                    EditorSession::new(draft),
                ))));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.focus, c);
                c.notify();
                s.document.editable().unwrap().portable_test_wire().unwrap()
            });
            cx.simulate_keystrokes("f5");
            cx.run_until_parked();
            cx.update(|w, c| {
                let panel = studio.read(c).test_panel.as_ref().unwrap();
                assert_eq!(panel.rows(), 2);
                assert_eq!(panel.controlling_if().unwrap().as_str(), "controlling_if");
                assert!(panel.primary.is_focused(w));
            });
            for key in ["ctrl-left", "ctrl-end", "shift-down", "ctrl-escape"] {
                press(cx, key);
                cx.run_until_parked();
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let panel = s.test_panel.as_ref().expect("MODIFIED_KEY_LEFT_PROBLEMS");
                    assert_eq!(panel.selected, Some(0), "modified gesture: {key}");
                    assert!(panel.primary.is_focused(w));
                    assert!(s.document.editable().unwrap().selected.is_none());
                });
            }
            press(cx, "f1");
            press(cx, "ctrl-escape");
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.as_ref().unwrap().guide.is_some());
            });
            press(cx, "escape");
            press(cx, "end");
            studio.read_with(cx, |s, _| {
                let panel = s.test_panel.as_ref().unwrap();
                assert!(panel.guide.is_none());
                assert_eq!(panel.target(locale).unwrap().as_str(), "main_problem");
            });
            press(cx, "home");
            press(cx, "left");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none() && s.property.is_none() && s.picker.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "controlling_if");
                assert_eq!(draft.portable_test_wire().unwrap(), before);
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            });
        }
    }

    #[gpui::test]
    fn draft_test_links_to_blocked_step_without_reading(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_keystrokes("ctrl-o");
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/read-csv.lwflow");
        cx.simulate_path_prompt_response(|_| Some(vec![path]));
        cx.run_until_parked();
        studio.update(cx, |s, _| {
            s.document.editable_mut().unwrap().selected = None;
            s.locale = Locale::Vi;
        });
        cx.simulate_keystrokes("ctrl-k v a l i d a t e enter");
        assert!(studio.read_with(cx, |s, _| matches!(
            &s.test_panel.as_ref().unwrap().state,
            State::Blocked(problems) if matches!(problems.as_slice(), [Diagnostic { problem: Problem::Unsupported(_, "csv.read"), location: Location::Main }])
        )));
        press(cx, "enter");
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_paths());
        studio.read_with(cx, |s, _| {
            assert!(s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "read");
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn pointer_selects_a_problem_for_help_before_explicit_repair(cx: &mut TestAppContext) {
        use lensweft_editor::TextField;
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, dark, viewport) in [
            (Locale::En, false, size(px(960.), px(480.))),
            (Locale::Vi, true, size(px(352.), px(320.))),
        ] {
            let mut fixture: Value =
                serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
            let mut typed = fixture["body"][0]["else"][0].clone();
            typed["inputs"]["text"]["value"]["value"] = json!("Synthetic source");
            fixture["body"] = json!([
                {
                    "id": "other_problem", "kind": "action", "action": "system.log", "version": 1,
                    "inputs": {
                        "message": {"kind": "literal", "value": {"type": "Text", "value": " "}}
                    },
                    "outputs": {}
                },
                typed
            ]);
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("expected synthetic editable authoring fixture");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let (wire, history) = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                )
            });
            let draw = |cx: &mut VisualTestContext| cx.update(|w, c| w.draw(c).clear(c));

            press(cx, "f5");
            draw(cx);
            studio.update(cx, |s, c| {
                let panel = s.test_panel.as_mut().unwrap();
                assert_eq!(panel.rows(), 3);
                assert_eq!(panel.selected, Some(0));
                // Harness positions the compact viewport only; the actual
                // pointer release below selects the second diagnostic.
                panel.scroll.scroll_to_item(1);
                c.notify();
            });
            draw(cx);
            let list = cx.debug_bounds("test-results").unwrap();
            let row = cx.debug_bounds("test-row-1").unwrap();
            let top = list.top().max(row.top());
            let bottom = list.bottom().min(row.bottom());
            assert!(top < bottom && row.center().x > list.left() && row.center().x < list.right());
            cx.simulate_click(
                point(row.center().x, top + (bottom - top) / 2.),
                Default::default(),
            );
            draw(cx);
            let offset = cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s
                    .test_panel
                    .as_ref()
                    .expect("selection must keep Problems open");
                assert_eq!(panel.selected, Some(1));
                assert!(panel.primary.is_rendered(w) && panel.primary.is_focused(w));
                assert!(panel.guide.is_none() && s.property.is_none() && s.picker.is_none());
                assert!(matches!(
                    &panel.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "clean_label"
                ));
                let draft = s.document.editable().unwrap();
                assert!(draft.selected.is_none());
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
                panel.scroll.offset()
            });

            let help = cx.debug_bounds("test-help").unwrap();
            cx.simulate_click(help.center(), Default::default());
            draw(cx);
            studio.read_with(cx, |s, _| {
                let panel = s.test_panel.as_ref().unwrap();
                let guide = panel.guide.as_ref().unwrap();
                assert!(guide.heading.ends_with(" · clean_label"));
                assert!(
                    guide
                        .items()
                        .any(|item| item == locale.label(Msg::HelpFind))
                );
                assert_eq!(panel.selected, Some(1));
                assert!(s.picker.is_none() && s.property.is_none());
            });
            let back_to_problems = cx.debug_bounds("test-help").unwrap();
            cx.simulate_click(back_to_problems.center(), Default::default());
            draw(cx);
            studio.read_with(cx, |s, _| {
                let panel = s.test_panel.as_ref().unwrap();
                assert!(panel.guide.is_none());
                assert_eq!(panel.selected, Some(1));
                assert_eq!(panel.scroll.offset(), offset);
            });

            let primary = cx.debug_bounds("test-action").unwrap();
            assert!(primary.bottom() <= viewport.height && primary.right() <= viewport.width);
            cx.simulate_click(primary.center(), Default::default());
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.test_panel.is_none() && s.property.is_none());
                let picker = s
                    .picker
                    .as_ref()
                    .expect("only explicit repair opens the form");
                assert!(matches!(picker.phase, Phase::Bindings(_)));
                assert!(picker.phase.focus_handle(c).is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "clean_label");
            });
            press(cx, "enter");
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.picker.as_ref().unwrap().error,
                    Some(file_form::required(TextField::Find, locale))
                );
            });
            press(cx, "escape");
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none() && s.picker.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
                assert_eq!(draft.editor().history_state(), history);
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            });
        }
    }

    #[gpui::test]
    fn blocked_pointer_selection_refuses_retired_panel_and_same_wire_replacement(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let doc = WorkflowDocument::new(
            Id::new("pointer_fence").unwrap(),
            7,
            ["first", "second"]
                .into_iter()
                .map(|id| Node::Action {
                    id: Id::new(id).unwrap(),
                    action: Action::Log {
                        message: " ".into(),
                    },
                })
                .collect(),
        )
        .unwrap();
        studio.update_in(cx, |s, w, c| {
            s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                "Pointer fence",
                EditorSession::new(doc.clone()),
            ))));
            w.focus(&s.focus, c);
            c.notify();
        });
        press(cx, "f5");
        cx.update(|w, c| w.draw(c).clear(c));
        let prior = studio.read_with(cx, |s, _| s.test_panel.as_ref().unwrap().primary.clone());
        press(cx, "escape");
        press(cx, "f5");
        cx.update(|w, c| w.draw(c).clear(c));
        studio.update_in(cx, |s, w, c| {
            let panel = s.test_panel.as_ref().unwrap();
            let current = panel.primary.clone();
            assert_ne!(prior, current);
            assert!(current.is_rendered(w) && current.is_focused(w));
            // Directly redeliver identities as fault injection; this is
            // neither a native pointer race nor a public document swap.
            s.select_test_problem(&prior, 1, w, c);
            assert_eq!(s.test_panel.as_ref().unwrap().selected, Some(0));
            s.toggle_test_help(c);
            s.select_test_problem(&current, 1, w, c);
            assert_eq!(s.test_panel.as_ref().unwrap().selected, Some(0));
            assert!(s.test_panel.as_ref().unwrap().guide.is_some());
            s.toggle_test_help(c);
            s.document_session = Rc::new(());
            s.select_test_problem(&current, 1, w, c);
            assert_eq!(s.test_panel.as_ref().unwrap().selected, Some(0));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document(), &doc);
            assert!(draft.selected.is_none() && !draft.editor().can_undo());
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn problems_guide_names_current_typed_target_without_opening_repair(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(bind_keys);
        for (locale, dark, viewport, source, find) in [
            (
                Locale::En,
                false,
                size(px(960.), px(480.)),
                "Replace text · Source text · Text input · Required",
                "Replace text · Find · Text input · Required",
            ),
            (
                Locale::Vi,
                true,
                size(px(352.), px(320.)),
                "Thay thế văn bản · Văn bản gốc · Đầu vào Text · Bắt buộc",
                "Thay thế văn bản · Tìm chuỗi · Đầu vào Text · Bắt buộc",
            ),
        ] {
            // Use the existing inactive-branch sample, in memory only. The
            // current canvas selection deliberately never becomes this step.
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("expected editable synthetic sample");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            cx.simulate_accessibility_activation();
            let (wire, history) = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                )
            });
            let draw = |cx: &mut VisualTestContext| cx.update(|w, c| w.draw(c).clear(c));

            press(cx, "f5");
            for (index, expected) in [source, find].into_iter().enumerate() {
                press(cx, "f1");
                draw(cx);
                let guide = cx.debug_bounds("test-help-body").unwrap();
                let detail = cx.debug_bounds("test-help-typed-target").unwrap();
                assert!(detail.top() >= guide.top() && detail.top() < guide.bottom());
                assert!(detail.left() >= guide.left() && detail.right() <= guide.right());
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let panel = s.test_panel.as_ref().unwrap();
                    assert!(panel.primary.is_focused(w));
                    assert_eq!(panel.selected, Some(index));
                    assert!(
                        panel
                            .guide
                            .as_ref()
                            .unwrap()
                            .heading
                            .ends_with(" · clean_label")
                    );
                    assert!(matches!(
                        panel.selected_problem().unwrap().location,
                        Location::Inactive(_)
                    ));
                    assert!(s.picker.is_none() && s.property.is_none());
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                        node["aria"]["role"] == "Heading" && node["aria"]["label"] == expected
                    }));
                });
                press(cx, "escape");
                draw(cx);
                assert!(cx.debug_bounds("test-help-typed-target").is_none());
                press(cx, "down");
            }

            // The independent unsupported-action diagnostic remains visible
            // and never claims a repairable typed field.
            press(cx, "f1");
            draw(cx);
            assert!(cx.debug_bounds("test-help-typed-target").is_none());
            studio.read_with(cx, |s, _| {
                let panel = s.test_panel.as_ref().unwrap();
                assert!(panel.guide.is_some() && panel.selected == Some(2));
                assert!(matches!(
                    panel.selected_problem().unwrap().problem,
                    Problem::Unsupported(_, "text.replace")
                ));
            });
            press(cx, "escape");
            press(cx, "up");
            press(cx, "f1");
            draw(cx);
            assert!(cx.debug_bounds("test-help-typed-target").is_some());
            studio.update(cx, |s, c| {
                // Same-wire retired session fault injection, not public Open.
                s.document_session = Rc::new(());
                c.notify();
            });
            draw(cx);
            assert!(cx.debug_bounds("test-help-typed-target").is_none());
            press(cx, "escape");
            press(cx, "escape");
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none() && s.property.is_none() && s.picker.is_none());
                let draft = s.document.editable().unwrap();
                assert!(draft.selected.is_none() && !draft.is_dirty());
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
                assert_eq!(draft.editor().history_state(), history);
            });
            assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn guide_show_step_reveals_designer_without_starting_explicit_repair(cx: &mut TestAppContext) {
        use lensweft_editor::TextField;
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, dark, viewport) in [
            (Locale::En, false, size(px(960.), px(480.))),
            (Locale::Vi, true, size(px(352.), px(320.))),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("expected synthetic editable workflow");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let (wire, history) = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.portable_test_wire().unwrap(),
                    draft.editor().history_state(),
                )
            });
            let draw = |cx: &mut VisualTestContext| cx.update(|w, c| w.draw(c).clear(c));
            draw(cx);
            if dark {
                cx.simulate_keystrokes("alt-3");
                draw(cx);
            }

            for key in ["f5", "down", "f1"] {
                press(cx, key);
            }
            draw(cx);
            let show = cx.debug_bounds("test-guide-show-step").unwrap();
            let original_help = cx.debug_bounds("test-help").unwrap();
            let primary = cx.debug_bounds("test-action").unwrap();
            assert!(
                show.size.width > px(0.)
                    && show.left() >= original_help.right()
                    && show.right() <= viewport.width
                    && show.bottom() < primary.top()
            );
            press(cx, "shift-tab");
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.test_panel.as_ref().unwrap();
                assert!(panel.guide_show.is_focused(w) && panel.guide_show.is_rendered(w));
                assert_eq!(panel.selected, Some(1));
                assert!(s.picker.is_none() && s.property.is_none());
            });
            press(cx, "escape");
            draw(cx);
            assert!(cx.debug_bounds("test-guide-show-step").is_none());
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.test_panel.as_ref().unwrap();
                assert!(panel.primary.is_focused(w) && panel.guide.is_none());
                assert_eq!(panel.selected, Some(1));
            });
            press(cx, "f1");
            draw(cx);
            if dark {
                let show = cx.debug_bounds("test-guide-show-step").unwrap();
                cx.simulate_click(show.center(), Default::default());
            } else {
                press(cx, "shift-tab");
                cx.simulate_event(KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                    is_held: true,
                    prefer_character_input: false,
                });
                assert!(studio.read_with(cx, |s, _| s.test_panel.is_some()));
                press(cx, "enter");
            }
            for _ in 0..2 {
                cx.update(|w, c| {
                    assert!(w.simulate_next_frame(c) > 0);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                assert!(s.test_panel.is_none() && s.property.is_none() && s.picker.is_none());
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "clean_label");
                assert!(if dark {
                    draft.view == View::Steps
                } else {
                    draft.view == View::Flowchart
                });
                let controls = s.canvas_controls.borrow();
                let control = controls.get("node-clean_label").unwrap();
                assert!(control.focus.is_rendered(w) && control.focus.is_focused(w));
                assert!(control.drawn && control.bounds.get().size.height > px(0.));
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
                assert_eq!(draft.editor().history_state(), history);
                assert!(!draft.editor().can_undo() && !draft.is_dirty());
            });

            // An already non-repair diagnostic must not gain a second
            // Show step control. The existing Primary remains its route.
            for key in ["f5", "end", "f1"] {
                press(cx, key);
            }
            draw(cx);
            assert!(cx.debug_bounds("test-guide-show-step").is_none());
            for key in ["escape", "escape"] {
                press(cx, key);
            }
            draw(cx);

            // The ordinary Primary still opens the same typed repair on a
            // separate deliberate request; Show step did not change its role.
            for key in ["f5", "down", "enter"] {
                press(cx, key);
            }
            draw(cx);
            assert!(studio.read_with(cx, |s, _| s.picker.is_some() && s.test_panel.is_none()));
            press(cx, "enter");
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.picker.as_ref().unwrap().error,
                    Some(file_form::required(TextField::Find, locale))
                );
            });
            press(cx, "escape");
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
                assert_eq!(draft.editor().history_state(), history);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn guide_show_step_refuses_old_diagnostic_and_same_wire_session(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(bind_keys);
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
        else {
            panic!("expected synthetic editable workflow");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        studio.update_in(cx, |s, w, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            w.focus(&s.focus, c);
            c.notify();
        });
        let draw = |cx: &mut VisualTestContext| cx.update(|w, c| w.draw(c).clear(c));
        draw(cx);
        press(cx, "f5");
        press(cx, "f1");
        draw(cx);
        let (painted, prior) = studio.read_with(cx, |s, _| {
            let p = s.test_panel.as_ref().unwrap();
            (p.guide_show.clone(), p.guide_show_step(s).unwrap())
        });
        press(cx, "escape");
        press(cx, "down");
        press(cx, "f1");
        draw(cx);
        studio.update_in(cx, |s, w, c| {
            assert!(painted.is_rendered(w));
            let current = s.test_panel.as_ref().unwrap().guide_show_step(s).unwrap();
            assert_ne!(prior.diagnostic, current.diagnostic);
            assert_ne!(prior.visit, current.visit);
            assert_eq!(
                prior.node, current.node,
                "different fields of the same stable node"
            );
            // Direct fault injection of retained painted identity, not a
            // physical pointer event delivered after changing diagnostics.
            s.show_test_guide_step(&painted, &prior, w, c);
            assert!(s.test_panel.is_some());
            assert!(s.document.editable().unwrap().selected.is_none());
            w.focus(&painted, c);
            s.document_session = Rc::new(());
            s.show_test_guide_step(&painted, &current, w, c);
            assert!(s.test_panel.is_some());
            assert!(s.document.editable().unwrap().selected.is_none());
            c.notify();
        });
        draw(cx);
        assert!(cx.debug_bounds("test-guide-show-step").is_none());
        press(cx, "escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            let p = s.test_panel.as_ref().unwrap();
            assert!(p.guide.is_none() && p.primary.is_focused(w));
            assert!(s.document.editable().unwrap().selected.is_none());
            assert!(s.picker.is_none() && s.property.is_none());
        });
    }

    #[cfg(debug_assertions)]
    fn open_guide_visit(
        cx: &mut TestAppContext,
        viewport: gpui::Size<Pixels>,
    ) -> (Entity<Studio>, &mut VisualTestContext, Vec<u8>) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
        else {
            panic!("expected editable synthetic draft");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(viewport);
        let wire = studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            w.focus(&s.focus, c);
            c.notify();
            s.document.editable().unwrap().portable_test_wire().unwrap()
        });
        cx.update(|w, c| w.draw(c).clear(c));
        for key in ["f5", "down", "f1"] {
            press(cx, key);
        }
        cx.update(|w, c| w.draw(c).clear(c));
        (studio, cx, wire)
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn guide_show_step_held_press_cannot_retarget_same_diagnostic_visit(cx: &mut TestAppContext) {
        use gpui::MouseButton;

        cx.update(bind_keys);
        for inject_no_closed_frame in [false, true] {
            let (studio, cx, wire) = open_guide_visit(cx, size(px(352.), px(320.)));
            let from = cx.debug_bounds("test-guide-show-step").unwrap();
            assert!(from.size.width > px(0.) && from.size.height > px(0.));
            let prior = studio.read_with(cx, |s, _| {
                s.test_panel.as_ref().unwrap().guide_show_step(s).unwrap()
            });
            cx.simulate_mouse_down(from.center(), MouseButton::Left, Default::default());
            assert!(studio.read_with(cx, |s, _| {
                s.test_panel.as_ref().unwrap().guide_show_step(s).as_ref() == Some(&prior)
            }));

            if inject_no_closed_frame {
                // Both real Guide keyboard handlers run in one modeled
                // update with no intermediate closed-frame draw. Press and
                // release still dispatch through the GPUI pointer path.
                studio.update_in(cx, |s, w, c| {
                    let event = |key| KeyDownEvent {
                        keystroke: gpui::Keystroke::parse(key).unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    };
                    s.test_key(&event("escape"), w, c);
                    assert!(s.test_panel.as_ref().unwrap().guide.is_none());
                    s.test_key(&event("f1"), w, c);
                });
            } else {
                // Public event contrast with the actual closed frame painted.
                press(cx, "escape");
                cx.update(|w, c| w.draw(c).clear(c));
                assert!(cx.debug_bounds("test-guide-show-step").is_none());
                press(cx, "f1");
            }
            cx.update(|w, c| w.draw(c).clear(c));
            let to = cx.debug_bounds("test-guide-show-step").unwrap();
            assert_eq!(from, to, "the release must land on the replacement hitbox");
            let current = studio.read_with(cx, |s, _| {
                s.test_panel.as_ref().unwrap().guide_show_step(s).unwrap()
            });
            assert_eq!(prior.diagnostic, current.diagnostic);
            assert_eq!(prior.node, current.node);
            assert_ne!(prior.visit, current.visit);
            assert_ne!(prior.element_id(), current.element_id());

            cx.simulate_mouse_up(from.center(), MouseButton::Left, Default::default());
            studio.read_with(cx, |s, _| {
                assert!(
                    s.test_panel.as_ref().unwrap().guide_show_step(s).as_ref() == Some(&current)
                );
                let draft = s.document.editable().unwrap();
                assert!(draft.selected.is_none() && !draft.editor().can_undo());
                assert!(s.picker.is_none() && s.property.is_none());
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
            });

            // A fresh, ordinary physical pair at the identical hitbox is
            // still a deliberate Reveal; the stale-release fix is not a
            // blanket suppression of pointer activation.
            cx.simulate_mouse_down(to.center(), MouseButton::Left, Default::default());
            cx.simulate_mouse_up(to.center(), MouseButton::Left, Default::default());
            for _ in 0..2 {
                cx.update(|w, c| {
                    assert!(w.simulate_next_frame(c) > 0);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                assert!(s.test_panel.is_none() && s.picker.is_none() && s.property.is_none());
                assert_eq!(draft.selected.as_ref(), Some(&current.node));
                let controls = s.canvas_controls.borrow();
                let reveal = controls.get("node-clean_label").unwrap();
                assert!(reveal.drawn && reveal.focus.is_rendered(w) && reveal.focus.is_focused(w));
                assert_eq!(draft.portable_test_wire().unwrap(), wire);
                assert!(!draft.editor().can_undo());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn guide_show_step_deferred_reveal_refuses_a_different_designer_view(cx: &mut TestAppContext) {
        use gpui::MouseButton;

        cx.update(bind_keys);
        let (studio, cx, wire) = open_guide_visit(cx, size(px(640.), px(430.)));
        let old = cx.debug_bounds("test-guide-show-step").unwrap().center();
        cx.simulate_mouse_down(old, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(old, MouseButton::Left, Default::default());
        cx.update(|w, c| {
            // Deliver the first real continuation and paint Flowchart, but
            // deliberately retain the final Show step callback.
            assert!(w.simulate_next_frame(c) > 0);
            w.refresh();
            w.draw(c).clear(c);
            let s = studio.read(c);
            assert!(s.test_panel.is_none());
            assert!(s.focus.is_focused(w));
            assert!(s.document.editable().unwrap().view == View::Flowchart);
        });

        cx.simulate_keystrokes("alt-3");
        cx.update(|w, c| w.draw(c).clear(c));
        let offset = cx.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.focus.is_focused(w) && draft.view == View::Steps);
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "clean_label");
            let controls = s.canvas_controls.borrow();
            let control = controls.get("node-clean_label").unwrap();
            // A real, measurable destination exists in the replacement view,
            // so the refusal cannot be explained by an absent control.
            assert!(control.drawn && control.focus.is_rendered(w));
            assert!(!control.focus.is_focused(w));
            s.scroll.offset()
        });
        cx.update(|w, c| {
            assert!(w.simulate_next_frame(c) > 0);
            w.refresh();
            w.draw(c).clear(c);
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.focus.is_focused(w) && draft.view == View::Steps);
            assert_eq!(s.scroll.offset(), offset);
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "clean_label");
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert!(!draft.editor().can_undo() && !draft.is_dirty());
            assert!(s.picker.is_none() && s.property.is_none());
        });
    }
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn guide_footer_back_restores_the_same_scrolled_typed_problem_before_leaving_problems(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::{
            TextField,
            workflow::{OpenedWorkflow, decode},
        };
        use serde_json::{Value, json};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, dark, viewport, keyboard) in [
            (Locale::En, false, size(px(1280.), px(800.)), false),
            (Locale::Vi, true, size(px(352.), px(320.)), true),
        ] {
            let mut fixture: Value =
                serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
            let row = fixture["body"][0]["else"][0].clone();
            let actions = (0..12)
                .map(|i| {
                    let mut action = row.clone();
                    action["id"] = json!(if i == 11 {
                        "guide_target".into()
                    } else {
                        format!("prior_{i}")
                    });
                    action
                })
                .collect::<Vec<_>>();
            fixture["body"][0]["else"] = Value::Array(actions);
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("existing typed authoring fixture with multiple diagnoses");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_accessibility_activation();
            cx.simulate_resize(viewport);
            let (wire, history, pin) = studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("review").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    DraftPin::current(s).unwrap(),
                )
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let visible = |cx: &mut VisualTestContext, index| {
                // Twelve steps produce Source, Find and Unsupported in
                // order. The final Find is ordinal 34; GPUI requires a
                // static debug selector for that exact mounted row.
                assert_eq!(index, 34);
                let row = cx.debug_bounds("test-row-34").expect("real diagnostic row");
                let list = cx
                    .debug_bounds("test-results")
                    .expect("real scroll aperture");
                assert!(row.bottom() > list.top() && row.top() < list.bottom());
            };
            let type_is_find = |panel: &Panel| {
                assert!(matches!(&panel.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "guide_target"));
            };
            draw(cx);
            cx.simulate_keystrokes("ctrl-k");
            draw(cx);
            cx.simulate_input("draft.test");
            press(cx, "enter");
            draw(cx);
            press(cx, "end");
            draw(cx);
            press(cx, "up");
            draw(cx);
            let (index, offset, prior) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().expect("standalone real Problems");
                type_is_find(p);
                assert!(p.review_return.is_none() && p.guide.is_none());
                assert!(p.primary.is_focused(w));
                assert!(
                    p.scroll.offset().y < px(0.),
                    "setup must genuinely scroll Problems"
                );
                (p.selected.unwrap(), p.scroll.offset(), p.primary.clone())
            });
            visible(cx, index);
            press(cx, "f1");
            draw(cx);
            press(cx, "end");
            draw(cx);
            assert!(cx.debug_bounds("test-help-body").is_some());
            assert!(cx.debug_bounds("test-results").is_none());
            let from = cx.debug_bounds("test-back").unwrap();
            assert!(from.left() >= px(0.) && from.right() <= viewport.width);
            assert!(from.top() >= px(0.) && from.bottom() <= viewport.height);

            if keyboard {
                press(cx, "tab");
                draw(cx);
                cx.update(|w, c| {
                    assert!(
                        studio
                            .read(c)
                            .test_panel
                            .as_ref()
                            .unwrap()
                            .back
                            .is_focused(w)
                    )
                });
                press(cx, "enter");
            } else {
                cx.simulate_click(from.center(), Modifiers::default());
            }
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .test_panel
                    .as_ref()
                    .expect("Guide footer Back must return to the same Problems list");
                assert!(p.guide.is_none() && p.review_return.is_none());
                assert_eq!(p.selected, Some(index));
                type_is_find(p);
                assert_eq!(p.scroll.offset(), offset, "not the Guide's separate scroll");
                assert!(p.primary.is_focused(w) && p.primary.is_rendered(w));
                assert_ne!(p.primary, prior, "old control visits retire on return");
                assert!(pin.matches(s));
            });
            visible(cx, index);
            press(cx, "enter");
            draw(cx);
            studio.read_with(cx, |s, _| {
                let picker = s.picker.as_ref().expect("same typed repair from the returned list");
                assert!(matches!(picker.phase, Phase::Bindings(_)));
                let receipt = picker.standalone_repair.as_ref().unwrap();
                assert!(matches!(receipt.kind, StandaloneRepairKind::Field(field) if field.key == "from"));
                assert_eq!(receipt.target.as_str(), "guide_target");
                assert!(s.test_panel.is_none() && s.property.is_none());
            });
            press(cx, "escape");
            draw(cx);
            studio.read_with(cx, |s, _| {
                let p = s
                    .test_panel
                    .as_ref()
                    .expect("ordinary Cancel keeps the same problem");
                type_is_find(p);
                assert_eq!(p.scroll.offset(), offset);
                assert_eq!(p.selected, Some(index));
            });
            let back = cx.debug_bounds("test-back").unwrap();
            cx.simulate_click(back.center(), Modifiers::default());
            draw(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none() && s.picker.is_none() && s.debugger.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "review");
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().history_state(), history);
                assert!(pin.matches(s));
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn filtered_review_typed_cancel_restores_problems_and_nested_guide(cx: &mut TestAppContext) {
        use lensweft_editor::{
            TextField,
            workflow::{OpenedWorkflow, decode},
        };
        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("existing in-memory typed Problems fixture");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1320.), px(820.))
            });
            studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(compact, c);
                w.focus(&s.focus, c);
                w.activate_window();
                c.notify();
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let click = |cx: &mut VisualTestContext, selector: &'static str| {
                let b = cx.debug_bounds(selector).expect("mounted public control");
                cx.simulate_click(b.center(), Modifiers::default());
                draw(cx);
            };
            draw(cx);
            cx.simulate_keystrokes("ctrl-k");
            draw(cx);
            cx.simulate_input("view.debugger");
            draw(cx);
            press(cx, "enter");
            draw(cx);
            click(cx, "debugger-search");
            cx.simulate_input("clean_label");
            draw(cx);
            assert!(
                cx.debug_bounds("debugger-step-0").is_none()
                    && cx.debug_bounds("debugger-step-1").is_some()
            );
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                    d.debugger_marks.clone(),
                )
            };
            let before = studio.read_with(cx, snapshot);
            click(cx, "debugger-check");
            if compact {
                press(cx, "f1");
                draw(cx);
                assert!(cx.debug_bounds("test-help-body").is_some());
            }
            let (primary, selected, guide_visit)=studio.read_with(cx,|s,_| {let p=s.test_panel.as_ref().unwrap();assert!(p.review_return.is_some());assert!(matches!(&p.selected_problem().unwrap().problem,Problem::BlankInput(id,TextField::Source) if id.as_str()=="clean_label"));(p.primary.clone(),p.selected,p.guide.as_ref().map(|g|g.visit.clone()))});
            press(cx, "enter");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().expect("real typed field Repair");
                assert!(matches!(picker.phase, Phase::Bindings(_)));
                assert!(picker.phase.focus_handle(c).is_focused(w));
            });
            cx.simulate_input("discard this staged change");
            press(cx, "escape");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .test_panel
                    .as_ref()
                    .expect("REVIEW_TYPED_CANCEL_LOST_PROBLEMS");
                assert!(p.review_return.is_some());
                assert_eq!(p.selected, selected);
                assert_ne!(p.primary, primary);
                assert!(p.primary.is_focused(w));
                assert_eq!(p.guide.is_some(), compact);
                if let Some(guide) = &p.guide {
                    assert_ne!(Some(&guide.visit), guide_visit.as_ref());
                }
                assert!(s.picker.is_none() && s.debugger.is_none());
                assert!(s.log_recheck.is_none());
                assert_eq!(snapshot(s, c), before);
            });
            if compact {
                press(cx, "escape");
                draw(cx);
                assert!(cx.debug_bounds("test-results").is_some());
            }
            click(cx, "test-back");
            assert!(cx.debug_bounds("debugger-review").is_some());
            assert!(
                cx.debug_bounds("debugger-step-0").is_none()
                    && cx.debug_bounds("debugger-step-1").is_some()
            );
            studio.read_with(cx, |s, c| assert_eq!(snapshot(s, c), before));
            press(cx, "enter");
            draw(cx);
            assert!(
                cx.debug_bounds("test-results").is_some(),
                "Back restored Review's Check control"
            );
            assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn review_blank_log_cancel_restores_exact_problems_and_guide(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let mut fixture: Value =
                serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
            let blank = |id: &str| {
                json!({
                    "id": id, "kind": "action", "action": "system.log", "version": 1,
                    "inputs": {"message": {"kind": "literal", "value": {"type": "Text", "value": ""}}},
                    "outputs": {}
                })
            };
            fixture["body"][0]["else"] = json!([blank("other_log"), blank("target_log")]);
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("existing authored Log shape");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(if compact {
                size(px(352.), px(320.))
            } else {
                size(px(1320.), px(820.))
            });
            studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("review").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(compact, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            let repaint = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let click = |cx: &mut VisualTestContext, selector: &'static str| {
                let bounds = cx.debug_bounds(selector).expect("mounted public control");
                cx.simulate_click(bounds.center(), Modifiers::default());
                repaint(cx);
            };
            let snapshot = |s: &Studio, _: &App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    draft.debugger_marks.clone(),
                )
            };
            repaint(cx);
            press(cx, "ctrl-k");
            repaint(cx);
            cx.simulate_input("view.debugger");
            repaint(cx);
            press(cx, "enter");
            repaint(cx);
            click(cx, "debugger-search");
            cx.simulate_input("target_log");
            repaint(cx);
            assert!(cx.debug_bounds("debugger-step-1").is_none());
            assert!(cx.debug_bounds("debugger-step-2").is_some());
            let before = studio.read_with(cx, snapshot);
            click(cx, "debugger-check");
            press(cx, "down");
            repaint(cx);
            if compact {
                press(cx, "f1");
                repaint(cx);
                assert!(cx.debug_bounds("test-help-body").is_some());
            }
            let (primary, offset, guide) = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert!(p.review_return.is_some());
                assert_eq!(p.selected, Some(1));
                assert!(matches!(&p.selected_problem().unwrap().problem,
                    Problem::Blank(id) if id.as_str() == "target_log"));
                (
                    p.primary.clone(),
                    p.scroll.offset(),
                    p.guide
                        .as_ref()
                        .map(|g| (g.visit.clone(), g.scroll.offset())),
                )
            });
            press(cx, "enter");
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let edit = s.property.as_ref().expect("real Log Message editor");
                assert!(edit.input.focus_handle(c).is_focused(w));
                assert!(s.test_panel.is_none() && s.debugger.is_none());
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "target_log"
                );
            });
            cx.simulate_input("discard this staged Log text");
            if compact {
                press(cx, "escape");
            } else {
                click(cx, "cancel-message");
            }
            repaint(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .test_panel
                    .as_ref()
                    .expect("REVIEW_LOG_CANCEL_LOST_PROBLEMS");
                assert!(p.review_return.is_some());
                assert_eq!(p.selected, Some(1));
                assert_eq!(p.scroll.offset(), offset);
                assert_ne!(p.primary, primary);
                assert!(p.primary.is_rendered(w) && p.primary.is_focused(w));
                assert_eq!(p.guide.is_some(), compact);
                if let Some(g) = &p.guide {
                    let (old_visit, old_offset) = guide.as_ref().unwrap();
                    assert_ne!(&g.visit, old_visit);
                    assert_eq!(g.scroll.offset(), *old_offset);
                    assert!(g.heading.ends_with(" · target_log"));
                }
                assert!(s.property.is_none() && s.debugger.is_none() && s.log_recheck.is_none());
                assert_eq!(snapshot(s, c), before);
            });
            if compact {
                press(cx, "escape");
                repaint(cx);
                assert!(cx.debug_bounds("test-results").is_some());
            }
            // Back resumes the exact filtered Review and focuses its Check button.
            click(cx, "test-back");
            assert!(cx.debug_bounds("debugger-review").is_some());
            assert!(cx.debug_bounds("debugger-step-1").is_none());
            assert!(cx.debug_bounds("debugger-step-2").is_some());
            assert_eq!(studio.read_with(cx, snapshot), before);
            press(cx, "enter");
            repaint(cx);
            assert!(cx.debug_bounds("test-results").is_some());
            assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn review_problems_back_cannot_inherit_prior_visit_press(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
        else {
            panic!("SETUP: memory-only repair fixture");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.locale = Locale::Vi;
            c.notify();
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        draw(cx);
        cx.simulate_keystrokes("ctrl-k");
        draw(cx);
        cx.simulate_input("view.debugger");
        draw(cx);
        press(cx, "enter");
        draw(cx);
        let check = cx.debug_bounds("debugger-check").unwrap();
        cx.simulate_click(check.center(), Modifiers::default());
        draw(cx);
        let first = studio.read_with(cx, |s, _| {
            let p = s.test_panel.as_ref().unwrap();
            assert!(matches!(p.state, State::Blocked(_)));
            p.review_back_paint().unwrap()
        });
        let from = cx.debug_bounds("test-back").unwrap();
        cx.simulate_mouse_down(from.center(), MouseButton::Left, Modifiers::default());
        press(cx, "escape");
        draw(cx);
        assert!(cx.debug_bounds("debugger-review").is_some());
        // Continue via real restored Check keyboard focus without releasing
        // the old Problems Back pointer into that first visit.
        press(cx, "enter");
        draw(cx);
        let to = cx.debug_bounds("test-back").unwrap();
        assert_eq!(from, to);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(!s.review_back_is_current(&first, w));
            assert!(s.test_panel.as_ref().unwrap().review_return.is_some());
        });
        cx.simulate_mouse_up(to.center(), MouseButton::Left, Modifiers::default());
        draw(cx);
        assert!(
            cx.debug_bounds("debugger-review").is_none()
                && cx.debug_bounds("test-results").is_some()
        );
        cx.simulate_mouse_down(to.center(), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(to.center(), MouseButton::Left, Modifiers::default());
        draw(cx);
        assert!(
            cx.debug_bounds("debugger-review").is_some()
                && cx.debug_bounds("test-results").is_none()
        );
    }
    #[gpui::test]
    fn stale_problems_repair_refuses_same_wire_replacement_then_live_recheck_can_repair(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let repaint = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        for (locale, width, height) in [(Locale::En, 960., 480.), (Locale::Vi, 352., 320.)] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("SETUP: expected the supported typed repair fixture");
            };
            cx.simulate_resize(size(px(width), px(height)));
            studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            repaint(cx);
            press(cx, "f5");
            repaint(cx);
            assert!(cx.debug_bounds("test-action").is_some());
            let baseline = studio.update_in(cx, |s, w, c| {
                assert!(matches!(
                    s.test_panel
                        .as_ref()
                        .unwrap()
                        .selected_problem()
                        .map(|p| &p.problem),
                    Some(Problem::BlankInput(..))
                ));
                let wire = s.document.editable().unwrap().workflow_bytes();
                let OpenedWorkflow::Editable(replacement) = decode(&wire).unwrap() else {
                    panic!("SETUP: same-wire replacement");
                };
                // Synthetic late painted primary callback; keep the outer
                // session, wire and revision but replace the actual Draft.
                let mut replacement = Draft::new(replacement);
                replacement.selected = Some(Id::new("review").unwrap());
                let baseline = (
                    replacement.workflow_bytes(),
                    replacement.editor().history_state(),
                    replacement.selected.clone(),
                );
                s.document = Document::Editable(Box::new(replacement));
                s.test_action(Choice::Primary, w, c);
                assert!(s.test_panel.is_some() && s.picker.is_none() && s.property.is_none());
                c.notify();
                baseline
            });
            repaint(cx);
            assert!(cx.debug_bounds("test-stale-check").is_some());
            assert!(cx.debug_bounds("test-action").is_none());
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    baseline
                );
            });
            press(cx, "escape");
            repaint(cx);
            assert!(studio.read_with(cx, |s, _| s.test_panel.is_none()));
            press(cx, "f5");
            repaint(cx);
            let live = cx
                .debug_bounds("test-action")
                .expect("live check may repair");
            cx.simulate_click(live.center(), Modifiers::default());
            repaint(cx);
            assert!(studio.read_with(cx, |s, _| {
                s.test_panel.is_none()
                    && s.picker
                        .as_ref()
                        .is_some_and(|p| matches!(p.phase, Phase::Bindings(_)))
            }));
            press(cx, "escape");
            repaint(cx);
            // Cancel keeps a live, re-mounted Problems visit; leave it before
            // repeating at the compact profile.
            press(cx, "escape");
            repaint(cx);
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn problems_rows_show_typed_context_and_keep_long_stable_ids_secondary(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, compact, expected_category, source, find) in [
            (
                Locale::En,
                false,
                "Required configuration",
                "Replace text · Source text · Text input · Required",
                "Replace text · Find · Text input · Required",
            ),
            (
                Locale::Vi,
                true,
                "Cấu hình bắt buộc",
                "Thay thế văn bản · Văn bản gốc · Đầu vào Text · Bắt buộc",
                "Thay thế văn bản · Tìm chuỗi · Đầu vào Text · Bắt buộc",
            ),
        ] {
            let authored_id = format!("clean_label_{}", "long_identifier_".repeat(5));
            let parent_id = format!("branch_review_{}", "long_identifier_".repeat(4));
            // Existing exact typed repair fixture, only replace the authored
            // names here to prove compact layout (no reload or access claim).
            let source_wire = include_str!("../samples/repair-text.lwflow")
                .replace("\"clean_label\"", &format!("\"{authored_id}\""))
                .replace("\"review\"", &format!("\"{parent_id}\""));
            let OpenedWorkflow::Editable(workflow) = decode(source_wire.as_bytes()).unwrap() else {
                panic!("canonically decoded synthetic repair shape")
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_accessibility_activation();
            cx.simulate_resize(if compact {
                size(px(352.), px(320.))
            } else {
                size(px(1320.), px(820.))
            });
            let original = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(compact, c);
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            });
            let repaint = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            repaint(cx);
            press(cx, "ctrl-k");
            repaint(cx);
            cx.simulate_input("draft.test");
            repaint(cx);
            press(cx, "enter");
            repaint(cx);

            let footer = cx.debug_bounds("test-action").unwrap();
            let id_bounds = cx.debug_bounds("test-row-stable-id-0").unwrap();
            let body = cx.debug_bounds("test-results").unwrap();
            assert!(id_bounds.left() >= body.left() && id_bounds.right() <= body.right());
            if compact {
                assert!(
                    id_bounds.size.height > px(20.),
                    "the long visible ID wraps: {id_bounds:?}"
                );
                assert!(
                    footer.left() >= px(0.)
                        && footer.right() <= px(352.)
                        && footer.bottom() <= px(320.)
                );
                assert!(body.bottom() <= footer.top());
            }

            for (index, expected) in [source, find].into_iter().enumerate() {
                let typed = cx.debug_bounds("test-row-typed-target").unwrap();
                assert!(typed.size.width > px(0.) && typed.size.height > px(0.));
                assert!(typed.left() >= body.left() && typed.right() <= body.right());
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let panel = s.test_panel.as_ref().unwrap();
                    assert!(panel.primary.is_focused(w) && panel.selected == Some(index));
                    assert!(matches!(panel.state, State::Blocked(_)));
                    let selected = panel.selected_problem().unwrap();
                    assert!(matches!(selected.location, Location::Inactive(_)));
                    assert!(
                        s.picker.is_none() && s.property.is_none() && s.live_presentation.is_none()
                    );
                    let context_text = context(&selected.location, locale);
                    let tree: serde_json::Value =
                        serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                    assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                        let label = node["aria"]["label"].as_str().unwrap_or_default();
                        node["aria"]["role"] == "ListBoxOption"
                            && node["aria"]["selected"] == true
                            && label.starts_with(expected_category)
                            && label.contains(expected)
                            && label.contains(&context_text)
                            && label.ends_with(&authored_id)
                            && !label.contains('\u{200b}')
                    }));
                });
                press(cx, "down");
                repaint(cx);
            }

            // Unsupported is a real separate third diagnostic. It must not
            // inherit the formerly selected required-field metadata.
            assert!(cx.debug_bounds("test-row-typed-target").is_none());
            assert_eq!(
                cx.debug_bounds("test-action").unwrap().bottom(),
                footer.bottom()
            );
            press(cx, "up");
            repaint(cx);
            assert!(cx.debug_bounds("test-row-typed-target").is_some());

            // Retire the same-wire session deliberately; UI must not create
            // fresh field context based on the old diagnosed snapshot.
            studio.update(cx, |s, c| {
                s.document_session = Rc::new(());
                c.notify();
            });
            repaint(cx);
            assert!(cx.debug_bounds("test-row-typed-target").is_none());
            press(cx, "escape");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    (
                        draft.workflow_bytes(),
                        draft.editor().history_state(),
                        draft.selected.clone()
                    ),
                    original
                );
                assert!(s.test_panel.is_none() && s.picker.is_none() && s.property.is_none());
            });
            assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        }
    }
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn cancelling_standalone_typed_repair_returns_to_exact_problem_without_editing(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::{
            TextField,
            workflow::{OpenedWorkflow, decode},
        };

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let fixture = include_bytes!("../samples/repair-text.lwflow");
        for (locale, dark, viewport, key_cancel) in [
            (Locale::Vi, true, size(px(352.), px(320.)), true),
            (Locale::En, false, size(px(1320.), px(820.)), false),
        ] {
            let Ok(OpenedWorkflow::Editable(workflow)) = decode(fixture) else {
                panic!("existing typed authoring fixture");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let (wire, history, pin) = studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("review").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    DraftPin::current(s).unwrap(),
                )
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let exact_find = |p: &Panel| {
                assert!(p.review_return.is_none() && p.guide.is_none());
                assert_eq!(p.selected, Some(1));
                assert!(matches!(&p.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "clean_label"));
            };
            let open_find = |cx: &mut VisualTestContext| {
                draw(cx);
                cx.simulate_keystrokes("ctrl-k");
                draw(cx);
                cx.simulate_input("draft.test");
                draw(cx);
                press(cx, "enter");
                draw(cx);
                press(cx, "down");
                draw(cx);
                let origin = cx.update(|w, c| {
                    let s = studio.read(c);
                    let p = s.test_panel.as_ref().expect("standalone Problems");
                    exact_find(p);
                    assert!(p.primary.is_rendered(w) && p.primary.is_focused(w));
                    (p.primary.clone(), p.scroll.offset())
                });
                press(cx, "enter");
                draw(cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let picker = s.picker.as_ref().expect("actual single-field typed repair");
                    assert!(matches!(picker.phase, Phase::Bindings(_)));
                    assert!(picker.phase.focus_handle(c).is_focused(w));
                    assert!(s.test_panel.is_none() && s.debugger.is_none() && s.property.is_none());
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.selected.as_ref().unwrap().as_str(), "clean_label");
                    assert_eq!(draft.workflow_bytes(), wire);
                });
                origin
            };
            let cancel = |cx: &mut VisualTestContext| {
                if key_cancel {
                    press(cx, "escape");
                } else {
                    let button = cx.debug_bounds("cancel-insert").unwrap();
                    cx.simulate_click(button.center(), Default::default());
                }
                draw(cx);
            };
            let (prior, offset) = open_find(cx);
            cx.simulate_input("not committed");
            cancel(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .test_panel
                    .as_ref()
                    .expect("Cancel must return to standalone Problems");
                exact_find(p);
                assert!(p.primary.is_rendered(w) && p.primary.is_focused(w));
                assert_ne!(p.primary, prior, "old Problems paint is retired");
                assert_eq!(p.scroll.offset(), offset);
                assert!(s.picker.is_none() && s.debugger.is_none() && s.property.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "review");
                assert!(pin.matches(s));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().history_state(), history);
            });
            studio.update_in(cx, |s, w, c| s.select_test_problem(&prior, 0, w, c));
            studio.read_with(cx, |s, _| exact_find(s.test_panel.as_ref().unwrap()));
            press(cx, "escape");
            draw(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none() && s.debugger.is_none())
            });

            let _ = open_find(cx);
            if key_cancel {
                // Fault injection only: the actual file commands remain
                // unavailable over this authoring form.
                let Ok(OpenedWorkflow::Editable(reopened)) = decode(&wire) else {
                    panic!("same wire");
                };
                studio.update_in(cx, |s, w, c| {
                    let mut draft = Draft::new(reopened);
                    draft.selected = Some(Id::new("clean_label").unwrap());
                    s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                    assert!(!pin.matches(s));
                });
                cancel(cx);
                studio.read_with(cx, |s, _| {
                    let draft = s.document.editable().unwrap();
                    assert!(s.picker.is_none() && s.test_panel.is_none() && s.debugger.is_none());
                    assert_eq!(draft.selected.as_ref().unwrap().as_str(), "clean_label");
                    assert_eq!(draft.workflow_bytes(), wire);
                    assert_eq!(draft.editor().history_state(), history);
                });
            } else {
                cx.simulate_input("approved word");
                press(cx, "enter");
                draw(cx);
                studio.read_with(cx, |s, _| {
                    let draft = s.document.editable().unwrap();
                    assert!(s.picker.is_none() && s.test_panel.is_none() && s.debugger.is_none());
                    assert_eq!(draft.selected.as_ref().unwrap().as_str(), "clean_label");
                    assert_ne!(draft.workflow_bytes(), wire);
                    assert_eq!(draft.editor().undo_depth(), 1);
                });
            }
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn guide_typed_edit_cancel_returns_to_the_exact_diagnostic_and_both_scrolls(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::{
            TextField,
            workflow::{OpenedWorkflow, decode},
        };
        use serde_json::{Value, json};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let mut fixture: Value =
            serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
        let prototype = fixture["body"][0]["else"][0].clone();
        fixture["body"][0]["else"] = Value::Array(
            (0..12)
                .map(|i| {
                    let mut row = prototype.clone();
                    row["id"] = json!(format!("guide_find_{i}"));
                    row
                })
                .collect(),
        );
        let fixture = serde_json::to_vec(&fixture).unwrap();
        let focus_id = Id::new("review").unwrap();
        let target = Id::new("guide_find_11").unwrap();
        for (locale, dark, viewport, keyboard) in [
            (Locale::Vi, true, size(px(352.), px(320.)), true),
            (Locale::En, false, size(px(1280.), px(800.)), false),
        ] {
            let OpenedWorkflow::Editable(workflow) = decode(&fixture).unwrap() else {
                panic!("SETUP: existing typed authoring fixture");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let (wire, history, pin) = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                let mut draft = Draft::new(workflow);
                draft.selected = Some(focus_id.clone());
                s.document = Document::Editable(Box::new(draft));
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    DraftPin::current(s).unwrap(),
                )
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let exact_find = |p: &Panel| {
                assert!(p.review_return.is_none());
                assert_eq!(p.selected, Some(34));
                assert!(matches!(&p.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id == &target));
            };
            let open_field = |cx: &mut VisualTestContext| {
                let action = cx.debug_bounds("test-action").unwrap();
                assert!(action.left() >= px(0.) && action.right() <= viewport.width);
                assert!(action.top() >= px(0.) && action.bottom() <= viewport.height);
                if keyboard {
                    press(cx, "enter");
                } else {
                    cx.simulate_click(action.center(), Modifiers::default());
                }
                draw(cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let picker = s
                        .picker
                        .as_ref()
                        .expect("SETUP: Guide opens actual typed form");
                    assert!(matches!(picker.phase, Phase::Bindings(_)));
                    assert!(picker.phase.focus_handle(c).is_focused(w));
                    assert!(s.test_panel.is_none() && s.property.is_none() && s.debugger.is_none());
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.selected.as_ref(), Some(&target));
                    assert_eq!(draft.workflow_bytes(), wire);
                });
            };
            let cancel = |cx: &mut VisualTestContext| {
                if keyboard {
                    press(cx, "escape");
                } else {
                    let button = cx.debug_bounds("cancel-insert").unwrap();
                    cx.simulate_click(button.center(), Modifiers::default());
                }
                draw(cx);
            };
            draw(cx);
            cx.simulate_keystrokes("ctrl-k");
            draw(cx);
            cx.simulate_input("draft.test");
            draw(cx);
            press(cx, "enter");
            draw(cx);
            press(cx, "end");
            draw(cx);
            press(cx, "up");
            draw(cx);
            let problem_scroll = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                exact_find(p);
                assert!(p.primary.is_focused(w) && p.guide.is_none());
                let offset = p.scroll.offset();
                assert!(offset.y < px(-2.), "SETUP: scrolled Problems list");
                offset
            });
            press(cx, "f1");
            draw(cx);
            press(cx, "end");
            draw(cx);
            let (guide_scroll, old_primary, old_guide) = cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                exact_find(p);
                assert!(p.primary.is_focused(w));
                let g = p.guide.as_ref().expect("SETUP: actual Guide");
                assert!(g.heading.contains(target.as_str()));
                if keyboard {
                    assert!(
                        g.scroll.offset().y < px(-2.),
                        "SETUP: scrolled compact Guide"
                    );
                }
                (g.scroll.offset(), p.primary.clone(), g.visit.clone())
            });
            assert!(cx.debug_bounds("test-help-typed-target").is_some());
            assert!(cx.debug_bounds("test-results").is_none());
            open_field(cx);
            cx.simulate_input("uncommitted text");
            cancel(cx);
            assert!(
                cx.debug_bounds("test-help-body").is_some(),
                "GUIDE_CANCEL_LOST_EXACT_CONTEXT: explicit cancellation must remount the same Guide"
            );
            assert!(cx.debug_bounds("test-help-typed-target").is_some());
            assert!(cx.debug_bounds("test-results").is_none());
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                exact_find(p);
                let g = p.guide.as_ref().unwrap();
                assert_eq!(p.scroll.offset(), problem_scroll);
                assert_eq!(g.scroll.offset(), guide_scroll);
                assert!(p.primary.is_focused(w) && p.primary.is_rendered(w));
                assert_ne!(p.primary, old_primary);
                assert_ne!(g.visit, old_guide);
                assert!(pin.matches(s));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref(), Some(&focus_id));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().history_state(), history);
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            });
            // The existing Guide Back still returns to the same Problems
            // list, without using the Guide's different scroll position.
            let back = cx.debug_bounds("test-back").unwrap();
            cx.simulate_click(back.center(), Modifiers::default());
            draw(cx);
            assert!(cx.debug_bounds("test-help-body").is_none());
            assert!(cx.debug_bounds("test-results").is_some());
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                exact_find(p);
                assert_eq!(p.scroll.offset(), problem_scroll);
            });
            press(cx, "f1");
            draw(cx);
            open_field(cx);
            if keyboard {
                // Supplemental replacement fault injection, not a file
                // command while the active form owns the application.
                let OpenedWorkflow::Editable(same_wire) = decode(&wire).unwrap() else {
                    panic!("SETUP: identical authored source");
                };
                studio.update_in(cx, |s, w, c| {
                    let mut draft = Draft::new(same_wire);
                    draft.selected = Some(target.clone());
                    s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                    assert!(!pin.matches(s));
                    assert_eq!(s.document.editable().unwrap().workflow_bytes(), wire);
                });
                draw(cx);
                cancel(cx);
                studio.read_with(cx, |s, _| {
                    assert!(s.picker.is_none() && s.test_panel.is_none());
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.workflow_bytes(), wire);
                    assert_eq!(draft.selected.as_ref(), Some(&target));
                    assert!(!draft.is_dirty() && !draft.editor().can_undo());
                });
            } else {
                cx.simulate_input("committed pattern");
                press(cx, "enter");
                draw(cx);
                studio.read_with(cx, |s, _| {
                    assert!(s.picker.is_none() && s.test_panel.is_none());
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.selected.as_ref(), Some(&target));
                    assert_ne!(draft.workflow_bytes(), wire);
                    assert_eq!(draft.editor().undo_depth(), 1);
                    assert!(draft.is_dirty());
                });
            }
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn review_finding_outside_results_explains_real_refusal_and_can_be_recovered(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("existing typed Problems fixture");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(if compact {
                size(px(640.), px(430.))
            } else {
                size(px(1320.), px(820.))
            });
            studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(compact, c);
                w.focus(&s.focus, c);
                w.activate_window();
                c.notify();
            });
            cx.simulate_accessibility_activation();
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let click = |cx: &mut VisualTestContext, selector: &'static str| {
                let bounds = cx.debug_bounds(selector).expect("live exact control");
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
                cx.simulate_click(bounds.center(), Modifiers::default());
                draw(cx);
            };
            draw(cx);
            press(cx, "ctrl-k");
            draw(cx);
            cx.simulate_input("view.debugger");
            draw(cx);
            press(cx, "enter");
            draw(cx);
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            };
            let before = studio.read_with(cx, snapshot);
            click(cx, "debugger-search");
            cx.simulate_input("review");
            draw(cx);
            click(cx, "debugger-check");
            assert!(cx.debug_bounds("test-review-finding").is_none());
            let status = cx
                .debug_bounds("test-review-finding-unavailable")
                .expect("REVIEW_FILTER_REFUSAL_STATUS_MISSING");
            let list = cx.debug_bounds("test-results").unwrap();
            assert!(status.bottom() <= list.top() && list.size.height > px(0.));
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                assert!(p.review_return.is_some());
                assert!(matches!(&p.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, _) if id.as_str() == "clean_label"));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let lead = if compact {
                    "Không thể xem bước này"
                } else {
                    "This step is not available"
                };
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Status"
                        && node["aria"]["label"]
                            .as_str()
                            .is_some_and(|label| label.starts_with(lead))
                }));
            });
            click(cx, "test-back");
            assert!(cx.debug_bounds("debugger-review").is_some());
            click(cx, "debugger-search");
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("clean_label");
            draw(cx);
            click(cx, "debugger-check");
            assert!(cx.debug_bounds("test-review-finding-unavailable").is_none());
            click(cx, "test-review-finding");
            assert!(cx.debug_bounds("debugger-location").is_some());
            studio.read_with(cx, |s, c| {
                assert_eq!(snapshot(s, c), before);
                assert!(
                    s.property.is_none() && s.picker.is_none() && s.live_presentation.is_none()
                );
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn selected_finding_can_return_to_the_same_problems_visit_with_fresh_focus(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("existing effect-free typed Problems fixture")
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_accessibility_activation();
            cx.simulate_resize(if compact {
                size(px(352.), px(320.))
            } else {
                size(px(1320.), px(820.))
            });
            let draft_snapshot = |s: &Studio, _: &App| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                    draft.debugger_marks.clone(),
                )
            };
            studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(compact, c);
                w.focus(&s.focus, c);
                c.notify();
            });
            let before_review = studio.read_with(cx, draft_snapshot);
            let repaint = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let click = |cx: &mut VisualTestContext, name: &'static str| {
                let bounds = cx.debug_bounds(name).expect("mounted exact control");
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
                cx.simulate_click(bounds.center(), Modifiers::default());
                repaint(cx);
            };
            repaint(cx);
            press(cx, "ctrl-k");
            repaint(cx);
            cx.simulate_input("view.debugger");
            repaint(cx);
            press(cx, "enter");
            repaint(cx);
            click(cx, "debugger-search");
            cx.simulate_input("clean_label");
            repaint(cx);
            // Opening the stock Review initializes its transient mark revision
            // on the same Draft. Assert that initialization independently, then
            // hold the full post-open snapshot exact through both return routes.
            let before = studio.read_with(cx, draft_snapshot);
            let revision = studio.read_with(cx, |s, _| {
                s.document.editable().unwrap().document().revision()
            });
            assert_eq!(
                (&before.0, &before.1, &before.2),
                (&before_review.0, &before_review.1, &before_review.2)
            );
            assert_eq!(before_review.3.0, None);
            assert_eq!(before.3.0, Some(revision));
            assert_eq!(before.3.1, before_review.3.1);
            click(cx, "debugger-check");
            press(cx, "down");
            repaint(cx);
            let (primary, old_back, old_scroll) = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.selected, Some(1));
                assert!(matches!(
                    p.selected_problem().unwrap().problem,
                    Problem::BlankInput(_, lensweft_editor::TextField::Find)
                ));
                (
                    p.primary.clone(),
                    p.review_back_paint().unwrap(),
                    p.scroll.offset(),
                )
            });

            let old_action = cx.debug_bounds("test-action").unwrap();
            if compact {
                // Retain a physical press on old Edit field across both
                // keyboard switches; its MouseUp cannot repair the new visit.
                cx.simulate_mouse_down(
                    old_action.center(),
                    MouseButton::Left,
                    Modifiers::default(),
                );
                press(cx, "shift-tab");
                press(cx, "enter");
                repaint(cx);
            } else {
                click(cx, "test-review-finding");
            }
            assert!(cx.debug_bounds("test-results").is_none());
            let detail = cx.debug_bounds("debugger-location").unwrap();
            let back = cx.debug_bounds("debugger-location-problems-back").unwrap();
            assert!(detail.contains(&back.center()));
            cx.update(|w, c| {
                let expected = studio
                    .read(c)
                    .locale
                    .label(Msg::Source("Back to Problems", "Quay lại vấn đề"));
                let json: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(
                    json["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == expected)
                );
            });
            if compact {
                assert!(back.right() <= px(352.) && back.bottom() <= px(320.));
                press(cx, "shift-tab");
                let enter = gpui::Keystroke::parse("enter").unwrap();
                for is_held in [false, true] {
                    cx.simulate_event(KeyDownEvent {
                        keystroke: enter.clone(),
                        is_held,
                        prefer_character_input: false,
                    });
                    assert!(
                        studio.read_with(cx, |s, _| s.test_panel.is_none() && s.property.is_none())
                    );
                }
                cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
                repaint(cx);
                let new_action = cx.debug_bounds("test-action").unwrap();
                assert_eq!(new_action, old_action);
                cx.simulate_mouse_up(new_action.center(), MouseButton::Left, Modifiers::default());
                repaint(cx);
            } else {
                click(cx, "debugger-location-problems-back");
            }
            assert!(cx.debug_bounds("debugger-location").is_none());
            assert!(cx.debug_bounds("test-results").is_some());
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.selected, Some(1));
                assert_eq!(p.scroll.offset(), old_scroll);
                assert!(p.primary.is_focused(w) && p.primary.is_rendered(w));
                assert_ne!(p.primary, primary);
                assert!(!s.review_back_is_current(&old_back, w));
                assert!(s.property.is_none() && s.picker.is_none() && s.debugger.is_none());
            });
            assert_eq!(studio.read_with(cx, draft_snapshot), before);

            // Review a different genuine diagnostic, then use the original
            // Back to Review rather than restoring the suspended Problems.
            press(cx, "down");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.selected, Some(2));
                assert!(matches!(
                    p.selected_problem().unwrap().problem,
                    Problem::Unsupported(_, "text.replace")
                ));
            });
            click(cx, "test-review-finding");
            click(cx, "debugger-location-back");
            assert!(cx.debug_bounds("test-results").is_none());
            assert!(cx.debug_bounds("debugger-review").is_some());
            assert_eq!(studio.read_with(cx, draft_snapshot), before);
            assert!(!cx.has_pending_prompt());
        }
    }
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn blocked_problems_named_category_restores_its_exact_diagnostic_after_browsing_all(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(bind_keys);
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let mut source: Value =
                serde_json::from_str(include_str!("../samples/repair-text.lwflow")).unwrap();
            let mut second = source["body"][0]["else"][0].clone();
            second["id"] = json!("second_label");
            second["outputs"]["text"] = json!("clean");
            source["body"][0]["else"]
                .as_array_mut()
                .unwrap()
                .push(second);
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&source).unwrap()).unwrap()
            else {
                panic!("existing typed repair shape with two exact authored steps")
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_accessibility_activation();
            cx.simulate_resize(if compact {
                size(px(352.), px(320.))
            } else {
                size(px(1320.), px(820.))
            });
            let before = studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(compact, c);
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            });
            let repaint = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let click = |cx: &mut VisualTestContext, selector: &'static str| {
                let bounds = cx
                    .debug_bounds(selector)
                    .expect("actual mounted group or row");
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
                cx.simulate_click(bounds.center(), Modifiers::default());
                repaint(cx);
            };
            repaint(cx);
            press(cx, "f5");
            repaint(cx);
            if compact {
                press(cx, "shift-tab");
                press(cx, "left");
                press(cx, "enter");
                repaint(cx);
            } else {
                click(cx, "test-group-1");
            }
            press(cx, "end");
            repaint(cx);
            let held = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.group, ProblemGroup::Setup);
                assert_eq!(p.selected, Some(4));
                assert_eq!(p.target(locale).unwrap().as_str(), "second_label");
                p.group_paint(ProblemGroup::All, s).unwrap()
            });
            click(cx, "test-group-0");
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.group, ProblemGroup::All);
                assert_eq!(p.selected, Some(4));
            });
            press(cx, "home");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                assert_eq!(s.test_panel.as_ref().unwrap().selected, Some(0))
            });
            click(cx, "test-group-1");
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                assert!(!s.group_current(&held, w, c));
                assert_eq!(p.group, ProblemGroup::Setup);
                assert_eq!(
                    p.selected,
                    Some(4),
                    "PROBLEMS_CATEGORY_DID_NOT_RESTORE_ITS_OWN_DIAGNOSTIC"
                );
                assert_eq!(p.target(locale).unwrap().as_str(), "second_label");
                assert!(p.group_focus[1].is_focused(w));
                let mut row = p
                    .scroll
                    .bounds_for_item(p.problem_position(4).unwrap())
                    .unwrap();
                row.origin += p.scroll.offset();
                assert!(row.intersects(&p.scroll.bounds()));
            });
            press(cx, "f1");
            repaint(cx);
            assert!(cx.debug_bounds("test-help-body").is_some());
            press(cx, "escape");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.group, ProblemGroup::Setup);
                assert_eq!(p.selected, Some(4));
                assert!(s.property.is_none() && s.picker.is_none());
            });
            press(cx, "escape");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    before
                );
                assert!(s.test_panel.is_none());
            });
        }
    }
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn blocked_problems_group_filters_navigate_sparse_exact_diagnostics(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(bind_keys);
        for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
            let mut source: Value =
                serde_json::from_str(include_str!("../samples/repair-text.lwflow")).unwrap();
            let mut second = source["body"][0]["else"][0].clone();
            second["id"] = json!("second_label");
            second["outputs"]["text"] = json!("clean");
            source["body"][0]["else"]
                .as_array_mut()
                .unwrap()
                .push(second);
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&source).unwrap()).unwrap()
            else {
                panic!("existing typed repair shape with two exact authored steps")
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_accessibility_activation();
            cx.simulate_resize(if compact {
                size(px(352.), px(320.))
            } else {
                size(px(1320.), px(820.))
            });
            let before = studio.update_in(cx, |s, w, c| {
                s.document = Document::Editable(Box::new(Draft::new(workflow)));
                s.locale = locale;
                s.apply_theme(compact, c);
                w.focus(&s.focus, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            });
            let repaint = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let click = |cx: &mut VisualTestContext, selector: &'static str| {
                let bounds = cx
                    .debug_bounds(selector)
                    .expect("actual mounted group or row");
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
                cx.simulate_click(bounds.center(), Modifiers::default());
                repaint(cx);
            };
            repaint(cx);
            press(cx, "f5");
            repaint(cx);
            let held = studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert!(matches!(p.state, State::Blocked(_)));
                assert_eq!(p.group_counts(), [6, 4, 2, 0]);
                p.group_paint(ProblemGroup::Support, s).unwrap()
            });

            let rail = cx.debug_bounds("test-groups").unwrap();
            let support = cx.debug_bounds("test-group-2").unwrap();
            let list = cx.debug_bounds("test-results").unwrap();
            let footer = cx.debug_bounds("test-action").unwrap();
            assert!(rail.contains(&support.center()));
            assert!(rail.bottom() <= list.top() && list.bottom() <= footer.top());
            assert!(list.size.height > px(0.) && cx.debug_bounds("test-group-3").is_none());
            if compact {
                assert!(support.right() <= px(352.) && footer.bottom() <= px(320.));
                press(cx, "shift-tab"); // Primary wraps to the last actual group.
                press(cx, "left");
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let p = s
                        .test_panel
                        .as_ref()
                        .expect("Left from chip cannot open controlling If");
                    assert!(p.group_focus[1].is_focused(w));
                    assert_eq!(p.group, ProblemGroup::All);
                    assert_eq!(p.selected, Some(0));
                    assert!(s.property.is_none());
                });
                press(cx, "right");
                let key = gpui::Keystroke::parse("enter").unwrap();
                for is_held in [false, true] {
                    cx.simulate_event(KeyDownEvent {
                        keystroke: key.clone(),
                        is_held,
                        prefer_character_input: false,
                    });
                    studio.read_with(cx, |s, _| {
                        assert_eq!(s.test_panel.as_ref().unwrap().group, ProblemGroup::All)
                    });
                }
                cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
                repaint(cx);
            } else {
                click(cx, "test-group-2");
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.group, ProblemGroup::Support);
                assert_eq!(p.selected, Some(2));
                assert!(p.problem_indices().eq([2, 5]));
                assert!(p.group_focus[2].is_focused(w));
                assert!(!s.group_current(&held, w, c));
                let expected = format!("{} · 2", locale.label(ProblemGroup::Support.short()));
                let json: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(
                    json["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|node| node["aria"]["role"] == "Button"
                            && node["aria"]["label"] == expected)
                );
            });
            assert!(
                cx.debug_bounds("test-row-1").is_none() && cx.debug_bounds("test-row-2").is_some()
            );
            press(cx, "pagedown");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.selected, Some(5));
                assert_eq!(p.target(locale).unwrap().as_str(), "second_label");
            });
            press(cx, "f1");
            repaint(cx);
            assert!(cx.debug_bounds("test-groups").is_none());
            assert!(cx.debug_bounds("test-help-typed-target").is_none());
            press(cx, "escape");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.group, ProblemGroup::Support);
                assert_eq!(p.selected, Some(5));
            });
            click(cx, "test-group-1");
            click(cx, "test-group-2");
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.selected, Some(5), "reopen the last Support diagnostic");
                assert_eq!(p.target(locale).unwrap().as_str(), "second_label");
            });
            press(cx, "home");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                assert_eq!(s.test_panel.as_ref().unwrap().selected, Some(2))
            });

            click(cx, "test-group-1");
            studio.update_in(cx, |s, w, c| {
                // Retained callback deliberately injected, independent of user navigation.
                s.choose_problem_group(&held, w, c);
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.group, ProblemGroup::Setup);
                assert!(p.problem_indices().eq([0, 1, 3, 4]));
                assert_eq!(p.selected, Some(0));
            });
            press(cx, "end");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.selected, Some(4));
                assert!(matches!(
                    p.selected_problem().unwrap().problem,
                    Problem::BlankInput(..)
                ));
                assert_eq!(p.target(locale).unwrap().as_str(), "second_label");
            });
            click(cx, "test-group-0");
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.group, ProblemGroup::All);
                assert_eq!(p.selected, Some(4)); // still visible: no substitute target
                assert!(
                    s.property.is_none() && s.picker.is_none() && s.live_presentation.is_none()
                );
            });
            press(cx, "escape");
            repaint(cx);
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    before
                );
                assert!(s.test_panel.is_none() && s.property.is_none() && s.picker.is_none());
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn typed_recheck_keeps_visible_setup_filter_and_the_next_exact_step(cx: &mut TestAppContext) {
        typed_recheck_setup_filter_journey(cx, false);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn standalone_problems_guide_can_apply_and_explicitly_recheck(cx: &mut TestAppContext) {
        typed_recheck_setup_filter_journey(cx, true);
    }

    #[cfg(debug_assertions)]
    fn typed_recheck_setup_filter_journey(cx: &mut TestAppContext, guide: bool) {
        use lensweft_editor::{
            TextField,
            workflow::{OpenedWorkflow, decode},
        };
        use serde_json::{Value, json};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
            let mut fixture: Value =
                serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
            let branch = fixture["body"][0]["else"].as_array_mut().unwrap();
            branch[0]["inputs"]["text"]["value"]["value"] = json!("example");
            let mut next = branch[0].clone();
            next["id"] = json!("second_label");
            branch.push(next);
            branch.insert(0, json!({
                "id": "earlier_blank_log", "kind": "action", "action": "system.log", "version": 1,
                "inputs": {"message": {"kind": "literal", "value": {"type": "Text", "value": ""}}},
                "outputs": {}
            }));
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("exact two-step typed fixture");
            };
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(width), px(height)));
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("review").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            let draw = |test: &mut VisualTestContext| {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            draw(test);
            test.simulate_keystrokes("ctrl-k");
            draw(test);
            test.simulate_input("draft.test");
            draw(test);
            press(test, "enter");
            draw(test);
            let setup = test
                .debug_bounds("test-group-1")
                .expect("actual Setup filter");
            test.simulate_click(setup.center(), Default::default());
            draw(test);
            press(test, "down");
            draw(test);
            test.update(|w, c| {
                let panel = studio.read(c).test_panel.as_ref().unwrap();
                assert!(panel.primary.is_focused(w) && panel.group == ProblemGroup::Setup);
                let State::Blocked(problems) = &panel.state else { panic!("expected defects"); };
                assert!(matches!(&problems[0].problem, Problem::Blank(id) if id.as_str() == "earlier_blank_log"));
                assert!(matches!(&panel.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "clean_label"));
                let next = problems.iter().find(|d| matches!(&d.problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "second_label"))
                    .unwrap_or_else(|| panic!("exact second typed issue absent: {problems:?}"));
                assert_eq!(problems[1].location, next.location);
            });
            if guide {
                press(test, "f1");
                draw(test);
                assert!(test.debug_bounds("test-help-body").is_some());
                test.update(|w, c| {
                    let p = studio.read(c).test_panel.as_ref().unwrap();
                    assert!(p.guide.is_some() && p.primary.is_focused(w));
                    assert!(p.review_return.is_none());
                });
            }
            press(test, "enter");
            draw(test);
            test.simulate_input("example");
            press(test, "enter");
            draw(test);
            let after = studio.read_with(test, |s, _| {
                assert!(s.test_panel.is_none() && s.debugger.is_none() && s.picker.is_none());
                let d = s.document.editable().unwrap();
                assert_eq!(d.editor().undo_depth(), 1);
                d.workflow_bytes()
            });
            let recheck = test
                .debug_bounds("recheck-after-typed-repair")
                .expect("STANDALONE_GUIDE_REPAIR_MISSING_RECHECK");
            assert!(recheck.left() >= px(0.) && recheck.right() <= px(width));
            test.simulate_click(recheck.center(), Default::default());
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let panel = s.test_panel.as_ref().expect("explicit fresh validation");
                assert_eq!(
                    panel.group,
                    ProblemGroup::Setup,
                    "TYPED_RECHECK_LOST_SETUP_FILTER"
                );
                assert!(panel.primary.is_focused(w) && s.picker.is_none() && s.debugger.is_none());
                assert!(
                    matches!(&panel.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "second_label"),
                    "TYPED_RECHECK_LOST_NEXT_STEP"
                );
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), after);
            });
            press(test, "enter");
            draw(test);
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref().unwrap().as_str(), "second_label");
                assert!(matches!(
                    s.picker.as_ref().unwrap().phase,
                    Phase::Bindings(_)
                ));
                assert_eq!(d.workflow_bytes(), after);
                assert_eq!(d.editor().undo_depth(), 1);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn typed_recheck_continues_to_the_next_exact_step_in_the_same_branch(cx: &mut TestAppContext) {
        use lensweft_editor::{
            TextField,
            workflow::{OpenedWorkflow, decode},
        };
        use serde_json::{Value, json};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
            let mut fixture: Value =
                serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
            let branch = fixture["body"][0]["else"].as_array_mut().unwrap();
            branch[0]["inputs"]["text"]["value"]["value"] = json!("example");
            let mut next = branch[0].clone();
            next["id"] = json!("second_label");
            branch.push(next);
            branch.insert(0, json!({
                "id": "earlier_blank_log", "kind": "action", "action": "system.log", "version": 1,
                "inputs": {"message": {"kind": "literal", "value": {"type": "Text", "value": ""}}},
                "outputs": {}
            }));
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("exact two-step typed fixture");
            };
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(width), px(height)));
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("review").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            let draw = |test: &mut VisualTestContext| {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            draw(test);
            test.simulate_keystrokes("ctrl-k");
            draw(test);
            test.simulate_input("draft.test");
            draw(test);
            press(test, "enter");
            draw(test);
            press(test, "down");
            draw(test);
            test.update(|w, c| {
                let panel = studio.read(c).test_panel.as_ref().unwrap();
                assert!(panel.primary.is_focused(w));
                let State::Blocked(problems) = &panel.state else { panic!("expected defects"); };
                assert!(matches!(&problems[0].problem, Problem::Blank(id) if id.as_str() == "earlier_blank_log"));
                assert!(matches!(&panel.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "clean_label"));
                let next = problems.iter().find(|d| matches!(&d.problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "second_label"))
                    .unwrap_or_else(|| panic!("exact second typed issue absent: {problems:?}"));
                assert_eq!(problems[1].location, next.location);
            });
            press(test, "enter");
            draw(test);
            test.simulate_input("example");
            press(test, "enter");
            draw(test);
            let after = studio.read_with(test, |s, _| {
                assert!(s.test_panel.is_none() && s.debugger.is_none() && s.picker.is_none());
                let d = s.document.editable().unwrap();
                assert_eq!(d.editor().undo_depth(), 1);
                d.workflow_bytes()
            });
            let recheck = test.debug_bounds("recheck-after-typed-repair").unwrap();
            assert!(recheck.left() >= px(0.) && recheck.right() <= px(width));
            test.simulate_click(recheck.center(), Default::default());
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let panel = s.test_panel.as_ref().expect("explicit fresh validation");
                assert!(panel.primary.is_focused(w) && s.picker.is_none() && s.debugger.is_none());
                assert!(
                    matches!(&panel.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "second_label"),
                    "TYPED_RECHECK_LOST_NEXT_STEP"
                );
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), after);
            });
            press(test, "enter");
            draw(test);
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref().unwrap().as_str(), "second_label");
                assert!(matches!(
                    s.picker.as_ref().unwrap().phase,
                    Phase::Bindings(_)
                ));
                assert_eq!(d.workflow_bytes(), after);
                assert_eq!(d.editor().undo_depth(), 1);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn standalone_typed_apply_explicitly_rechecks_the_exact_surviving_field(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::{
            TextField,
            workflow::{OpenedWorkflow, decode},
        };
        use serde_json::{Value, json};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, dark, viewport, retire) in [
            (Locale::Vi, true, size(px(352.), px(320.)), false),
            (Locale::En, false, size(px(1320.), px(820.)), false),
            (Locale::En, false, size(px(1320.), px(820.)), true),
        ] {
            let mut fixture: Value =
                serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
            fixture["body"][0]["else"].as_array_mut().unwrap().insert(
                0,
                json!({
                    "id": "earlier_blank_log", "kind": "action", "action": "system.log", "version": 1,
                    "inputs": {"message": {"kind": "literal", "value": {"type": "Text", "value": ""}}},
                    "outputs": {}
                }),
            );
            let bytes = serde_json::to_vec(&fixture).unwrap();
            let OpenedWorkflow::Editable(workflow) = decode(&bytes).unwrap() else {
                panic!("existing typed authoring fixture with an earlier independent error");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let (before, before_pin) = studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("review").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
                (
                    s.document.editable().unwrap().workflow_bytes(),
                    DraftPin::current(s).unwrap(),
                )
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            draw(cx);
            cx.simulate_keystrokes("ctrl-k");
            draw(cx);
            cx.simulate_input("draft.test");
            draw(cx);
            press(cx, "enter");
            draw(cx);
            press(cx, "down");
            draw(cx);
            let previous_panel = cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.test_panel.as_ref().expect("standalone Problems");
                assert!(panel.review_return.is_none() && panel.guide.is_none());
                assert!(panel.primary.is_rendered(w) && panel.primary.is_focused(w));
                assert_eq!(panel.selected, Some(1));
                let State::Blocked(problems) = &panel.state else {
                    panic!("standalone draft is invalid before repair");
                };
                assert!(matches!(&problems[0].problem,
                    Problem::Blank(id) if id.as_str() == "earlier_blank_log"));
                assert!(matches!(&problems[1].problem,
                    Problem::BlankInput(id, field) if id.as_str() == "clean_label" && field.key() == "text"));
                assert!(matches!(&problems[2].problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "clean_label"));
                assert_eq!(problems[1].location, problems[2].location);
                assert!(before_pin.matches(s));
                panel.primary.clone()
            });
            press(cx, "enter");
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().expect("real single-field repair form");
                assert!(matches!(picker.phase, Phase::Bindings(_)));
                assert!(picker.phase.focus_handle(c).is_focused(w));
                assert!(s.test_panel.is_none() && s.debugger.is_none() && s.property.is_none());
                assert!(before_pin.matches(s));
            });
            cx.simulate_input("authored source");
            press(cx, "enter");
            draw(cx);
            let (after, history, after_pin) = studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(s.picker.is_none() && s.property.is_none());
                assert!(
                    s.test_panel.is_none() && s.debugger.is_none(),
                    "Apply is not a recheck"
                );
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "clean_label");
                assert!(!before_pin.matches(s));
                let wire = draft.workflow_bytes();
                assert_ne!(wire, before);
                let authored: Value = serde_json::from_slice(&wire).unwrap();
                let inputs = &authored["body"][0]["else"][1]["inputs"];
                assert_eq!(inputs["text"]["value"]["value"], "authored source");
                assert_eq!(inputs["from"]["value"]["value"], "");
                assert_eq!(draft.editor().undo_depth(), 1);
                (
                    wire,
                    draft.editor().history_state(),
                    DraftPin::current(s).unwrap(),
                )
            });
            let action = cx
                .debug_bounds("recheck-after-typed-repair")
                .expect("standalone typed repair offers explicit Check again");
            assert!(action.left() >= px(0.) && action.right() <= viewport.width);
            assert!(action.top() >= px(0.) && action.bottom() <= viewport.height);
            if retire {
                cx.simulate_mouse_down(
                    action.center(),
                    gpui::MouseButton::Left,
                    Default::default(),
                );
                let OpenedWorkflow::Editable(workflow) = decode(&after).unwrap() else {
                    panic!("exact authored bytes reopen");
                };
                studio.update_in(cx, |s, w, c| {
                    let mut draft = Draft::new(workflow);
                    draft.selected = Some(Id::new("clean_label").unwrap());
                    s.replace_document(Document::Editable(Box::new(draft)), "same bytes", w, c);
                    assert!(!after_pin.matches(s));
                });
                draw(cx);
                assert!(cx.debug_bounds("recheck-after-typed-repair").is_none());
                cx.simulate_mouse_up(action.center(), gpui::MouseButton::Left, Default::default());
                draw(cx);
                studio.read_with(cx, |s, _| {
                    let draft = s.document.editable().unwrap();
                    assert!(s.test_panel.is_none() && s.debugger.is_none());
                    assert_eq!(draft.workflow_bytes(), after);
                    assert!(!draft.editor().can_undo());
                });
                continue;
            }

            cx.simulate_click(action.center(), Default::default());
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let panel = s.test_panel.as_ref().expect("user opened canonical draft validation");
                let State::Blocked(problems) = &panel.state else {
                    panic!("explicit recheck must not run or erase outstanding errors");
                };
                assert!(
                    panel.review_return.is_none() && panel.guide.is_none() && s.debugger.is_none()
                );
                assert!(panel.primary.is_rendered(w) && panel.primary.is_focused(w));
                assert_ne!(panel.primary, previous_panel, "not the old Problems visit");
                assert!(after_pin.matches(s));
                assert!(matches!(&problems[0].problem,
                    Problem::Blank(id) if id.as_str() == "earlier_blank_log"));
                assert_eq!(panel.selected, Some(1), "not the first unrelated diagnostic");
                assert!(matches!(&panel.selected_problem().unwrap().problem,
                    Problem::BlankInput(id, TextField::Find) if id.as_str() == "clean_label"));
                assert!(!problems.iter().any(|p| matches!(&p.problem,
                    Problem::BlankInput(id, field) if id.as_str() == "clean_label" && field.key() == "text")));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), after);
                assert_eq!(draft.editor().history_state(), history);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn repaired_standalone_log_can_explicitly_check_next_existing_log(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|a| {
            bind_keys(a);
            crate::input::bind_keys(a);
        });
        for (locale, dark, viewport) in [
            (Locale::Vi, true, size(px(352.), px(320.))),
            (Locale::En, false, size(px(1320.), px(820.))),
        ] {
            let mut fixture: Value =
                serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
            let blank = |id: &str| {
                json!({
                    "id": id, "kind":"action", "action":"system.log", "version":1,
                    "inputs":{"message":{"kind":"literal", "value":{"type":"Text","value":""}}},
                    "outputs":{}
                })
            };
            fixture["body"][0]["else"] =
                json!([blank("first_log"), blank("fixed_log"), blank("next_log")]);
            let bytes = serde_json::to_vec(&fixture).unwrap();
            let OpenedWorkflow::Editable(workflow) = decode(&bytes).unwrap() else {
                panic!("existing authored Log fixture");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("review").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            draw(cx);
            cx.simulate_keystrokes("ctrl-k");
            draw(cx);
            cx.simulate_input("draft.test");
            draw(cx);
            press(cx, "enter");
            draw(cx);
            press(cx, "down");
            draw(cx);
            studio.read_with(cx, |s, _| {
                let p = s.test_panel.as_ref().unwrap();
                assert_eq!(p.rows(), 3);
                assert_eq!(p.selected, Some(1));
                assert!(p.review_return.is_none());
                assert!(matches!(&p.selected_problem().unwrap().problem,
                    Problem::Blank(id) if id.as_str()=="fixed_log"));
            });
            press(cx, "enter");
            draw(cx);
            cx.simulate_input("authored repair");
            press(cx, "enter");
            draw(cx);

            let (wire, history, pin) = studio.read_with(cx, |s, _| {
                assert!(
                    s.test_panel.is_none(),
                    "repair must not implicitly check or start"
                );
                assert!(s.property.is_none() && s.debugger.is_none());
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref().unwrap().as_str(), "fixed_log");
                assert_eq!(d.message_target().unwrap().1, "authored repair");
                assert_eq!(d.editor().undo_depth(), 1);
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    DraftPin::current(s).unwrap(),
                )
            });
            let action = cx
                .debug_bounds("recheck-after-log-repair")
                .expect("current standalone Log repair offers explicit Check again");
            assert!(action.left() >= px(0.) && action.right() <= viewport.width);
            assert!(action.top() >= px(0.) && action.bottom() <= viewport.height);
            // The notice takes its height from the Canvas, which must not
            // grow over the bar instead.
            let header = cx.debug_bounds("studio-document-titlebar").unwrap();
            let canvas = cx.debug_bounds("designer-scroll").unwrap();
            assert!(
                canvas.top() >= header.bottom(),
                "{canvas:?} over {header:?}"
            );
            cx.simulate_click(action.center(), Default::default());
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .test_panel
                    .as_ref()
                    .expect("explicit canonical draft validation");
                assert!(matches!(p.state, State::Blocked(_)));
                assert!(p.review_return.is_none() && p.primary.is_focused(w));
                assert_eq!(p.rows(), 2);
                assert_eq!(
                    p.selected,
                    Some(1),
                    "prefer the next remaining Log, not the first"
                );
                assert!(matches!(&p.selected_problem().unwrap().problem,
                    Problem::Blank(id) if id.as_str()=="next_log"));
                let draft = s.document.editable().unwrap();
                assert!(pin.matches(s));
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().history_state(), history);
            });
            // Repair the next actual problem and leave the new Check again
            // offer unconsumed. Same-byte replacement must not inherit it.
            press(cx, "enter");
            draw(cx);
            cx.simulate_input("second authored repair");
            press(cx, "enter");
            draw(cx);
            let old = cx.debug_bounds("recheck-after-log-repair").unwrap();
            let (second_wire, second_pin) = studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(s.test_panel.is_none() && s.property.is_none());
                assert_eq!(draft.editor().undo_depth(), 2);
                (draft.workflow_bytes(), DraftPin::current(s).unwrap())
            });
            cx.simulate_event(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: old.center(),
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            });
            let OpenedWorkflow::Editable(reopened) = decode(&second_wire).unwrap() else {
                panic!("the exact repaired draft bytes reopen");
            };
            studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(reopened);
                draft.selected = Some(Id::new("next_log").unwrap());
                s.replace_document(Document::Editable(Box::new(draft)), "same bytes", w, c);
                assert!(!second_pin.matches(s));
            });
            draw(cx);
            assert!(cx.debug_bounds("recheck-after-log-repair").is_none());
            // A release in the old control's place cannot start a fresh check.
            cx.simulate_event(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: old.center(),
                modifiers: Default::default(),
                click_count: 1,
            });
            draw(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.test_panel.is_none() && s.debugger.is_none());
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), second_wire);
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn standalone_log_cancel_restores_the_same_blank_diagnostic(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, dark, viewport, keyboard) in [
            (Locale::Vi, true, size(px(352.), px(320.)), true),
            (Locale::En, false, size(px(1320.), px(820.)), false),
        ] {
            let mut fixture: Value =
                serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
            let blank = |id: &str| {
                json!({
                    "id": id, "kind": "action", "action": "system.log", "version": 1,
                    "inputs": {"message": {"kind": "literal", "value": {"type": "Text", "value": ""}}},
                    "outputs": {}
                })
            };
            fixture["body"][0]["else"] = json!([blank("other_log"), blank("target_log")]);
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
            else {
                panic!("two existing authored Log actions");
            };
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let (before, history, pin) = studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("review").unwrap());
                s.document = Document::Editable(Box::new(draft));
                s.locale = locale;
                s.apply_theme(dark, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    DraftPin::current(s).unwrap(),
                )
            });
            let draw = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let target_problem = |p: &Panel| {
                assert_eq!(p.rows(), 2);
                assert_eq!(p.selected, Some(1));
                assert!(p.review_return.is_none() && p.guide.is_none());
                assert!(matches!(&p.selected_problem().unwrap().problem,
                    Problem::Blank(id) if id.as_str() == "target_log"));
            };
            let edit_second = |cx: &mut VisualTestContext| {
                draw(cx);
                cx.simulate_keystrokes("ctrl-k");
                draw(cx);
                cx.simulate_input("draft.test");
                draw(cx);
                press(cx, "enter");
                draw(cx);
                press(cx, "down");
                draw(cx);
                let old = cx.update(|w, c| {
                    let p = studio.read(c).test_panel.as_ref().unwrap();
                    target_problem(p);
                    assert!(p.primary.is_rendered(w) && p.primary.is_focused(w));
                    (p.primary.clone(), p.scroll.offset())
                });
                press(cx, "enter");
                draw(cx);
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let edit = s.property.as_ref().expect("real Log Message editor");
                    assert!(edit.json.is_none() && edit.input.focus_handle(c).is_focused(w));
                    assert!(s.picker.is_none() && s.debugger.is_none() && s.test_panel.is_none());
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.selected.as_ref().unwrap().as_str(), "target_log");
                    assert_eq!(draft.workflow_bytes(), before);
                });
                old
            };
            let (old_primary, offset) = edit_second(cx);
            cx.simulate_input("staged and cancelled");
            if keyboard {
                press(cx, "escape");
            } else {
                let cancel = cx.debug_bounds("cancel-message").unwrap();
                cx.simulate_click(cancel.center(), Default::default());
            }
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let p = s
                    .test_panel
                    .as_ref()
                    .expect("Cancel must restore the standalone blank Log diagnostic");
                target_problem(p);
                assert!(p.primary.is_rendered(w) && p.primary.is_focused(w));
                assert_ne!(p.primary, old_primary);
                assert_eq!(p.scroll.offset(), offset);
                assert!(s.property.is_none() && s.picker.is_none() && s.debugger.is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "review");
                assert!(pin.matches(s));
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().history_state(), history);
            });
            studio.update_in(cx, |s, w, c| s.select_test_problem(&old_primary, 0, w, c));
            studio.read_with(cx, |s, _| target_problem(s.test_panel.as_ref().unwrap()));
            press(cx, "escape");
            draw(cx);
            assert!(studio.read_with(cx, |s, _| s.test_panel.is_none() && s.debugger.is_none()));

            let _ = edit_second(cx);
            cx.simulate_input("second Log only");
            if keyboard {
                let OpenedWorkflow::Editable(reopened) = decode(&before).unwrap() else {
                    panic!("same authored workflow");
                };
                // Direct same-byte instance fault injection. The public file
                // commands over the active literal editor remain unchanged.
                studio.update_in(cx, |s, w, c| {
                    let mut draft = Draft::new(reopened);
                    draft.selected = Some(Id::new("target_log").unwrap());
                    s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                    assert!(!pin.matches(s) && s.property.is_some());
                    s.finish_message(true, w, c);
                });
                draw(cx);
                studio.read_with(cx, |s, _| {
                    let draft = s.document.editable().unwrap();
                    assert!(s.property.is_none() && s.test_panel.is_none() && s.debugger.is_none());
                    assert_eq!(draft.selected.as_ref().unwrap().as_str(), "target_log");
                    assert_eq!(draft.workflow_bytes(), before);
                    assert_eq!(draft.editor().history_state(), history);
                });
            } else {
                press(cx, "enter");
                draw(cx);
                studio.read_with(cx, |s, _| {
                    let draft = s.document.editable().unwrap();
                    assert!(s.property.is_none() && s.test_panel.is_none() && s.debugger.is_none());
                    assert_eq!(draft.selected.as_ref().unwrap().as_str(), "target_log");
                    assert_eq!(draft.message_target().unwrap().1, "second Log only");
                    assert_eq!(draft.editor().undo_depth(), 1);
                    assert_ne!(draft.workflow_bytes(), before);
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "draft_inspection_test.rs"]
mod inspection_test;
